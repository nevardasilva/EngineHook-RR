//! DLSS Ray Reconstruction: DLSS that takes the noise out of traced light as
//! well, for which it wants to know the surfaces.
//!
//! What it is told, and in what shape, is Tequila's (`render/rr.rs`,
//! `shaders/guides.hlsl`; GPL-3.0-or-later): the title's own filters stay, the
//! surfaces come from [`super::surfaces`], a compute pass of ours brings them
//! into NVIDIA's shape and takes out of the picture and its motion what is no
//! number, which the model would keep for good. The feature is [`super::ngx`]'s.
//!
//! How far mirrored light went is the steady distance Tequila gives the sky;
//! where the title is changed to hand its rays over raw ([`super::raw`]) it is
//! what the rays say (`shaders/raw_distance.hlsl`).
//!
//! Where something is missing for a picture, plain DLSS makes it.

use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::camera::View;
use super::dlss::{Given, Request};
use super::inputs::{REST, held};
use super::ngx::{self, Feature, Made};
use super::raw;
use super::surfaces;
use crate::present::transition;

enginehook_telemetry::counters! {
    pub PICTURES = "streamline/ray-reconstruction-pictures";
}

/// NVIDIA's library for it, in the folder [`super::FOLDER`].
pub const LIBRARY: &str = "nvngx_dlssd.dll";
/// The menu's reason where that file is not there.
pub const NO_LIBRARY: &str = "nvngx_dlssd.dll is not in the folder streamline";

/// `shaders/ray_guides.hlsl`, compiled by the build.
static CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ray_guides.dxil"));
/// `shaders/raw_distance.hlsl`, the same.
static DISTANCE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/raw_distance.dxil"));

/// Models E and F; the title's number 0 stands for the choice by size.
const MODEL_E: u32 = 5;
const MODEL_F: u32 = 6;
/// So many refusals of the library in a row end it for this choice of the menu.
const PATIENCE: u32 = 30;
/// A feature no longer used is freed so many pictures later: every list that
/// used it is long done (the title is at most a few frames ahead of the card).
pub(super) const GONE: u64 = 240;
/// Without a wish for it, its memory goes back after so many pictures.
const UNWANTED: u32 = 300;

static NOT: OnceLock<&'static str> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);
/// Whether the last picture was one of its.
static MAKES: AtomicBool = AtomicBool::new(false);
static MADE: AtomicU64 = AtomicU64::new(0);
/// It was told once how far mirrored light went.
static DISTANCES: AtomicBool = AtomicBool::new(false);

/// Why it cannot run; `None`: it can, or nothing was looked for yet.
pub fn missing() -> Option<&'static str> {
    NOT.get().copied()
}

/// Whether the last picture was made by it.
pub fn makes() -> bool {
    MAKES.load(Relaxed)
}

/// Gets it ready on the device Streamline was just given; `folder` has
/// NVIDIA's files. Without it the game runs as ever.
pub(super) fn attach(device: &ID3D12Device, folder: Option<&Path>) {
    let Some(folder) = folder.filter(|folder| folder.join(LIBRARY).is_file()) else {
        tracing::info!("ray reconstruction: no {LIBRARY} in the folder {} beside the program", super::FOLDER);
        let _ = NOT.set(NO_LIBRARY);
        return;
    };
    match ngx::prepare(device, folder).and_then(|()| Kit::create(device)) {
        Ok(kit) => {
            *held(&KIT) = Some(kit);
            surfaces::there(device);
            READY.store(true, Relaxed);
            tracing::info!("ray reconstruction: ready");
        }
        Err(why) => {
            tracing::warn!("ray reconstruction: {why}: not on this run");
            let _ = NOT.set(super::NOT_HERE);
        }
    }
}

/// The model for a mode ([`Made::quality`]): E from Quality up, F below that,
/// where it keeps more of what is fine (compared in the game at 59 %).
fn model(asked: u32, quality: i32) -> u32 {
    match asked {
        0 if matches!(quality, 0 | 1 | 3) => MODEL_F,
        0 => MODEL_E,
        asked => asked,
    }
}

