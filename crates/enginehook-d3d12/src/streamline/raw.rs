//! Max Ray Tracing ("Beer RR"): Ray Reconstruction gets every ray of what the
//! world mirrors as it came, where it else gets the title's smoothed picture of
//! them.
//!
//! The title is changed for it before it runs (the adapter's
//! `max_ray_tracing`), and four of its programs are translated in another form
//! (the row `raw-rays` of the tuning crate). What is here goes behind six of its
//! dispatches, each time the same way: another pipeline on the title's own root
//! signature, with the title's tables still bound, then the title's pipeline
//! back. So no descriptor is looked up: a pass finds the title's textures where
//! the title's program found them.
//!
//! | behind the title's program | ours |
//! |---|---|
//! | that thins rays out | `raw_words`: which ray each pixel has, before water and glass write theirs over it |
//! | that lays the reflections of solid things over those before | `raw_energy`: this frame's rays in the place of its result |
//! | the same of water and of glass | `raw_layers` |
//! | first behind the rays | `raw_trace`: how far each went, and whose it is |
//!
//! That last one is a dispatch or a draw. Behind the draw the title's tables are
//! those of its graphics side: ours has a root signature of its own that is given
//! the same two, and the title's compute state is bound again behind it.
//!
//! Three textures of ours stand between them, always writable, with their views
//! in slots of the view heap behind the title's. A fourth buffer says which slots
//! and how large, so that another size is another set of slots and no list on its
//! way loses its own. What was traced becomes the distance the model is told in
//! [`super::rays`].
//!
//! From Tequila (`tequila-pc/src/render/raw.rs`, GPL-3.0-or-later), there after
//! larp-more-better v0.8.1 (Beer) and Foxhound's beer.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::inputs::held;
use super::surfaces;
use crate::descriptor::identity::{self, IdentityHeap};

/// The first of our slots in the view heap: what is at which other one. In
/// `shaders/raw_rays.hlsli` too.
const FIRST_SLOT: u32 = 999_936;
/// The sets of slots taken in turn, one for each size there was.
const SETS: u32 = 16;
/// Views in a set.
const VIEWS: u32 = 3;
/// The words of a pixel's ray; how far it went; whose that is.
const FORMATS: [DXGI_FORMAT; VIEWS as usize] = [DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_UINT];
/// For so many pictures what was traced still counts.
const FRESH: u64 = 4;
/// After so many pictures the log says what the passes met.
const PATIENCE: [u64; 2] = [600, 6000];
/// The slot of the numbers the passes leave for the log, behind all sets; the
/// words of a pass.
const SEEN_SLOT: u32 = FIRST_SLOT + 1 + SETS * VIEWS;
const SEEN: usize = 8;

macro_rules! code {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".dxil"))
    };
}

/// What of ours goes behind a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Pass {
    Words,
    Energy,
    Layers,
    Trace,
    /// [`Pass::Trace`] behind a draw.
    Drawn,
}

impl Pass {
    const ALL: [Pass; 5] = [Pass::Words, Pass::Energy, Pass::Layers, Pass::Trace, Pass::Drawn];

    fn code(self) -> &'static [u8] {
        match self {
            Pass::Words => code!("raw_words"),
            Pass::Energy => code!("raw_energy"),
            Pass::Layers => code!("raw_layers"),
            Pass::Trace => code!("raw_trace"),
            Pass::Drawn => code!("raw_trace_drawn"),
        }
    }

    /// The pixels of a group, each way; `None`: the groups of the title's.
    fn group(self) -> Option<u32> {
        match self {
            Pass::Words | Pass::Trace | Pass::Drawn => Some(8),
            Pass::Energy => Some(16),
            Pass::Layers => None,
        }
    }

    fn what(self) -> &'static str {
        match self {
            Pass::Words => "the rays of a picture",
            Pass::Energy => "the reflections of solid things",
            Pass::Layers => "the reflections of water and glass",
            Pass::Trace | Pass::Drawn => "how far rays went",
        }
    }
}

