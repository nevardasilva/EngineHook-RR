//! The title's surfaces (colours, the way they face, how smooth they are, what
//! they mirror head on), kept for Ray Reconstruction ([`super::rays`]).
//!
//! Which targets they are is said by their formats alone: the last six bound
//! at once with a depth target, seen in [`SURFACES`] (from Tequila's native
//! renderer, `render/rr.rs`, after Darner's; GPL-3.0-or-later). Where Tequila
//! reads them as they lie, here nobody knows a texture's layout at the end of
//! the frame: the title's barriers pass through. So each is copied right behind
//! the title's own barrier that ends its drawing, where the layout is the one
//! the barrier named, on the list that recorded it. The copies are ours and
//! rest in one state. A copy touches none of the list's bind state.
//!
//! All of it is on the direct queue, in the title's order, so one set of
//! copies a size is enough: the next frame's are written behind this frame's
//! picture.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::inputs::{REST, held};
use crate::console::list::ConsoleTexture;
use crate::present::transition;

/// The formats the title's surfaces are seen in. The first has the colours,
/// the second how smooth they are (red) and the way they face, the third what
/// they mirror head on. The title draws its world into two sets that differ in
/// the fifth: with how things moved, and without.
const SURFACES: [[i32; 6]; 2] = [[29, 28, 28, 28, 34, 28], [29, 28, 28, 28, 28, 28]];
/// What was bound so many pictures ago still counts: a frame's lists are
/// recorded beside each other.
const FRESH: u64 = 12;
/// Sets of targets looked out for at once.
const WATCHED: usize = 8;

/// A render target view's texture.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    resource: usize,
    format: i32,
    size: [u32; 2],
}

/// Ray Reconstruction can run here: views are noted from the start.
static THERE: AtomicBool = AtomicBool::new(false);
/// From one target's descriptor to the next.
static STEP: AtomicUsize = AtomicUsize::new(0);
/// It makes the pictures just now.
static ON: AtomicBool = AtomicBool::new(false);
/// Pictures the title asked for since the start.
static NOW: AtomicU64 = AtomicU64::new(1);

static TARGETS: Mutex<Option<HashMap<usize, Target>>> = Mutex::new(None);

struct Watch {
    textures: [usize; 3],
    size: [u32; 2],
    seen: u64,
}

/// Our copies of one size.
struct Home {
    size: [u32; 2],
    textures: [ID3D12Resource; 3],
    /// The picture each was last copied for.
    copied: [u64; 3],
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Home {}

struct Kept {
    watched: Vec<Watch>,
    homes: Vec<Home>,
    /// Those of a size no longer drawn, until no list can use them.
    old: Vec<(u64, Home)>,
    /// Other sets of targets seen, for the log where the surfaces are not found.
    others: Vec<(Vec<i32>, [u32; 2])>,
    /// Barriers on the surfaces that ended no drawing for us, for the same.
    passed: Vec<String>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { watched: Vec::new(), homes: Vec::new(), old: Vec::new(), others: Vec::new(), passed: Vec::new() });

/// Views are noted from here on.
pub(super) fn there(device: &ID3D12Device) {
    // SAFETY: a live device.
    STEP.store(unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) } as usize, Relaxed);
    THERE.store(true, Relaxed);
}

/// `count` targets bound by the first one's handle alone lie side by side.
pub(crate) fn bound_from(first: D3D12_CPU_DESCRIPTOR_HANDLE, count: u32) {
    let step = STEP.load(Relaxed);
    let all: [_; 8] = std::array::from_fn(|i| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + i * step });
    bound(&all[..count.min(8) as usize]);
}

/// A picture is asked for, with Ray Reconstruction or without: its number.
pub(super) fn picture(on: bool) -> u64 {
    ON.store(on, Relaxed);
    NOW.fetch_add(1, Relaxed) + 1
}

/// The number of the picture that is recorded, 0 before the first.
pub(super) fn now() -> u64 {
    NOW.load(Relaxed)
}

/// Whether surfaces are wanted (one load).
#[inline]
pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

