//! What frame generation reads of a frame, from its upscale request to its
//! present.
//!
//! The request comes on a thread that records, the present on the one that
//! feeds the queues, and by then the title may draw the next frame into the
//! same textures. So depth and motion are copied where the request is recorded
//! ([`keep`]) and wait under the frame's number until its present takes them
//! ([`take`]).
//!
//! The copy is a small compute pass: it reads the title's textures as shaders
//! may read them there already, so not one barrier touches them.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::camera::View;
use super::dlss::Request;
use crate::error::{Error, Result, Step, hr};
use crate::present::transition;

/// Copies taken in turn: Streamline reads a frame's after its present, in work
/// of its own.
const SETS: usize = 4;
/// The state the copies rest in: read by any shader but a pixel's.
pub(super) const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// `shaders/frame_inputs.hlsl`, compiled by the build.
static CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/frame_inputs.dxil"));

/// Copies of one frame's depth and motion.
pub(super) struct Set {
    pub depth: ID3D12Resource,
    pub motion: ID3D12Resource,
    of: [[u32; 2]; 2],
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Set {}
// SAFETY: as above.
unsafe impl Sync for Set {}

/// The pass and its textures, made with the swap chain.
struct Kit {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    step: u32,
    sets: [Option<Arc<Set>>; SETS],
    /// Sets of another size, until no list can use them.
    old: Vec<(u64, Arc<Set>)>,
    next: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Kit {}

static KIT: Mutex<Option<Kit>> = Mutex::new(None);

/// A frame, from its upscale request to its present.
pub(crate) struct Inputs {
    pub(super) set: Arc<Set>,
    pub(super) request: Request,
    pub(super) view: View,
    pub(super) reset: bool,
}

// SAFETY: the request's pointers are not used after the request (only its
// numbers are); the set is free-threaded.
unsafe impl Send for Inputs {}

static WAITING: Mutex<Vec<(u64, Inputs)>> = Mutex::new(Vec::new());
/// Presents that found nothing under their number.
pub(super) static WITHOUT: AtomicU64 = AtomicU64::new(0);

pub(super) fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn refuse(shape: &'static str) -> Error {
    Error::Unsupported { step: Step::Pipeline, shape }
}

/// How a shader reads a depth or motion texture of this format.
fn readable(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_R24_UNORM_X8_TYPELESS => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R16G16_TYPELESS | DXGI_FORMAT_R16G16_FLOAT => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS | DXGI_FORMAT_R32G32_FLOAT => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => DXGI_FORMAT_R16G16B16A16_FLOAT,
        _ => return None,
    })
}

/// Makes the pass, on the title's device.
pub(crate) fn prepare(device: &ID3D12Device) -> Result<()> {
    let kit = Kit::create(device)?;
    *held(&KIT) = Some(kit);
    Ok(())
}