/// The digests of the title's programs (in the head of their containers).
const BEHIND: [([u8; 16], Pass); 7] = [
    ([0x46, 0x5a, 0x92, 0x75, 0xaf, 0x3b, 0xb2, 0xb2, 0xd1, 0x75, 0x0b, 0xf4, 0x5f, 0x96, 0x21, 0xa6], Pass::Words),
    ([0xcd, 0x20, 0x65, 0xfd, 0xd2, 0x92, 0x7b, 0x7a, 0x24, 0x73, 0xaa, 0x25, 0xd6, 0x88, 0xcf, 0x14], Pass::Energy),
    ([0x5f, 0x1d, 0x2f, 0x31, 0x5d, 0x91, 0xa7, 0x86, 0x18, 0x33, 0x66, 0xa8, 0x09, 0x93, 0xc7, 0x85], Pass::Layers),
    ([0x69, 0xc8, 0xca, 0x4f, 0x25, 0x30, 0xb5, 0x64, 0x81, 0x86, 0x1f, 0x58, 0x57, 0x13, 0xbc, 0xe7], Pass::Layers),
    ([0xb5, 0xb7, 0x8c, 0xaf, 0xea, 0x9d, 0x46, 0x08, 0x9d, 0xd1, 0xce, 0x66, 0x54, 0x6a, 0x1a, 0xc3], Pass::Trace),
    // Of a draw: its pixel program.
    ([0x71, 0xc2, 0x98, 0x7e, 0x17, 0x68, 0xf3, 0xcd, 0xb9, 0x22, 0x89, 0xa1, 0x5b, 0x10, 0xdc, 0x8a], Pass::Drawn),
    ([0xfa, 0x6b, 0x27, 0x48, 0x43, 0x1f, 0x72, 0xd4, 0xdc, 0x07, 0xf7, 0xb3, 0xf9, 0xf0, 0x87, 0x1a], Pass::Drawn),
];

/// The title is changed for it.
static ARMED: AtomicBool = AtomicBool::new(false);

/// The title was changed for it, before any of it ran.
pub fn arm() {
    ARMED.store(true, Release);
}

#[inline]
pub fn armed() -> bool {
    ARMED.load(Relaxed)
}

/// Whether the title's reflections were given over raw at least once.
pub fn runs() -> bool {
    RAN[Pass::Energy as usize].load(Relaxed)
}

// ---- the pipelines -------------------------------------------------------------

/// The most pipelines of the title that something goes behind.
const MOST: usize = 16;
/// The title's pipelines, and what goes behind each.
static OF_TITLE: [AtomicUsize; MOST] = [const { AtomicUsize::new(0) }; MOST];
static MADE: Mutex<Vec<Behind>> = Mutex::new(Vec::new());
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// Of each pass, whether it ran.
static RAN: [AtomicBool; Pass::ALL.len()] = [const { AtomicBool::new(false) }; Pass::ALL.len()];

