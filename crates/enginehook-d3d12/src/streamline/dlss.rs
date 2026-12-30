//! The title's upscale request answered by DLSS, through Streamline.
//!
//! The title asks its upscaler in FidelityFX's words, and what it hands over
//! (colour, depth, motion, the jitter) is what DLSS wants too. The adapter
//! decodes the request into a [`Request`]; the frame's number is
//! [`super::numbers::drawing`]'s, the same its present has.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList;
use windows::core::Interface;

use super::camera::{self, View};
use super::{SL, abi, said, token};

enginehook_telemetry::counters! {
    pub PICTURES = "streamline/dlss-pictures";
}

/// `FfxApiCreateContextUpscaleFlags`, as the title's create names them.
const HDR: u32 = 1 << 0;
const MOTION_AT_OUTPUT: u32 = 1 << 1;
const MOTION_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;

/// NVIDIA's transformer models. K is made for the full size, M for less.
pub const MODEL_K: u32 = 11;
pub const MODEL_L: u32 = 12;
pub const MODEL_M: u32 = 13;

/// A texture of the request and the D3D12 state it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Given {
    pub resource: *mut c_void,
    pub state: u32,
}

/// One picture to make, as the title asks for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub color: Given,
    pub depth: Given,
    pub motion: Given,
    pub exposure: Option<Given>,
    /// Where light of its own is, and what is seen through, if the title says.
    pub reactive: Option<Given>,
    pub transparency: Option<Given>,
    pub output: Given,
    /// The create's flags.
    pub flags: u32,
    pub render: [u32; 2],
    pub size: [u32; 2],
    /// Render pixels.
    pub jitter: [f32; 2],
    /// To render pixels, this frame to the one before.
    pub vector_scale: [f32; 2],
    pub pre_exposure: f32,
    /// Milliseconds since the picture before.
    pub frame_ms: f32,
    pub reset: bool,
    pub planes: [f32; 2],
    /// Vertical, radians.
    pub fov: f32,
}

impl Request {
    pub(super) fn depth_inverted(&self) -> bool {
        self.flags & DEPTH_INVERTED != 0
    }

    /// The picture is of light, not of colours from 0 to 1.
    pub(super) fn hdr(&self) -> bool {
        self.flags & HDR != 0
    }

    pub(super) fn motion_jittered(&self) -> bool {
        self.flags & MOTION_JITTERED != 0
    }

    /// The part of the motion texture that is used.
    pub(super) fn motion_size(&self) -> [u32; 2] {
        if self.flags & MOTION_AT_OUTPUT != 0 { self.size } else { self.render }
    }

    /// The view this picture was drawn with, on the thread that asks for it.
    pub(super) fn view(&self) -> Option<View> {
        View::of(camera::now().as_ref(), self.planes, self.fov, self.render, self.depth_inverted())
    }

    /// Whether the numbers are fit to be told: finite, and sizes that are one.
    pub(super) fn sound(&self) -> bool {
        let finite = self.jitter.iter().chain(&self.vector_scale).all(|v| v.is_finite());
        finite && !self.render.contains(&0) && !self.size.contains(&0)
    }

    /// What Streamline is told of the frame, seen after `before`.
    pub(super) fn constants(&self, view: &View, before: &View, reset: bool) -> abi::Constants {
        let m = view.matrices(before);
        let motion = self.motion_size();
        let scale = |i: usize| {
            let size = motion[i].max(1) as f32;
            if self.vector_scale[i] == 0.0 { 1.0 } else { self.vector_scale[i] / size }
        };
        abi::Constants {
            base: abi::BaseStructure::new(abi::CONSTANTS, 2),
            camera_view_to_clip: m.view_to_clip,
            clip_to_camera_view: m.clip_to_view,
            clip_to_lens_clip: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
            clip_to_prev_clip: m.clip_to_previous,
            prev_clip_to_clip: m.previous_to_clip,
            jitter_offset: self.jitter,
            mvec_scale: [scale(0), scale(1)],
            camera_pinhole_offset: [0.0, 0.0],
            camera_pos: m.position,
            camera_up: m.up,
            camera_right: m.right,
            camera_fwd: m.forward,
            camera_near: view.near,
            camera_far: view.far,
            camera_fov: view.fov,
            camera_aspect_ratio: view.aspect,
            motion_vectors_invalid_value: 0.0,
            depth_inverted: abi::boolean(self.depth_inverted()),
            camera_motion_included: abi::TRUE,
            motion_vectors_3d: abi::FALSE,
            reset: abi::boolean(reset),
            orthographic_projection: abi::FALSE,
            motion_vectors_dilated: abi::FALSE,
            motion_vectors_jittered: abi::boolean(self.flags & MOTION_JITTERED != 0),
            min_relative_linear_depth_object_separation: 40.0,
        }
    }
}