impl Kit {
    fn create(device: &ID3D12Device) -> Result<Kit> {
        let range = |kind, count| D3D12_DESCRIPTOR_RANGE { RangeType: kind, NumDescriptors: count, OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND, ..Default::default() };
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 2), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 2)];
        let parameters = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 4 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: parameters.as_ptr(), ..Default::default() };
        let mut blob = None;
        // SAFETY: a complete description that lives for the call.
        hr(Step::Pipeline, unsafe { D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1_0, &mut blob, None) })?;
        let blob = blob.ok_or(refuse("frame-inputs-root"))?;
        // SAFETY: the blob's own bytes.
        let bytes = unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) };
        // SAFETY: a live device and a serialized signature.
        let root: ID3D12RootSignature = hr(Step::Pipeline, unsafe { device.CreateRootSignature(0, bytes) })?;
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            // SAFETY: a borrow the description never releases.
            pRootSignature: std::mem::ManuallyDrop::new(Some(unsafe { ID3D12RootSignature::from_raw(root.as_raw()) })),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: CODE.as_ptr().cast(), BytecodeLength: CODE.len() },
            ..Default::default()
        };
        // SAFETY: a complete description.
        let pipeline: ID3D12PipelineState = hr(Step::Pipeline, unsafe { device.CreateComputePipelineState(&desc) })?;
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: 4 * SETS as u32,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        // SAFETY: a complete description.
        let heap: ID3D12DescriptorHeap = hr(Step::DescriptorHeap, unsafe { device.CreateDescriptorHeap(&desc) })?;
        // SAFETY: a live device.
        let step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
        Ok(Kit { device: device.clone(), root, pipeline, heap, step, sets: [const { None }; SETS], old: Vec::new(), next: 0 })
    }

    fn texture(&self, size: [u32; 2], format: DXGI_FORMAT) -> Result<ID3D12Resource> {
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
        hr(Step::CommittedResource, unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, REST, None, &mut made) })?;
        made.ok_or(refuse("frame-inputs-texture"))
    }

    /// Records the copies of `depth` and `motion`, the parts of the sizes `of`.
    ///
    /// # Safety
    /// `list` is recording and both textures can be read by its compute
    /// shaders there, and live until it has run.
    unsafe fn copy(&mut self, list: &ID3D12GraphicsCommandList, textures: [&ID3D12Resource; 2], of: [[u32; 2]; 2]) -> Result<Arc<Set>> {
        let formats = textures.map(|texture| {
            // SAFETY: a live texture.
            readable(unsafe { texture.GetDesc() }.Format)
        });
        let [Some(depth), Some(motion)] = formats else { return Err(refuse("frame-inputs-format")) };
        self.next += 1;
        let at = (self.next % SETS as u64) as usize;
        self.old.retain(|(since, _)| self.next < since + 4 * SETS as u64);
        if self.sets[at].as_ref().is_none_or(|set| set.of != of) {
            let made = Arc::new(Set { depth: self.texture(of[0], DXGI_FORMAT_R32_FLOAT)?, motion: self.texture(of[1], DXGI_FORMAT_R16G16_FLOAT)?, of });
            if let Some(old) = self.sets[at].replace(made) {
                self.old.push((self.next, old));
            }
        }
        let Some(set) = self.sets[at].clone() else { return Err(refuse("frame-inputs-texture")) };
        let first = at as u32 * 4 * self.step;
        // SAFETY: slots of this heap that no running list uses (their set's
        // turn came round); live textures; the list by contract.
        unsafe {
            let cpu = self.heap.GetCPUDescriptorHandleForHeapStart().ptr + first as usize;
            let slot = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu + (i * self.step) as usize };
            for (i, (texture, format)) in textures.into_iter().zip([depth, motion]).enumerate() {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                };
                self.device.CreateShaderResourceView(texture, Some(&desc), slot(i as u32));
            }
            self.device.CreateUnorderedAccessView(&set.depth, None, None, slot(2));
            self.device.CreateUnorderedAccessView(&set.motion, None, None, slot(3));
            list.ResourceBarrier(&[transition(&set.depth, REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS), transition(&set.motion, REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRootDescriptorTable(0, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(first) });
            let sizes = [of[0][0], of[0][1], of[1][0], of[1][1]];
            list.SetComputeRoot32BitConstants(1, 4, sizes.as_ptr().cast(), 0);
            let groups = |i: usize| of[0][i].max(of[1][i]).div_ceil(8);
            list.Dispatch(groups(0), groups(1), 1);
            list.ResourceBarrier(&[transition(&set.depth, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, REST), transition(&set.motion, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, REST)]);
        }
        Ok(set)
    }
}

/// Keeps what frame generation needs of the frame `number`, whose upscale
/// request is being recorded on this thread; nothing while no frames are to be
/// generated. A frame that cannot be kept is shown alone.
///
/// # Safety
/// As [`super::dlss::Context::enlarge`]; the caller sets its state again.
pub unsafe fn keep(list: &ID3D12GraphicsCommandList, number: u64, request: &Request) {
    if super::wanted() == 0 || !request.sound() {
        return;
    }
    let Some(view) = request.view() else { return };
    let made = {
        let mut kit = held(&KIT);
        let Some(kit) = kit.as_mut() else { return };
        // SAFETY: live textures by contract; borrowed, never released here.
        let [depth, motion] = [request.depth, request.motion].map(|given| std::mem::ManuallyDrop::new(unsafe { ID3D12Resource::from_raw(given.resource) }));
        // SAFETY: by contract.
        unsafe { kit.copy(list, [&depth, &motion], [request.render, request.motion_size()]) }
    };
    match made {
        Ok(set) => {
            let mut waiting = held(&WAITING);
            if waiting.len() >= 8 {
                waiting.remove(0);
            }
            waiting.push((number, Inputs { set, request: *request, view, reset: request.reset }));
        }
        Err(why) => enginehook_telemetry::once! {
            tracing::warn!(%why, "frame generation: a frame's depth and motion could not be kept: such frames are shown alone (said once)");
        },
    }
}

/// What was kept of the frame `number`. Frames before it that never came to a
/// present are dropped; that one of them began anew still counts.
pub(crate) fn take(number: u64) -> Option<Inputs> {
    let mut waiting = held(&WAITING);
    if waiting.is_empty() {
        return None;
    }
    let mut reset = false;
    let mut found = None;
    waiting.retain_mut(|(of, _)| *of >= number || { reset = true; false });
    if let Some(at) = waiting.iter().position(|(of, _)| *of == number) {
        let (_, mut inputs) = waiting.remove(at);
        inputs.reset |= reset;
        found = Some(inputs);
    }
    if found.is_none() {
        WITHOUT.fetch_add(1, Relaxed);
    }
    found
}