/// A render target view was written at the native handle `at`.
pub(crate) fn note_target(at: usize, resource: Option<&ID3D12Resource>, view: &D3D12_RENDER_TARGET_VIEW_DESC) {
    if !THERE.load(Relaxed) {
        return;
    }
    let target = resource.filter(|_| view.ViewDimension == D3D12_RTV_DIMENSION_TEXTURE2D).map(|resource| {
        // SAFETY: a live resource.
        let desc = unsafe { resource.GetDesc() };
        let format = if view.Format == DXGI_FORMAT_UNKNOWN { desc.Format } else { view.Format };
        Target { resource: resource.as_raw() as usize, format: format.0, size: [desc.Width as u32, desc.Height] }
    });
    let mut targets = held(&TARGETS);
    let targets = targets.get_or_insert_default();
    match target {
        Some(target) => targets.insert(at, target),
        None => targets.remove(&at),
    };
}

/// These targets are bound at once (native handles), with a depth target.
pub(crate) fn bound(colors: &[D3D12_CPU_DESCRIPTOR_HANDLE]) {
    if colors.len() < 4 {
        return;
    }
    let mut all = [None; 8];
    {
        let targets = held(&TARGETS);
        let Some(targets) = targets.as_ref() else { return };
        for (one, color) in all.iter_mut().zip(colors) {
            *one = targets.get(&color.ptr).copied();
        }
    }
    let all = &all[..colors.len().min(8)];
    let now = NOW.load(Relaxed);
    let mut kept = held(&KEPT);
    if let Some((textures, size)) = surfaces(all) {
        if let Some(watch) = kept.watched.iter_mut().find(|watch| watch.textures == textures) {
            (watch.size, watch.seen) = (size, now);
            return;
        }
        kept.watched.retain(|watch| now.saturating_sub(watch.seen) <= FRESH);
        if kept.watched.len() >= WATCHED {
            kept.watched.remove(0);
        }
        kept.watched.push(Watch { textures, size, seen: now });
    } else if kept.others.len() < 16 {
        let formats: Vec<i32> = all.iter().map(|one| one.map_or(-1, |one| one.format)).collect();
        let size = all[0].map_or([0; 2], |one| one.size);
        if !kept.others.contains(&(formats.clone(), size)) {
            kept.others.push((formats, size));
        }
    }
}

/// The first three textures and their size, if these are the surfaces.
fn surfaces(all: &[Option<Target>]) -> Option<([usize; 3], [u32; 2])> {
    let first = (*all.first()?)?;
    let fits = SURFACES.iter().any(|of| of.len() == all.len() && all.iter().zip(of).all(|(one, format)| one.is_some_and(|one| one.format == *format && one.size == first.size)));
    let of = |i: usize| all[i].map(|one| one.resource);
    fits.then_some(())?;
    Some(([of(0)?, of(1)?, of(2)?], first.size))
}

const RENDER_TARGET: u32 = D3D12_BARRIER_LAYOUT_RENDER_TARGET.0 as u32;

/// Whether a checked barrier ends the drawing into a target, with its layout
/// settled for all of the texture.
fn leaves(barrier: &ConsoleTexture) -> bool {
    /// The console's present layout, which the host knows as another.
    const CONSOLE_PRESENT: u32 = 31;
    let split = D3D12_BARRIER_SYNC_SPLIT.0 as u32;
    let none = D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32;
    let r = barrier.range;
    // `IndexOrFirstMipLevel` all; subresource index 0; or mip, array and plane 0.
    let first = r[0] == u32::MAX || (r[0] == 0 && (r[1] == 0 || (r[2] == 0 && r[4] == 0)));
    barrier.layout[0] == RENDER_TARGET
        && barrier.layout[1] != RENDER_TARGET
        && barrier.layout[1] != u32::MAX
        && barrier.layout[1] != CONSOLE_PRESENT
        && barrier.sync[1] & split == 0
        && barrier.access[1] & none == 0
        && first
}