#[derive(Clone)]
struct Behind {
    pass: Pass,
    ours: ID3D12PipelineState,
    /// Its own root signature, behind a draw.
    root: Option<ID3D12RootSignature>,
    /// Held, so that no other pipeline gets its address.
    title: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Behind {}

/// The title was given the pipeline `title` for the program of `container`, on
/// `root`: makes ours if something goes behind it.
pub(crate) fn note_pipeline(device: &ID3D12Device, container: &[u8], root: &ID3D12RootSignature, title: &ID3D12PipelineState) {
    if !armed() {
        return;
    }
    let Some(digest) = container.get(4..20) else { return };
    let Some(&(_, pass)) = BEHIND.iter().find(|(own, _)| own == digest) else { return };
    let mut made = held(&MADE);
    if made.iter().any(|one| one.title == *title) {
        return;
    }
    if made.len() == MOST {
        tracing::warn!(?pass, "max ray tracing: more pipelines than are known");
        return;
    }
    let own = if pass == Pass::Drawn {
        match own_root(device) {
            Ok(own) => Some(own),
            Err(why) => {
                tracing::warn!(?pass, %why, "max ray tracing: a pass of ours is not made");
                return;
            }
        }
    } else {
        None
    };
    let root = own.as_ref().unwrap_or(root);
    let code = pass.code();
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer nobody counts.
        pRootSignature: unsafe { std::mem::transmute_copy(root) },
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: a complete description; code and root signature outlive the call.
    match unsafe { device.CreateComputePipelineState(&desc) } {
        Ok(ours) => {
            let at = made.len();
            made.push(Behind { pass, ours, root: own, title: title.clone() });
            OF_TITLE[at].store(title.as_raw() as usize, Relaxed);
            COUNT.store(at + 1, Release);
        }
        Err(error) => tracing::warn!(?pass, %error, "max ray tracing: a pass of ours is not made; {} stay the game's", pass.what()),
    }
}

/// The title's two tables as the constants its programs read them from.
fn own_root(device: &ID3D12Device) -> Result<ID3D12RootSignature, String> {
    let table = |register| D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: register, RegisterSpace: 3, Num32BitValues: 1 } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let parameters = [table(0), table(1)];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: 2,
        pParameters: parameters.as_ptr(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
        ..Default::default()
    };
    let mut blob = None;
    // SAFETY: a complete description, alive for the call; the bytes are the
    // blob's own.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).map_err(|e| e.to_string())?;
        let blob = blob.ok_or("no root signature")?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes).map_err(|e| e.to_string())
    }
}

/// The title's work, that some of ours has to do again on the same groups.
pub(crate) type Again<'a> = &'a dyn Fn(&ID3D12GraphicsCommandList);

/// Right behind a dispatch or a draw of the title's with its pipeline `title`;
/// `tables`: the words of its first two graphics tables. `true`: a root
/// signature of ours is bound, and the title's compute state and pipeline have to
/// be bound again.
///
/// # Safety
/// `list` is open, with the title's root signature, tables and that pipeline
/// bound; `again` records the dispatch once more.
#[inline]
#[must_use]
pub(crate) unsafe fn follow(list: &ID3D12GraphicsCommandList, title: usize, again: Again<'_>, tables: impl Fn() -> Option<[u32; 2]>) -> bool {
    let count = COUNT.load(Acquire);
    if count == 0 {
        return false;
    }
    let Some(at) = OF_TITLE[..count.min(MOST)].iter().position(|own| own.load(Relaxed) == title) else { return false };
    // SAFETY: by contract.
    unsafe { record(list, at, again, tables()) }
}

fn all_written() -> D3D12_RESOURCE_BARRIER {
    // Of no single resource: whatever was written is there.
    D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }
}

/// # Safety
/// As [`follow`].
unsafe fn record(list: &ID3D12GraphicsCommandList, at: usize, again: Again<'_>, tables: Option<[u32; 2]>) -> bool {
    let size = size();
    if size == [0; 2] {
        return false;
    }
    let Some(Behind { pass, ours, root, title }) = held(&MADE).get(at).cloned() else { return false };
    if root.is_some() && tables.is_none() {
        return false;
    }
    // SAFETY: by contract; live pipelines on the bound root signature.
    unsafe {
        list.ResourceBarrier(&[all_written()]);
        if let (Some(root), Some(tables)) = (&root, tables) {
            list.SetComputeRootSignature(root);
            list.SetComputeRoot32BitConstant(0, tables[0], 0);
            list.SetComputeRoot32BitConstant(1, tables[1], 0);
        }
        list.SetPipelineState(&ours);
        match pass.group() {
            Some(side) => list.Dispatch(size[0].div_ceil(side), size[1].div_ceil(side), 1),
            None => again(list),
        }
        list.ResourceBarrier(&[all_written()]);
        list.SetPipelineState(&title);
    }
    if matches!(pass, Pass::Trace | Pass::Drawn) {
        TRACED.store(surfaces::now(), Relaxed);
    }
    if !RAN[pass as usize].load(Relaxed) && !RAN[pass as usize].swap(true, Relaxed) {
        tracing::info!(?size, "max ray tracing: {} go to Ray Reconstruction as they came", pass.what());
    }
    root.is_some()
}