// ---- the pass that shapes the guides ------------------------------------------

/// Colours; what is mirrored head on; the way surfaces face and how rough they
/// are; how far what they mirror is; where the picture of now counts; the
/// picture; its motion.
const FORMATS: [DXGI_FORMAT; 7] = [
    DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_FORMAT_R16_FLOAT,
    DXGI_FORMAT_R8_UNORM,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_FORMAT_R16G16_FLOAT,
];
const READS: usize = 7;
const WRITES: usize = FORMATS.len();
/// Tables of descriptors taken in turn, one a picture.
const TURNS: u64 = 16;
const WORDS: usize = 16;
const HAS_LIGHT: u32 = 1 << 4;
const HAS_THROUGH: u32 = 1 << 5;
const FIREFLY_BIAS_FIX: u32 = 1 << 8;

/// The same of the pass that makes distances of the rays: depth; the distance
/// it writes, the way surfaces face, how far rays went and whose they are.
const DISTANCE_WRITES: usize = 4;
const DISTANCE_WORDS: usize = 18;
/// The slots of a turn, of both passes.
const SLOTS: usize = READS + WRITES + 1 + DISTANCE_WRITES;

struct Guides {
    size: [u32; 2],
    textures: [ID3D12Resource; WRITES],
}

struct Kit {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    /// The root signature and the pipeline of the pass for distances.
    distance: (ID3D12RootSignature, ID3D12PipelineState),
    heap: ID3D12DescriptorHeap,
    step: u32,
    guides: Option<Guides>,
    old: Vec<(u64, Guides)>,
    feature: Option<Feature>,
    left: Vec<(u64, Feature)>,
    /// The picture before this one was its: the model's history goes on.
    follows: bool,
    failed: u32,
    /// The menu's choice it gave up on.
    refused: Option<u32>,
    unwanted: u32,
}

// SAFETY: D3D12 objects are free-threaded; the feature is used under the lock.
unsafe impl Send for Kit {}

static KIT: Mutex<Option<Kit>> = Mutex::new(None);

fn words(e: windows::core::Error) -> String {
    e.to_string()
}

/// How a shader reads the title's picture, or a mask of its.
fn seen(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R32G32B32A32_TYPELESS | DXGI_FORMAT_R32G32B32A32_FLOAT => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R11G11B10_FLOAT => DXGI_FORMAT_R11G11B10_FLOAT,
        DXGI_FORMAT_R16G16_TYPELESS | DXGI_FORMAT_R16G16_FLOAT => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS | DXGI_FORMAT_R32G32_FLOAT => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R8_TYPELESS | DXGI_FORMAT_R8_UNORM => DXGI_FORMAT_R8_UNORM,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_FLOAT => DXGI_FORMAT_R16_FLOAT,
        DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        _ => return None,
    })
}

/// A texture of the title's as our pass reads it, if it is one of so many
/// channels at least as large as the picture.
fn read(given: &Given, render: [u32; 2], fits: impl Fn(DXGI_FORMAT) -> bool) -> Option<(std::mem::ManuallyDrop<ID3D12Resource>, DXGI_FORMAT)> {
    if given.resource.is_null() {
        return None;
    }
    // SAFETY: a live texture of the request; borrowed, never released here.
    let texture = std::mem::ManuallyDrop::new(unsafe { ID3D12Resource::from_raw(given.resource) });
    // SAFETY: as above.
    let desc = unsafe { texture.GetDesc() };
    let large = desc.Width >= u64::from(render[0]) && desc.Height >= render[1];
    let format = seen(desc.Format).filter(|format| large && fits(*format))?;
    Some((texture, format))
}

