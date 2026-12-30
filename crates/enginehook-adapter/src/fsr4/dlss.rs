//! The title's FidelityFX technique answered by DLSS
//! ([`enginehook_d3d12::streamline::dlss`]).
//!
//! The same four imports and the same technique as FSR 4: the title draws,
//! jitters and hands over exactly what it does for that. Only who makes the
//! picture is another. The context the title holds is a number of ours.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

use enginehook_contract::refusal::{Refusal, Value, stop, stop_with};
use enginehook_d3d12::streamline::{self, dlss};
use enginehook_d3d12::upscale::ffx::{
    CreatePlan, DISPATCH_RESOURCES_AT, DISPATCH_UPSCALE_SIZE, Header, QUERY_GPU_MEMORY, QUERY_JITTER_OFFSET, QUERY_PHASE_COUNT, RESOURCE_SIZE,
};
use windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList;

use super::SEAM;
use super::decode::dispatch_facts;
use crate::device::DeviceOwner;

/// DLSS is asked for and cannot run on this PC.
pub const MISSING: Refusal = Refusal::new("dlss-not-available");
/// DLSS made no picture many frames in a row.
const FAILED: Refusal = Refusal::new("dlss-call-failed");
const CONTEXT_TWICE: Refusal = Refusal::new("dlss-context-twice");
const CONTEXT_UNKNOWN: Refusal = Refusal::new("dlss-context-unknown");

/// So many pictures in a row may fail before the game stops: a lost one is a
/// repeated picture, a card that makes none is a fault.
const PATIENCE: u32 = 120;

/// The first context's number; the next ones count on.
const FIRST: usize = 0xD155_0001;

struct Live {
    handle: usize,
    context: dlss::Context,
    failed: u32,
}

struct State {
    live: Option<Live>,
    retired: Vec<(dlss::Context, u64)>,
    made: usize,
}

static STATE: Mutex<State> = Mutex::new(State { live: None, retired: Vec::new(), made: 0 });
static RETIRING: AtomicBool = AtomicBool::new(false);
/// The flags of the title's last create, whoever answers it.
static FLAGS: AtomicU32 = AtomicU32::new(0);

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a context of DLSS waits to be freed (one load).
pub(super) fn retire_waiting() -> bool {
    RETIRING.load(Relaxed)
}

/// The title created an upscale context of `plan`.
pub(super) fn note(plan: &CreatePlan) {
    FLAGS.store(plan.flags, Relaxed);
}

/// Whether the title's `context` is one of DLSS.
pub(super) fn is(context: usize) -> bool {
    lock().live.as_ref().is_some_and(|live| live.handle == context)
}

/// The answer to the title's create, once DLSS is chosen.
pub(super) fn create(owner: &DeviceOwner, plan: &CreatePlan, percent: u8) -> usize {
    if !streamline::dlss_ready() {
        stop(SEAM, MISSING);
    }
    if lock().live.is_some() {
        stop(SEAM, CONTEXT_TWICE);
    }
    // The old context leaves first (in a reset the queue is empty).
    retire(owner, retire_waiting() && crate::device::settle::quiet(owner));
    let mut state = lock();
    let handle = FIRST + state.made;
    state.made += 1;
    state.live = Some(Live { handle, context: dlss::Context::new(), failed: 0 });
    tracing::info!(render = ?plan.max_render, display = ?plan.max_upscale, percent, flags = format_args!("{:#x}", plan.flags), "upscale: dlss answers the title's upscaler");
    handle
}

/// The title destroyed its context: it is freed once its lists are done.
pub(super) fn destroy(owner: &DeviceOwner) {
    let mut state = lock();
    let Some(live) = state.live.take() else { stop(SEAM, CONTEXT_UNKNOWN) };
    state.retired.push((live.context, owner.frame().frames()));
    RETIRING.store(true, Relaxed);
}

/// Frees the contexts no list can use any more: all of them when the queue is
/// `quiet`, else those two frame ends old, behind a signal waited for.
pub(super) fn retire(owner: &DeviceOwner, quiet: bool) {
    let ready: Vec<dlss::Context> = {
        let mut state = lock();
        let closes = owner.frame().frames();
        let (ready, waiting): (Vec<_>, Vec<_>) = state.retired.drain(..).partition(|(_, at)| quiet || closes >= at + 2);
        state.retired = waiting;
        RETIRING.store(!state.retired.is_empty(), Relaxed);
        ready.into_iter().map(|(context, _)| context).collect()
    };
    if ready.is_empty() {
        return;
    }
    super::hooks::prove_done(owner);
    for context in ready {
        // SAFETY: every list submitted before is done, and no open one can
        // name it (two frame ends, or a quiet queue).
        unsafe { context.free() };
    }
}