// ---- the textures ----------------------------------------------------------------

/// Width and height of our textures; 0: none.
static SIZE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// The picture in which a trace was kept last.
static TRACED: AtomicU64 = AtomicU64::new(0);

fn size() -> [u32; 2] {
    [0, 1].map(|i| SIZE[i].load(Acquire))
}

struct Kept {
    textures: [ID3D12Resource; VIEWS as usize],
    size: [u32; 2],
}

struct Ours {
    /// What the passes read first, written by us at any time.
    _told: ID3D12Resource,
    words: *mut u32,
    /// What they leave for the log.
    _seen: ID3D12Resource,
    seen: *const u32,
    now: Option<Kept>,
    set: u32,
    old: Vec<(u64, Kept)>,
    failed: bool,
}

// SAFETY: D3D12 objects are free-threaded; the mapped words are written under
// the lock alone.
unsafe impl Send for Ours {}

static OURS: Mutex<Option<Ours>> = Mutex::new(None);

fn committed(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: complete descriptions and an out slot.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }.map_err(|e| e.to_string())?;
    made.ok_or_else(|| "nothing made".to_owned())
}

impl Ours {
    fn create(heap: &IdentityHeap) -> Result<Ours, String> {
        let slots = heap.plan().slots();
        if slots > FIRST_SLOT || SEEN_SLOT >= heap.plan().made() || heap.plan().made() == heap.plan().count() {
            return Err(format!("the game has {slots} views, no room is left for ours"));
        }
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 256,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let told = committed(heap.device(), D3D12_HEAP_TYPE_UPLOAD, &desc, D3D12_RESOURCE_STATE_GENERIC_READ)?;
        let mut words = std::ptr::null_mut();
        // SAFETY: an upload buffer, mapped for good; a slot of the live heap that
        // the title does not have.
        unsafe {
            told.Map(0, None, Some(&mut words)).map_err(|e| e.to_string())?;
            words.cast::<[u32; 64]>().write([0; 64]);
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: 64, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
                },
            };
            heap.device().CreateShaderResourceView(&told, Some(&view), heap.visible_cpu(FIRST_SLOT));
        }
        // Written by the card where the processor reads it.
        desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let near = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        let mut numbers = std::ptr::null_mut();
        // SAFETY: as above.
        let seen = unsafe {
            let state = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
            heap.device().CreateCommittedResource(&near, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).map_err(|e| e.to_string())?;
            let seen = made.ok_or("no numbers")?;
            seen.Map(0, None, Some(&mut numbers)).map_err(|e| e.to_string())?;
            numbers.cast::<[u32; 64]>().write([0; 64]);
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: D3D12_BUFFER_UAV { NumElements: 64, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() } },
            };
            heap.device().CreateUnorderedAccessView(&seen, None, Some(&view), heap.visible_cpu(SEEN_SLOT));
            seen
        };
        Ok(Ours { _told: told, words: words.cast(), _seen: seen, seen: numbers.cast(), now: None, set: 0, old: Vec::new(), failed: false })
    }

    /// What a pass left: how often, the size it met, four things it saw.
    fn left(&self, pass: Pass) -> [u32; SEEN] {
        // SAFETY: the mapped numbers, 64 of them.
        std::array::from_fn(|i| unsafe { self.seen.add(pass as usize * SEEN + i).read_volatile() })
    }

    /// One line of each pass for the log.
    fn tell(&self, render: [u32; 2]) {
        for pass in Pass::ALL.into_iter().filter(|pass| *pass != Pass::Drawn) {
            let recorded = RAN[pass as usize].load(Relaxed) || pass == Pass::Trace && RAN[Pass::Drawn as usize].load(Relaxed);
            let [times, w, h, a, b, c, d, more] = self.left(pass);
            let f = f32::from_bits;
            let saw = match pass {
                Pass::Words => format!("word {a:08x}"),
                Pass::Energy => format!("scales {} {} exposure {} packed {d} narrowed {}", f(a), f(b), f(c), f(more)),
                Pass::Layers => format!("owners {a}x{b} at {c},{d}"),
                Pass::Trace | Pass::Drawn => format!("distance {} owner {b:08x} depth {c}x{d}", f(a)),
            };
            tracing::info!("max ray tracing: check: {:?}: recorded {recorded}, ran {times} times, picture {}x{}, theirs {w}x{h}, {saw}", pass, render[0], render[1]);
        }
    }

    fn resize(&mut self, heap: &IdentityHeap, size: [u32; 2], now: u64) -> Result<(), String> {
        let texture = |format| {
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
            committed(heap.device(), D3D12_HEAP_TYPE_DEFAULT, &desc, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)
        };
        let [a, b, c] = FORMATS.map(texture);
        let textures = [a?, b?, c?];
        let first = FIRST_SLOT + 1 + self.set % SETS * VIEWS;
        self.set += 1;
        // SAFETY: slots of ours that no list on its way reads; the mapped words,
        // the size last: a pass that sees it finds the slots there.
        unsafe {
            for (i, texture) in textures.iter().enumerate() {
                heap.device().CreateUnorderedAccessView(texture, None, None, heap.visible_cpu(first + i as u32));
            }
            for (at, word) in [(2, first), (3, first + 1), (4, first + 2), (0, size[0]), (1, size[1])] {
                self.words.add(at).write_volatile(word);
            }
        }
        if let Some(old) = self.now.replace(Kept { textures, size }) {
            self.old.push((now, old));
        }
        SIZE[0].store(size[0], Release);
        SIZE[1].store(size[1], Release);
        Ok(())
    }
}