/// A pass of ours: its textures, read and written, in one table, then its words.
fn pass(device: &ID3D12Device, code: &[u8], reads: usize, writes: usize, values: usize) -> Result<(ID3D12RootSignature, ID3D12PipelineState), String> {
    let range = |kind, count: usize| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: count as u32,
        OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        ..Default::default()
    };
    let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, reads), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, writes)];
    let parameters = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: values as u32 } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: parameters.as_ptr(), ..Default::default() };
    let mut blob = None;
    // SAFETY: a complete description, alive for the call; the bytes are the
    // blob's own.
    let root: ID3D12RootSignature = unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).map_err(words)?;
        let blob = blob.ok_or("no root signature")?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes).map_err(words)?
    };
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer nobody counts.
        pRootSignature: unsafe { std::mem::transmute_copy(&root) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: a complete description.
    let pipeline: ID3D12PipelineState = unsafe { device.CreateComputePipelineState(&desc) }.map_err(words)?;
    Ok((root, pipeline))
}

/// The picture's depth as our pass reads it.
fn depth_of(given: &Given, render: [u32; 2]) -> Option<(ID3D12Resource, DXGI_FORMAT)> {
    if given.resource.is_null() {
        return None;
    }
    // SAFETY: a live texture of the request; borrowed, and counted for as long as
    // it is held here.
    let texture = unsafe { ID3D12Resource::from_raw_borrowed(&given.resource) }?.clone();
    // SAFETY: as above.
    let desc = unsafe { texture.GetDesc() };
    let fits = desc.Width >= u64::from(render[0]) && desc.Height >= render[1] && desc.SampleDesc.Count == 1;
    let format = depth_seen(desc.Format).filter(|_| fits)?;
    Some((texture, format))
}

/// How a shader reads a depth texture's depth.
fn depth_seen(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        DXGI_FORMAT_D32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        other => return seen(other),
    })
}

/// What the pass for distances is told: the size, twice (the rays have it too),
/// the camera's axes with how it makes a picture and its depth, and whether the
/// rays can be asked.
fn distance_words(size: [u32; 2], view: &View) -> [u32; DISTANCE_WORDS] {
    let ([right, up, back], [x, y]) = view.lens();
    let [scale, bias] = view.depth_to_distance();
    let f = |v: f32| v.to_bits();
    [
        size[0], size[1], size[0], size[1],
        f(right[0]), f(right[1]), f(right[2]), f(x),
        f(up[0]), f(up[1]), f(up[2]), f(y),
        f(back[0]), f(back[1]), f(back[2]), f(scale),
        f(bias), 1,
    ]
}

impl Kit {
    fn create(device: &ID3D12Device) -> Result<Kit, String> {
        let (root, pipeline) = pass(device, CODE, READS, WRITES, WORDS)?;
        let distance = pass(device, DISTANCE, 1, DISTANCE_WRITES, DISTANCE_WORDS)?;
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: SLOTS as u32 * TURNS as u32,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        // SAFETY: a complete description.
        let heap: ID3D12DescriptorHeap = unsafe { device.CreateDescriptorHeap(&desc) }.map_err(words)?;
        // SAFETY: a live device.
        let step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
        Ok(Kit {
            device: device.clone(),
            root,
            pipeline,
            distance,
            heap,
            step,
            guides: None,
            old: Vec::new(),
            feature: None,
            left: Vec::new(),
            follows: false,
            failed: 0,
            refused: None,
            unwanted: 0,
        })
    }