/// The barrier to where a copy reads, and the one back to what the title named.
fn around(barrier: &ConsoleTexture) -> [ConsoleTexture; 2] {
    let copy = [D3D12_BARRIER_SYNC_COPY.0 as u32, D3D12_BARRIER_ACCESS_COPY_SOURCE.0 as u32, D3D12_BARRIER_LAYOUT_COPY_SOURCE.0 as u32];
    let to = ConsoleTexture {
        sync: [barrier.sync[1], copy[0]],
        access: [barrier.access[1], copy[1]],
        layout: [barrier.layout[1], copy[2]],
        flags: 0,
        ..*barrier
    };
    let back = ConsoleTexture { sync: [copy[0], barrier.sync[1]], access: [copy[1], barrier.access[1]], layout: [copy[2], barrier.layout[1]], ..to };
    [to, back]
}

/// The title's texture barriers `barriers` were just recorded into the direct
/// list `list`: a surface whose drawing one of them ended is copied. `emit`
/// records barriers.
pub(crate) fn after_barriers(list: &ID3D12GraphicsCommandList7, barriers: &[ConsoleTexture], emit: impl Fn(&[ConsoleTexture])) {
    if !barriers.iter().any(|barrier| barrier.layout[0] == RENDER_TARGET) {
        return;
    }
    for (at, barrier) in barriers.iter().enumerate() {
        // Another barrier of the same call on it: its layout is not this one's.
        if !leaves(barrier) || barriers.iter().enumerate().any(|(i, other)| i != at && other.resource == barrier.resource) {
            passed(barrier);
            continue;
        }
        let mut kept = held(&KEPT);
        let Some((index, size)) = kept.watched.iter().find_map(|w| w.textures.iter().position(|t| *t == barrier.resource as usize).map(|i| (i, w.size))) else {
            continue;
        };
        // SAFETY: the barrier's live native texture, borrowed.
        let Some(from) = (unsafe { ID3D12Resource::from_raw_borrowed(&barrier.resource) }) else { continue };
        // SAFETY: as above.
        let desc = unsafe { from.GetDesc() };
        // (Its memory may be another texture's by now.)
        let same = desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
            && [desc.Width as u32, desc.Height] == size
            && desc.DepthOrArraySize == 1
            && desc.SampleDesc.Count == 1
            && (27..=29).contains(&desc.Format.0);
        if !same {
            continue;
        }
        let now = NOW.load(Relaxed);
        let to = match kept.home(from, size, now) {
            Ok(home) => {
                home.copied[index] = now;
                home.textures[index].clone()
            }
            Err(why) => {
                enginehook_telemetry::once! {
                    tracing::warn!("ray reconstruction: no copy of the game's surfaces: {why} (said once)");
                }
                continue;
            }
        };
        drop(kept);
        let place = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer nobody counts.
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let [reads, back] = around(barrier);
        emit(&[reads]);
        // SAFETY: a list that is recording; both textures are live, of one size
        // and one family of formats, the title's in the layout just named and
        // ours at rest; ours are kept until no list can use them.
        unsafe {
            list.ResourceBarrier(&[transition(&to, REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyTextureRegion(&place(&to), 0, 0, 0, &place(from), None);
            list.ResourceBarrier(&[transition(&to, D3D12_RESOURCE_STATE_COPY_DEST, REST)]);
        }
        emit(&[back]);
    }
}

/// Remembers a barrier on a surface that leaves the drawing and is not copied.
fn passed(barrier: &ConsoleTexture) {
    if barrier.layout[0] != RENDER_TARGET {
        return;
    }
    let mut kept = held(&KEPT);
    if kept.passed.len() < 8 && kept.watched.iter().any(|w| w.textures.contains(&(barrier.resource as usize))) {
        let text = format!("sync {:x?} access {:x?} layout {:x?} range {:x?}", barrier.sync, barrier.access, barrier.layout, barrier.range);
        if !kept.passed.contains(&text) {
            kept.passed.push(text);
        }
    }
}

impl Kept {
    /// Our copies of this size, made where there are none.
    fn home(&mut self, like: &ID3D12Resource, size: [u32; 2], now: u64) -> Result<&mut Home, String> {
        self.old.retain(|(since, _)| now < since + 64);
        if let Some(at) = self.homes.iter().position(|home| home.size == size) {
            return Ok(&mut self.homes[at]);
        }
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: a live resource answers its device.
        unsafe { like.GetDevice(&mut device) }.map_err(|e| e.to_string())?;
        let device = device.ok_or("no device")?;
        let make = || {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: size[0].into(),
                Height: size[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_TYPELESS,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: complete descriptions and an out slot.
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, REST, None, &mut made) }.map_err(|e| e.to_string())?;
            made.ok_or_else(|| "no texture".to_owned())
        };
        let textures = [make()?, make()?, make()?];
        tracing::info!(?size, "ray reconstruction: the game's surfaces are found and kept");
        // Two sizes at most: a picture in the picture, and a size gone by.
        if self.homes.len() >= 2 {
            let oldest = (0..self.homes.len()).min_by_key(|&i| self.homes[i].copied.iter().max().copied()).unwrap_or(0);
            let gone = self.homes.remove(oldest);
            self.old.push((now, gone));
        }
        self.homes.push(Home { size, textures, copied: [0; 3] });
        self.homes.last_mut().ok_or_else(|| "no copies".to_owned())
    }
}

/// The copies for a picture drawn in `render`; an error says what is missing.
pub(super) fn find(render: [u32; 2]) -> Result<[ID3D12Resource; 3], String> {
    let now = NOW.load(Relaxed);
    let kept = held(&KEPT);
    let Some(home) = kept.homes.iter().find(|home| home.size == render) else {
        let sizes: Vec<_> = kept.watched.iter().map(|w| w.size).collect();
        return Err(format!("the game's surfaces are not found for {render:?} (bound: {sizes:?}, copied: {:?})", kept.homes.iter().map(|h| h.size).collect::<Vec<_>>()));
    };
    if home.copied.iter().any(|at| now.saturating_sub(*at) > FRESH) {
        return Err("the game draws no surfaces just now".into());
    }
    Ok(home.textures.clone())
}

/// The other sets of targets seen, for the log.
pub(super) fn others() -> String {
    let kept = held(&KEPT);
    format!("{:?}; barriers not taken: {:?}", kept.others, kept.passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(format: i32, resource: usize) -> Option<Target> {
        Some(Target { resource, format, size: [2560, 1440] })
    }

    #[test]
    fn the_surfaces_are_six_targets_of_these_formats_and_one_size() {
        let all = |fifth: i32| [target(29, 1), target(28, 2), target(28, 3), target(28, 4), target(fifth, 5), target(28, 6)];
        for fifth in [34, 28] {
            assert_eq!(surfaces(&all(fifth)), Some(([1, 2, 3], [2560, 1440])));
        }
        assert_eq!(surfaces(&all(10)), None);
        assert_eq!(surfaces(&all(34)[..5]), None);
        let mut other = all(34);
        other[2] = Some(Target { size: [1280, 720], ..other[2].unwrap() });
        assert_eq!(surfaces(&other), None);
        other[2] = None;
        assert_eq!(surfaces(&other), None);
        assert_eq!(surfaces(&[]), None);
    }

    #[test]
    fn only_a_settled_end_of_drawing_is_copied_and_the_layout_comes_back() {
        let ends = ConsoleTexture {
            sync: [0x40, 0x90],
            access: [0x4, 0x80],
            layout: [RENDER_TARGET, 5],
            resource: std::ptr::null_mut(),
            range: [u32::MAX, 0, 0, 0, 0, 0],
            flags: 0,
        };
        assert!(leaves(&ends));
        for not in [
            ConsoleTexture { layout: [5, RENDER_TARGET], ..ends },
            ConsoleTexture { layout: [RENDER_TARGET, u32::MAX], ..ends },
            ConsoleTexture { layout: [RENDER_TARGET, RENDER_TARGET], ..ends },
            ConsoleTexture { sync: [0x40, 0x8000_0000], ..ends },
            ConsoleTexture { access: [0x4, 0x8000_0000], ..ends },
            ConsoleTexture { range: [1, 0, 0, 0, 0, 0], ..ends },
        ] {
            assert!(!leaves(&not), "{not:?}");
        }
        let [to, back] = around(&ends);
        assert_eq!((to.sync[0], to.access[0], to.layout[0]), (0x90, 0x80, 5));
        assert_eq!((back.sync[1], back.access[1], back.layout[1]), (0x90, 0x80, 5));
        assert_eq!((to.sync[1], to.access[1], to.layout[1]), (back.sync[0], back.access[0], back.layout[0]));
    }
}