/// The mode for how much of the output is drawn.
pub(super) fn mode(render: [u32; 2], size: [u32; 2]) -> u32 {
    match render[0] as f32 / size[0].max(1) as f32 {
        r if r >= 0.98 => abi::DLSS_DLAA,
        r if r >= 0.65 => abi::DLSS_MAX_QUALITY,
        r if r >= 0.57 => abi::DLSS_BALANCED,
        r if r >= 0.49 => abi::DLSS_MAX_PERFORMANCE,
        _ => abi::DLSS_ULTRA_PERFORMANCE,
    }
}

/// The model `asked` (0: by the size) for a picture.
pub(super) fn model(asked: u32, mode: u32) -> u32 {
    match asked {
        0 if mode == abi::DLSS_DLAA => MODEL_K,
        0 => MODEL_M,
        asked => asked,
    }
}

/// Frame generation's viewport is 0; each upscale context gets one of these in
/// turn, so a new one never touches what a list of the last still uses.
const VIEWPORTS: u32 = 4;

/// The upscale context of the title that DLSS answers.
#[derive(Debug, PartialEq, Eq)]
pub struct Context {
    viewport: u32,
}

struct State {
    /// What the viewport's options last said: mode, output, model, HDR.
    told: Option<(u32, u32, [u32; 2], u32, bool)>,
    before: Option<View>,
    /// Pictures in a row that Ray Reconstruction made.
    rays: u64,
}

/// So many of them, and DLSS's own feature is given back.
const AT_REST: u64 = 600;

static STATE: Mutex<State> = Mutex::new(State { told: None, before: None, rays: 0 });

impl Context {
    /// A context; nothing is made on the card before its first picture.
    pub fn new() -> Context {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        (state.told, state.before) = (None, None);
        Context { viewport: 1 + NEXT.fetch_add(1, Relaxed) % VIEWPORTS }
    }

    /// Gives its memory back.
    ///
    /// # Safety
    /// No list that used it is still running or can still be submitted.
    pub unsafe fn free(self) {
        super::rays::rest();
        let Some(sl) = SL.get() else { return };
        let viewport = abi::ViewportHandle::new(self.viewport);
        // SAFETY: by this function's contract.
        if let Err(why) = said("slFreeResources", unsafe { (sl.free_resources)(abi::FEATURE_DLSS, &viewport) }) {
            tracing::debug!("dlss: {why}");
        }
    }