    fn texture(&self, size: [u32; 2], format: DXGI_FORMAT) -> Result<ID3D12Resource, String> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: size[0].into(),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: complete descriptions and an out slot.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, REST, None, &mut made) }.map_err(words)?;
        made.ok_or_else(|| "no texture".to_owned())
    }

    /// Records the pass; the textures it wrote are at [`REST`] behind it.
    ///
    /// # Safety
    /// `list` is recording; the request's textures can be read by its compute
    /// shaders there and live until it has run.
    unsafe fn guide(&mut self, list: &ID3D12GraphicsCommandList, now: u64, request: &Request, view: &View, surfaces: &[ID3D12Resource; 3], trace: Option<raw::Trace>) -> Result<[ID3D12Resource; WRITES], String> {
        let size = request.render;
        self.old.retain(|(since, _)| now < since + GONE);
        if self.guides.as_ref().is_none_or(|guides| guides.size != size) {
            let mut all = Vec::with_capacity(WRITES);
            for format in FORMATS {
                all.push(self.texture(size, format)?);
            }
            let textures = all.try_into().map_err(|_| "guides")?;
            if let Some(old) = self.guides.replace(Guides { size, textures }) {
                self.old.push((now, old));
            }
        }
        let guides = self.guides.as_ref().ok_or("no guides")?;
        let color = read(&request.color, size, |f| matches!(f, DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R32G32B32A32_FLOAT | DXGI_FORMAT_R11G11B10_FLOAT)).ok_or("the game's picture is of a format not known here")?;
        let motion = read(&request.motion, size, |f| matches!(f, DXGI_FORMAT_R16G16_FLOAT | DXGI_FORMAT_R32G32_FLOAT)).ok_or("the game's motion is of a format not known here")?;
        let mask = |given: &Option<Given>| given.as_ref().and_then(|given| read(given, size, |f| matches!(f, DXGI_FORMAT_R8_UNORM | DXGI_FORMAT_R16_UNORM | DXGI_FORMAT_R16_FLOAT | DXGI_FORMAT_R32_FLOAT)));
        let light = mask(&request.reactive);
        let through = mask(&request.transparency.filter(|t| request.reactive.is_none_or(|r| r.resource != t.resource)));
        let mut flags = 0;
        flags |= if light.is_some() { HAS_LIGHT } else { FIREFLY_BIAS_FIX };
        flags |= if through.is_some() { HAS_THROUGH } else { 0 };
        let of = |texture: &'_ Option<(std::mem::ManuallyDrop<ID3D12Resource>, DXGI_FORMAT)>| texture.as_ref().map(|(t, f)| (ID3D12Resource::clone(t), *f));
        let reads: [Option<(ID3D12Resource, DXGI_FORMAT)>; READS] = [
            Some((surfaces[0].clone(), DXGI_FORMAT_R8G8B8A8_UNORM_SRGB)),
            Some((surfaces[1].clone(), DXGI_FORMAT_R8G8B8A8_UNORM)),
            Some((surfaces[2].clone(), DXGI_FORMAT_R8G8B8A8_UNORM)),
            Some((ID3D12Resource::clone(&color.0), color.1)),
            Some((ID3D12Resource::clone(&motion.0), motion.1)),
            of(&light),
            of(&through),
        ];
        let turn = |from, to| guides.textures.each_ref().map(|t| transition(t, from, to));
        let first = (now % TURNS) as u32 * SLOTS as u32 * self.step;
        let constants = constants(size, view, flags);
        let depth = depth_of(&request.depth, size);
        let rays = trace.filter(|_| view.known).zip(depth);
        if rays.is_some() && !DISTANCES.swap(true, Relaxed) {
            tracing::info!("ray reconstruction: is told how far mirrored light went");
        }
        // SAFETY: descriptors no running list uses (their turn came round);
        // live textures; the list by contract.
        unsafe {
            let cpu = self.heap.GetCPUDescriptorHandleForHeapStart().ptr + first as usize;
            let slot = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu + i * self.step as usize };
            for (i, texture) in reads.iter().enumerate() {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: texture.as_ref().map_or(DXGI_FORMAT_R8_UNORM, |t| t.1),
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                };
                self.device.CreateShaderResourceView(texture.as_ref().map(|t| &t.0), Some(&desc), slot(i));
            }
            for (i, texture) in guides.textures.iter().enumerate() {
                self.device.CreateUnorderedAccessView(texture, None, None, slot(READS + i));
            }
            list.ResourceBarrier(&turn(REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRootDescriptorTable(0, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(first) });
            list.SetComputeRoot32BitConstants(1, WORDS as u32, constants.as_ptr().cast(), 0);
            list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            if let Some((trace, (depth, format))) = &rays {
                let step = self.step as usize;
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: *format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                };
                let first = READS + WRITES;
                self.device.CreateShaderResourceView(depth, Some(&desc), slot(first));
                for (i, texture) in [&guides.textures[3], &guides.textures[2], &trace.hit, &trace.owner].into_iter().enumerate() {
                    self.device.CreateUnorderedAccessView(texture, None, None, slot(first + 1 + i));
                }
                let written = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
                let told = distance_words(size, view);
                list.ResourceBarrier(&[written]);
                list.SetComputeRootSignature(&self.distance.0);
                list.SetPipelineState(&self.distance.1);
                let table = self.heap.GetGPUDescriptorHandleForHeapStart().ptr + (cpu - self.heap.GetCPUDescriptorHandleForHeapStart().ptr + first * step) as u64;
                list.SetComputeRootDescriptorTable(0, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: table });
                list.SetComputeRoot32BitConstants(1, DISTANCE_WORDS as u32, told.as_ptr().cast(), 0);
                list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            }
            list.ResourceBarrier(&turn(D3D12_RESOURCE_STATE_UNORDERED_ACCESS, REST));
        }
        Ok(guides.textures.clone())
    }

    /// Lets go of the feature, freed once no list can use it.
    fn leave(&mut self, now: u64) {
        self.follows = false;
        if let Some(feature) = self.feature.take() {
            self.left.push((now, feature));
        }
    }

    fn sweep(&mut self, now: u64) {
        while let Some(at) = self.left.iter().position(|(since, _)| now >= since + GONE) {
            let (_, feature) = self.left.remove(at);
            // SAFETY: not used for so many pictures: every list that used it
            // ran long ago.
            unsafe { feature.free() };
        }
    }

    /// The picture, by the feature.
    ///
    /// # Safety
    /// As [`enlarge`].
    unsafe fn picture(&mut self, list: &ID3D12GraphicsCommandList, now: u64, asked: u32, request: &Request, view: &View) -> Result<(), Fault> {
        let missing = |why: &str| Fault::Missing(why.to_owned());
        // SAFETY: a live list.
        if unsafe { list.GetType() } != D3D12_COMMAND_LIST_TYPE_DIRECT {
            return Err(missing("the picture is not made on the direct queue"));
        }
        if !request.hdr() || request.motion_size() != request.render {
            return Err(missing("the game's picture or its motion is not of the kind it takes"));
        }
        // First: its textures are made for the picture after this one.
        let trace = raw::picture(request.render, now);
        let surfaces = surfaces::find(request.render).map_err(Fault::Missing)?;
        let mut made = Made {
            render: request.render,
            output: request.size,
            model: asked,
            hdr: true,
            depth_inverted: request.depth_inverted(),
            motion_jittered: request.motion_jittered(),
            // As with plain DLSS: its own guess made nights flicker.
            auto_exposure: false,
        };
        made.model = model(asked, made.quality());
        if self.feature.as_ref().is_some_and(|feature| feature.made != made) {
            self.leave(now);
        }
        if self.feature.is_none() {
            // SAFETY: by contract.
            let feature = unsafe { Feature::new(list, made) }.map_err(Fault::Library)?;
            tracing::info!(
                render = ?made.render,
                output = ?made.output,
                model = %char::from(b'A' + made.model as u8 - 1),
                color = format_args!("{:#x}", request.color.state),
                depth = format_args!("{:#x}", request.depth.state),
                target = format_args!("{:#x}", request.output.state),
                camera = view.known,
                exposure = request.exposure.is_some(),
                pre_exposure = request.pre_exposure,
                reactive = request.reactive.is_some(),
                transparency = request.transparency.is_some(),
                "ray reconstruction: made"
            );
            self.feature = Some(feature);
            self.follows = false;
        }
        // SAFETY: by contract.
        let guides = unsafe { self.guide(list, now, request, view, &surfaces, trace) }.map_err(Fault::Missing)?;
        let [albedo, specular, normals, hit, mask, color, motion] = &guides;
        let feature = self.feature.as_ref().ok_or_else(|| missing("no feature"))?;
        let (world, clip) = view.for_rays();
        let one = |v: f32| if v.is_finite() && v != 0.0 { v } else { 1.0 };
        let reset = request.reset || !self.follows;
        // The title gives its output as shaders write it; any other state is
        // turned for the call and back.
        const WRITTEN: u32 = D3D12_RESOURCE_STATE_UNORDERED_ACCESS.0 as u32;
        // SAFETY: a live texture of the request; borrowed, never released here.
        let output = std::mem::ManuallyDrop::new(unsafe { ID3D12Resource::from_raw(request.output.resource) });
        let turned = request.output.state != WRITTEN;
        let state = D3D12_RESOURCE_STATES(request.output.state as i32);
        if turned {
            // SAFETY: the open list; the state is the request's word.
            unsafe { list.ResourceBarrier(&[transition(&output, state, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]) };
        }
        // SAFETY: by contract; the guides rest as shaders read them, and the
        // matrices live for the call.
        let said = unsafe {
            feature.evaluate(list, |map| {
                for (name, resource) in [
                    (c"Color", color.as_raw()),
                    (c"Output", request.output.resource),
                    (c"Depth", request.depth.resource),
                    (c"MotionVectors", motion.as_raw()),
                    (c"ExposureTexture", request.exposure.map_or(std::ptr::null_mut(), |given| given.resource)),
                    (c"DLSS.Input.Bias.Current.Color.Mask", mask.as_raw()),
                    (c"DLSS.Input.DiffuseAlbedo", albedo.as_raw()),
                    (c"DLSS.Input.SpecularAlbedo", specular.as_raw()),
                    (c"GBuffer.Normals", normals.as_raw()),
                    (c"GBuffer.Roughness", std::ptr::null_mut()),
                    (c"DLSSD.SpecularHitDistance", hit.as_raw()),
                ] {
                    map.resource(name, resource);
                }
                for (name, value) in [
                    (c"Jitter.Offset.X", request.jitter[0]),
                    (c"Jitter.Offset.Y", request.jitter[1]),
                    (c"MV.Scale.X", one(request.vector_scale[0])),
                    (c"MV.Scale.Y", one(request.vector_scale[1])),
                    (c"Sharpness", 0.0),
                    (c"DLSS.Pre.Exposure", if request.exposure.is_some() && request.pre_exposure > 0.0 { one(request.pre_exposure) } else { 1.0 }),
                    (c"DLSS.Exposure.Scale", 1.0),
                    (c"FrameTimeDeltaInMsec", if request.frame_ms.is_finite() && request.frame_ms >= 0.0 { request.frame_ms } else { 16.667 }),
                ] {
                    map.f32(name, value);
                }
                map.i32(c"Reset", i32::from(reset));
                map.u32(c"DLSS.Render.Subrect.Dimensions.Width", request.render[0]);
                map.u32(c"DLSS.Render.Subrect.Dimensions.Height", request.render[1]);
                // (A picture whose camera is not known does without, as in Tequila.)
                let told = |m: &[[f32; 4]; 4]| if view.known { std::ptr::from_ref(m).cast::<c_void>() } else { std::ptr::null() };
                map.pointer(c"WorldToViewMatrix", told(&world));
                map.pointer(c"ViewToClipMatrix", told(&clip));
            })
        };
        if turned {
            // SAFETY: as above.
            unsafe { list.ResourceBarrier(&[transition(&output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, state)]) };
        }
        said.map_err(Fault::Library)?;
        self.follows = true;
        Ok(())
    }
}