/// How far the rays of a picture went, and whose they are.
pub(super) struct Trace {
    pub hit: ID3D12Resource,
    pub owner: ID3D12Resource,
}

/// Ray Reconstruction makes a picture of `render`, its `now`th: our textures get
/// that size, and what was traced for it is given, if it was.
pub(super) fn picture(render: [u32; 2], now: u64) -> Option<Trace> {
    if !armed() {
        return None;
    }
    let heap = identity::get()?;
    let mut ours = held(&OURS);
    if ours.is_none() {
        match Ours::create(heap) {
            Ok(made) => *ours = Some(made),
            Err(why) => {
                static SAID: AtomicBool = AtomicBool::new(false);
                if !SAID.swap(true, Relaxed) {
                    tracing::warn!("max ray tracing: without its own passes: {why}");
                }
                return None;
            }
        }
    }
    let ours = ours.as_mut()?;
    ours.old.retain(|(since, _)| now < since + super::rays::GONE);
    if ours.now.as_ref().is_none_or(|kept| kept.size != render) && !ours.failed {
        if let Err(why) = ours.resize(heap, render, now) {
            tracing::warn!("max ray tracing: without its own passes: {why}");
            ours.failed = true;
        }
    }
    static PICTURES: AtomicU64 = AtomicU64::new(0);
    if PATIENCE.contains(&PICTURES.fetch_add(1, Relaxed)) {
        ours.tell(render);
    }
    let kept = ours.now.as_ref().filter(|kept| kept.size == render)?;
    let traced = TRACED.load(Relaxed);
    let fresh = traced != 0 && now.saturating_sub(traced) <= FRESH;
    fresh.then(|| Trace { hit: kept.textures[1].clone(), owner: kept.textures[2].clone() })
}

#[cfg(test)]
#[path = "raw_tests.rs"]
mod tests;