/// The title's three questions, answered as FidelityFX does.
///
/// # Safety
/// `desc` is one of the title's known queries, complete.
pub(super) unsafe fn query(desc: *mut Header) {
    // SAFETY: by contract: the fields of `ffx_upscale.h`, on the title's stack.
    unsafe {
        let at = desc.cast::<u8>();
        match (*desc).kind {
            QUERY_PHASE_COUNT => {
                let [render, display] = at.add(0x10).cast::<[u32; 2]>().read_unaligned();
                let out = at.add(0x18).cast::<*mut i32>().read_unaligned();
                if !out.is_null() {
                    out.write_unaligned(dlss::phase_count(render, display));
                }
            }
            QUERY_JITTER_OFFSET => {
                let [index, count] = at.add(0x10).cast::<[i32; 2]>().read_unaligned();
                let out = at.add(0x18).cast::<[*mut f32; 2]>().read_unaligned();
                for (out, value) in out.into_iter().zip(dlss::jitter(index, count)) {
                    if !out.is_null() {
                        out.write_unaligned(value);
                    }
                }
            }
            QUERY_GPU_MEMORY => {
                // 0 = not told.
                let out = at.add(0x10).cast::<*mut [u64; 2]>().read_unaligned();
                if !out.is_null() {
                    out.write_unaligned([0; 2]);
                }
            }
            _ => {}
        }
    }
}

/// The D3D12 state of a FidelityFX one (`FfxApiResourceStates`), `else_` where
/// the title names none.
pub(super) fn state_of(ffx: u32, else_: u32) -> u32 {
    match ffx {
        0x1 | 0x80 => 0,
        0x2 => 0x8,
        0x4 => 0x40,
        0x8 => 0x80,
        0xC => 0xC0,
        0x10 => 0x800,
        0x20 => 0x400,
        0x14 => 0x840,
        0x100 => 0x4,
        0x200 => 0x10,
        _ => else_,
    }
}

/// The title's dispatch description as a request.
pub(super) fn request(desc: &[u8; DISPATCH_UPSCALE_SIZE]) -> dlss::Request {
    const SHADER_READ: u32 = 0x40;
    const SHADER_WRITE: u32 = 0x8;
    /// In an `FfxApiResource`: the state.
    const STATE_AT: usize = 0x28;
    let given = |index: usize, else_: u32| {
        let at = DISPATCH_RESOURCES_AT + index * RESOURCE_SIZE;
        let word = |at: usize| u32::from_le_bytes([desc[at], desc[at + 1], desc[at + 2], desc[at + 3]]);
        let resource = u64::from(word(at)) | u64::from(word(at + 4)) << 32;
        dlss::Given { resource: resource as usize as *mut _, state: state_of(word(at + STATE_AT), else_) }
    };
    let facts = dispatch_facts(desc);
    dlss::Request {
        color: given(0, SHADER_READ),
        depth: given(1, SHADER_READ),
        motion: given(2, SHADER_READ),
        exposure: facts.given[3].then(|| given(3, SHADER_READ)),
        reactive: facts.given[4].then(|| given(4, SHADER_READ)),
        transparency: facts.given[5].then(|| given(5, SHADER_READ)),
        output: given(6, SHADER_WRITE),
        flags: FLAGS.load(Relaxed),
        render: facts.render,
        size: facts.output,
        jitter: facts.jitter,
        vector_scale: facts.vector_scale,
        pre_exposure: facts.pre_exposure,
        frame_ms: facts.frame_time,
        reset: facts.reset,
        planes: [facts.near, facts.far],
        fov: facts.fov,
    }
}

/// Makes the picture. One that fails is left out and said; many in a row stop
/// the game by name.
///
/// # Safety
/// `list` is the title's open native list and the request's textures are live.
pub(super) unsafe fn dispatch(list: &ID3D12GraphicsCommandList, number: u64, model: u32, request: &dlss::Request) {
    let mut state = lock();
    let Some(live) = state.live.as_mut() else { stop(SEAM, CONTEXT_UNKNOWN) };
    // SAFETY: by contract; the title sets its state again after the call.
    match unsafe { live.context.enlarge(list, number, model, request) } {
        Ok(()) => live.failed = 0,
        Err(why) => {
            live.failed += 1;
            if live.failed <= 3 {
                tracing::warn!(?request, "upscale: dlss made no picture: {why}");
            }
            if live.failed > PATIENCE {
                stop_with(SEAM, FAILED, &[("detail", Value::Show(&why))]);
            }
        }
    }
}