/// Why a picture is plain DLSS's.
enum Fault {
    /// Something it wants to know is not there: it may be for the next one.
    Missing(String),
    /// The library refuses.
    Library(String),
}

/// What the pass is told: the size, how it looks at a surface, the camera's
/// axes with how it makes a picture, what is there.
fn constants(size: [u32; 2], view: &View, flags: u32) -> [u32; WORDS] {
    let ([right, up, back], [x, y]) = view.lens();
    let f = |v: f32| v.to_bits();
    [
        size[0], size[1], f(0.5), u32::from(view.known),
        f(right[0]), f(right[1]), f(right[2]), f(x),
        f(up[0]), f(up[1]), f(up[2]), f(y),
        f(back[0]), f(back[1]), f(back[2]), flags,
    ]
}

/// The title let go of its upscaler: nothing is kept for pictures until it
/// asks for one again.
pub(super) fn rest() {
    if READY.load(Relaxed) {
        surfaces::picture(false);
        MAKES.store(false, Relaxed);
        if let Some(kit) = held(&KIT).as_mut() {
            kit.follows = false;
        }
    }
}

/// Each reason once, and what else was bound with the first.
fn without(why: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static TIMES: AtomicU32 = AtomicU32::new(0);
    // The first pictures behind the switch have no surfaces yet.
    if TIMES.fetch_add(1, Relaxed) < 8 {
        return;
    }
    let mut said = held(&SAID);
    if said.len() < 16 && !said.iter().any(|s| s == why) {
        if said.is_empty() {
            tracing::warn!("ray reconstruction: plain DLSS makes a picture: {why}; other targets bound: {}", surfaces::others());
        } else {
            tracing::warn!("ray reconstruction: plain DLSS makes a picture: {why}");
        }
        said.push(why.to_owned());
    }
}