    /// Records the picture of `request`, the frame `number`, into `list`.
    ///
    /// # Safety
    /// `list` is recording, its textures live until it has run, each in the
    /// state named; the caller sets its own state on the list again after it.
    pub unsafe fn enlarge(&self, list: &ID3D12GraphicsCommandList, number: u64, asked: u32, request: &Request) -> Result<(), String> {
        let (sl, dlss) = (SL.get().ok_or("Streamline is not loaded")?, super::DLSS.get().ok_or("DLSS is not there")?);
        if !request.sound() {
            return Err(format!("a request that is none: {request:?}"));
        }
        let view = request.view().ok_or_else(|| format!("no view of planes {:?} and angle {}", request.planes, request.fov))?;
        // SAFETY: by this function's contract.
        if unsafe { super::rays::enlarge(list, super::rays_choice(), request, &view) } {
            // The next picture of DLSS's own begins anew.
            let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
            state.before = None;
            state.rays += 1;
            // Its own feature is long out of use: the memory goes back.
            if state.rays == AT_REST && state.told.take().is_some() {
                let viewport = abi::ViewportHandle::new(self.viewport);
                // SAFETY: no list of the last so many pictures used it.
                if let Err(why) = said("slFreeResources", unsafe { (sl.free_resources)(abi::FEATURE_DLSS, &viewport) }) {
                    tracing::debug!("dlss: {why}");
                }
            }
            drop(state);
            MADE.fetch_add(1, Relaxed);
            return Ok(());
        }
        let token = token(number).ok_or("no frame token")?;
        let viewport = abi::ViewportHandle::new(self.viewport);
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        state.rays = 0;
        let mode = mode(request.render, request.size);
        let told = (self.viewport, mode, request.size, model(asked, mode), request.flags & HDR != 0);
        if state.told != Some(told) {
            let mut options = abi::DlssOptions::new(mode, request.size, told.3);
            options.color_buffers_hdr = abi::boolean(told.4);
            // The title's picture is exposed already where it gives no exposure:
            // DLSS's own guess at it made nights flicker in our earlier builds.
            options.use_auto_exposure = abi::FALSE;
            options.pre_exposure = 1.0;
            let mut best = abi::DlssOptimalSettings::default();
            // SAFETY: filled options and a structure to fill.
            said("slDLSSGetOptimalSettings", unsafe { (dlss.optimal)(&options, &mut best) })?;
            // SAFETY: filled options.
            said("slDLSSSetOptions", unsafe { (dlss.set_options)(&viewport, &options) })?;
            tracing::info!(
                render = ?request.render,
                output = ?request.size,
                mode,
                model = %char::from(b'A' + told.3.clamp(1, 26) as u8 - 1),
                least = ?(best.render_width_min, best.render_height_min),
                most = ?(best.render_width_max, best.render_height_max),
                hdr = told.4,
                camera = view.known,
                jitter = ?request.jitter,
                vector_scale = ?request.vector_scale,
                pre_exposure = request.pre_exposure,
                exposure = request.exposure.is_some(),
                "upscale: dlss"
            );
            state.told = Some(told);
            state.before = None;
        }
        let constants = request.constants(&view, state.before.as_ref().unwrap_or(&view), request.reset || state.before.is_none());
        // SAFETY: filled constants for this frame and viewport.
        said("slSetConstants", unsafe { (sl.set_constants)(&constants, token, &viewport) })?;
        let mut textures = [request.color, request.output, request.depth, request.motion, request.exposure.unwrap_or(request.color)]
            .map(|given| abi::Resource::texture(given.resource, given.state));
        let [color, output, depth, motion, exposure] = &mut textures;
        let tag = |texture: &mut abi::Resource, kind: u32, size: [u32; 2]| abi::ResourceTag::new(texture, kind, abi::VALID_UNTIL_EVALUATE, abi::Extent::sized(size));
        let tags = [
            tag(color, abi::BUFFER_SCALING_INPUT_COLOR, request.render),
            tag(output, abi::BUFFER_SCALING_OUTPUT_COLOR, request.size),
            tag(depth, abi::BUFFER_DEPTH, request.render),
            tag(motion, abi::BUFFER_MOTION_VECTORS, request.motion_size()),
            tag(exposure, abi::BUFFER_EXPOSURE, [1, 1]),
        ];
        let inputs: [*const abi::BaseStructure; 6] = [
            std::ptr::from_ref(&viewport).cast(),
            std::ptr::from_ref(&tags[0]).cast(),
            std::ptr::from_ref(&tags[1]).cast(),
            std::ptr::from_ref(&tags[2]).cast(),
            std::ptr::from_ref(&tags[3]).cast(),
            std::ptr::from_ref(&tags[4]).cast(),
        ];
        let count = if request.exposure.is_some() { 6 } else { 5 };
        // SAFETY: by this function's contract; the structures live for the call.
        said("slEvaluateFeature", unsafe { (sl.evaluate_feature)(abi::FEATURE_DLSS, token, inputs.as_ptr(), count, list.as_raw()) })?;
        state.before = Some(view);
        enginehook_telemetry::count!(PICTURES);
        MADE.fetch_add(1, Relaxed);
        Ok(())
    }
}

impl Default for Context {
    fn default() -> Self {
        Context::new()
    }
}

/// Pictures made since the start, for the log.
pub(super) static MADE: AtomicU64 = AtomicU64::new(0);

/// FidelityFX's row of jitters, which DLSS wants too: how many differ for a
/// scale, and where the picture of `index` is moved to, in render pixels.
pub fn phase_count(render: u32, display: u32) -> i32 {
    (8.0 * (display as f32 / render.max(1) as f32).powi(2)) as i32
}

/// [`phase_count`]'s row at `index`.
pub fn jitter(index: i32, count: i32) -> [f32; 2] {
    fn halton(mut index: i32, base: i32) -> f32 {
        let (mut f, mut result) = (1.0f32, 0.0f32);
        while index > 0 {
            f /= base as f32;
            result += f * (index % base) as f32;
            index /= base;
        }
        result
    }
    let i = index.rem_euclid(count.max(1)) + 1;
    [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
}