/// Records the picture of `request` with the menu's `choice` (`None`: off).
/// `false`: plain DLSS is to make it, and begins anew if this made the last.
///
/// # Safety
/// As [`super::dlss::Context::enlarge`].
pub(super) unsafe fn enlarge(list: &ID3D12GraphicsCommandList, choice: Option<u32>, request: &Request, view: &View) -> bool {
    if !READY.load(Relaxed) {
        return false;
    }
    let mut kit = held(&KIT);
    let Some(kit) = kit.as_mut() else { return false };
    if kit.refused != choice {
        kit.refused = None;
    }
    let choice = choice.filter(|_| kit.refused.is_none());
    let now = surfaces::picture(choice.is_some());
    kit.sweep(now);
    let Some(asked) = choice else {
        kit.follows = false;
        kit.unwanted = kit.unwanted.saturating_add(1);
        if kit.unwanted == UNWANTED {
            kit.leave(now);
        }
        MAKES.store(false, Relaxed);
        return false;
    };
    kit.unwanted = 0;
    // SAFETY: by contract.
    let done = unsafe { kit.picture(list, now, asked, request, view) };
    let made = match done {
        Ok(()) => {
            kit.failed = 0;
            enginehook_telemetry::count!(PICTURES);
            if MADE.fetch_add(1, Relaxed) == 0 {
                tracing::info!("ray reconstruction: makes the pictures now");
            }
            true
        }
        Err(fault) => {
            kit.follows = false;
            match fault {
                Fault::Missing(why) => without(&why),
                Fault::Library(why) => {
                    kit.failed += 1;
                    if kit.failed <= 3 {
                        tracing::warn!(?request, "ray reconstruction: {why}");
                    }
                    if kit.failed >= PATIENCE {
                        tracing::warn!("ray reconstruction: given up for this choice; another one in the menu tries again");
                        kit.failed = 0;
                        kit.refused = Some(asked);
                        kit.leave(now);
                    }
                }
            }
            false
        }
    };
    MAKES.store(made, Relaxed);
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_goes_by_the_size_unless_one_is_chosen() {
        let made = |render| Made { render, output: [3840, 2160], model: 0, hdr: true, depth_inverted: true, motion_jittered: false, auto_exposure: true };
        let of = |render| model(0, made(render).quality());
        assert_eq!(of([2560, 1440]), MODEL_E, "Quality");
        assert_eq!(of([2953, 1661]), MODEL_E, "Ultra quality");
        assert_eq!(of([2258, 1270]), MODEL_F, "Balanced");
        assert_eq!(of([1920, 1080]), MODEL_F, "Performance");
        assert_eq!(model(4, 0), 4);
        assert_eq!(made([3840, 2160]).quality(), 5);
        assert_eq!(made([2258, 1270]).flags(), 1 | 2 | 8 | 64);
    }

    #[test]
    fn the_pass_is_there_and_reads_what_the_title_draws() {
        assert_eq!(&CODE[..4], b"DXBC");
        assert_eq!(seen(DXGI_FORMAT_R16G16B16A16_TYPELESS), Some(DXGI_FORMAT_R16G16B16A16_FLOAT));
        assert_eq!(seen(DXGI_FORMAT_R8G8B8A8_UNORM), None);
    }
}

#[cfg(test)]
#[path = "rays_tests.rs"]
pub(super) mod on_a_device;
