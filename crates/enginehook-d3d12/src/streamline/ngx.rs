//! NVIDIA's NGX, called through the driver's own part of it: Ray
//! Reconstruction's feature ([`super::rays`]).
//!
//! Streamline has a plugin for it, but that one makes the feature for the
//! size its mode is best at, and Ray Reconstruction takes no other: 59 % and
//! 77 % of the output are none of those. So it is made here for the size the
//! title draws. The way it is called is that of Tequila's native renderer
//! (`native/crates/tequila-pc/src/render/dlss.rs`, after Darner's `dlss.rs`;
//! both GPL-3.0-or-later). Nothing of NVIDIA's is in this program.

use std::ffi::{CStr, c_void};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
use windows::core::{Interface, PCSTR, PCWSTR};

type Params = c_void;
type Init = unsafe extern "C" fn(*const u8, i32, *const u8, *const u16, *mut c_void, u32, *const Info) -> u32;
type GetParams = unsafe extern "C" fn(*mut *mut Params) -> u32;
type Destroy = unsafe extern "C" fn(*mut Params) -> u32;
type Create = unsafe extern "C" fn(*mut c_void, i32, *mut Params, *mut *mut c_void) -> u32;
type Evaluate = unsafe extern "C" fn(*mut c_void, *const c_void, *const Params, *const c_void) -> u32;
type Release = unsafe extern "C" fn(*mut c_void) -> u32;

/// `NVSDK_NGX_FeatureCommonInfo`.
#[repr(C)]
struct Info {
    paths: *const *const u16,
    count: u32,
    internal: *mut c_void,
    log: usize,
    level: u32,
    alone: bool,
}

/// Places in the table of `NVSDK_NGX_Parameter`: the compiler puts functions
/// of one name in the reverse order.
mod slot {
    pub const SET_POINTER: usize = 0;
    pub const SET_RESOURCE: usize = 1;
    pub const SET_I32: usize = 3;
    pub const SET_U32: usize = 4;
    pub const SET_F32: usize = 6;
    pub const GET_I32: usize = 11;
    pub const GET_U32: usize = 12;
}

/// The library's named values.
#[derive(Clone, Copy)]
pub(super) struct Map(*mut Params);

macro_rules! setter {
    ($name:ident, $slot:ident, $t:ty) => {
        pub(super) fn $name(self, name: &CStr, value: $t) {
            // SAFETY: the table's function for this kind of value, by the
            // library's header; a terminated name.
            unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, $t)>(self.at(slot::$slot))(self.0, name.as_ptr().cast(), value) }
        }
    };
}

impl Map {
    fn at(self, slot: usize) -> usize {
        // SAFETY: a live object of the library's, its table first; the table
        // has 17 places.
        unsafe { (*(self.0 as *const *const usize)).add(slot).read() }
    }

    setter!(u32, SET_U32, u32);
    setter!(i32, SET_I32, i32);
    setter!(f32, SET_F32, f32);
    setter!(resource, SET_RESOURCE, *mut c_void);
    setter!(pointer, SET_POINTER, *const c_void);

    fn get(self, slot: usize, name: &CStr) -> Option<u32> {
        let mut out = 0u64;
        // SAFETY: as above; no kind of value has more than eight bytes.
        let said = unsafe {
            std::mem::transmute::<usize, unsafe extern "C" fn(*const Params, *const i8, *mut u64) -> u32>(self.at(slot))(self.0, name.as_ptr().cast(), &mut out)
        };
        well(said).then_some(out as u32)
    }
}

/// Failures are 0xBAD0_0000 and on.
fn well(said: u32) -> bool {
    said & 0xFFF0_0000 != 0xBAD0_0000
}

struct Ngx {
    allocate: GetParams,
    destroy: Destroy,
    create: Create,
    evaluate: Evaluate,
    release: Release,
}

static NGX: OnceLock<Ngx> = OnceLock::new();
/// The library is for one thread at a time.
static ONE: Mutex<()> = Mutex::new(());

/// Where the driver says its part is.
fn cores() -> Vec<String> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
    }
    const LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const REG_SZ: u32 = 2;
    let keys = [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ];
    let read = |(key, value): (&str, &str)| {
        let (key, value, mut text, mut bytes) = (wide(key), wide(value), vec![0u16; 1024], 2048u32);
        // SAFETY: terminated texts, and room for so many bytes.
        let said = unsafe { RegGetValueW(LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
        let end = text.iter().position(|&c| c == 0)?;
        (said == 0).then(|| format!(r"{}\_nvngx.dll", String::from_utf16_lossy(&text[..end]).trim_end_matches('\\')))
    };
    keys.into_iter().filter_map(read).collect()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Gets the driver's part ready, behind Streamline's own start; `models`: the
/// folder with `nvngx_dlssd.dll`. An error says why there is no Ray
/// Reconstruction.
pub(super) fn prepare(device: &ID3D12Device, models: &Path) -> Result<(), String> {
    let found = cores().into_iter().find_map(|path| {
        let file = wide(&path);
        // SAFETY: a terminated path; the driver's own library, which stays.
        unsafe { LoadLibraryExW(PCWSTR(file.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }.ok()
    });
    let library = found.ok_or("the driver has no part for it")?;
    let export = |name: &CStr| {
        // SAFETY: a library that stays, a terminated name.
        unsafe { GetProcAddress(library, PCSTR(name.as_ptr().cast())) }
            .map(|f| f as usize)
            .ok_or_else(|| format!("the driver's part has no {}", name.to_string_lossy()))
    };
    // SAFETY: the exports by their header.
    let (init, able, ngx) = unsafe {
        (
            std::mem::transmute::<usize, Init>(export(c"NVSDK_NGX_D3D12_Init_ProjectID")?),
            std::mem::transmute::<usize, GetParams>(export(c"NVSDK_NGX_D3D12_GetCapabilityParameters")?),
            Ngx {
                allocate: std::mem::transmute::<usize, GetParams>(export(c"NVSDK_NGX_D3D12_AllocateParameters")?),
                destroy: std::mem::transmute::<usize, Destroy>(export(c"NVSDK_NGX_D3D12_DestroyParameters")?),
                create: std::mem::transmute::<usize, Create>(export(c"NVSDK_NGX_D3D12_CreateFeature")?),
                evaluate: std::mem::transmute::<usize, Evaluate>(export(c"NVSDK_NGX_D3D12_EvaluateFeature")?),
                release: std::mem::transmute::<usize, Release>(export(c"NVSDK_NGX_D3D12_ReleaseFeature")?),
            },
        )
    };
    // It may look into these at any time.
    let folder: &'static [u16] = wide(&models.to_string_lossy()).leak();
    let folders: &'static [*const u16] = vec![folder.as_ptr()].leak();
    let info = Box::leak(Box::new(Info { paths: folders.as_ptr(), count: 1, internal: std::ptr::null_mut(), log: 0, level: 0, alone: false }));
    let data = wide(&std::env::temp_dir().to_string_lossy());
    // SAFETY: terminated texts, a live device, and what stays for good.
    let said = unsafe { init(super::PROJECT_ID.as_ptr().cast(), 0, super::ENGINE_VERSION.as_ptr().cast(), data.as_ptr(), device.as_raw(), 0x15, info) };
    if !well(said) {
        return Err(format!("NGX does not begin ({said:#x})"));
    }
    let mut can = std::ptr::null_mut();
    // SAFETY: a place for the answer.
    let said = unsafe { able(&mut can) };
    if !well(said) || can.is_null() {
        return Err(format!("NGX does not say what it can do ({said:#x})"));
    }
    let map = Map(can);
    // Whether its table is the one it is taken for.
    map.u32(c"enginehook.try", 0x1234_5678);
    if map.get(slot::GET_U32, c"enginehook.try") != Some(0x1234_5678) {
        return Err("NGX's parameters are laid out in a way not known here".into());
    }
    let [there, driver, why] = [c"SuperSamplingDenoising.Available", c"SuperSamplingDenoising.NeedsUpdatedDriver", c"SuperSamplingDenoising.FeatureInitResult"]
        .map(|name| map.get(slot::GET_I32, name));
    // SAFETY: what it made for us.
    unsafe { (ngx.destroy)(can) };
    if there != Some(1) {
        return Err(format!("not on this card or driver (a newer driver wanted: {driver:?}, the library's answer: {why:x?})"));
    }
    let _ = NGX.set(ngx);
    Ok(())
}

/// What a feature is made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Made {
    pub render: [u32; 2],
    pub output: [u32; 2],
    /// NVIDIA's number of the model.
    pub model: u32,
    pub hdr: bool,
    pub depth_inverted: bool,
    pub motion_jittered: bool,
    pub auto_exposure: bool,
}

impl Made {
    /// What the library calls a picture drawn so large for such an output. (It
    /// has a number for Ultra Quality, 4, but makes no feature by it; with that
    /// of Quality it takes every size.)
    pub(super) fn quality(&self) -> i32 {
        match self.render[0] as f32 / self.output[0].max(1) as f32 {
            _ if self.render == self.output => 5,
            p if p >= 0.65 => 2,
            p if p >= 0.57 => 1,
            p if p >= 0.49 => 0,
            _ => 3,
        }
    }

    /// `DLSS.Feature.Create.Flags`: high range, motion as large as the picture
    /// is drawn, jittered motion, depth the other way round, own exposure.
    pub(super) fn flags(&self) -> i32 {
        [(self.hdr, 1), (true, 2), (self.motion_jittered, 4), (self.depth_inverted, 8), (self.auto_exposure, 64)]
            .into_iter()
            .map(|(on, bit)| if on { bit } else { 0 })
            .sum()
    }
}

/// Ray Reconstruction's feature.
pub(super) struct Feature {
    handle: usize,
    params: usize,
    pub made: Made,
}

impl Feature {
    /// Makes one with work in `list`.
    ///
    /// # Safety
    /// `list` is recording; the caller sets its own state on it again.
    pub(super) unsafe fn new(list: &ID3D12GraphicsCommandList, made: Made) -> Result<Feature, String> {
        let ngx = NGX.get().ok_or("NGX is not there")?;
        let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut params = std::ptr::null_mut();
        // SAFETY: a place for the answer.
        let said = unsafe { (ngx.allocate)(&mut params) };
        if !well(said) || params.is_null() {
            return Err(format!("no parameters ({said:#x})"));
        }
        let map = Map(params);
        for (name, value) in [
            (c"CreationNodeMask", 1),
            (c"VisibilityNodeMask", 1),
            (c"Width", made.render[0]),
            (c"Height", made.render[1]),
            (c"OutWidth", made.output[0]),
            (c"OutHeight", made.output[1]),
            // Roughness beside the way surfaces face, depth as the title has it.
            (c"DLSS.Roughness.Mode", 1),
            (c"DLSS.Use.HW.Depth", 1),
            (c"RayReconstruction.Hint.Render.Preset.Performance", made.model),
            (c"RayReconstruction.Hint.Render.Preset.Balanced", made.model),
            (c"RayReconstruction.Hint.Render.Preset.Quality", made.model),
            (c"RayReconstruction.Hint.Render.Preset.UltraPerformance", made.model),
            (c"RayReconstruction.Hint.Render.Preset.UltraQuality", made.model),
            (c"RayReconstruction.Hint.Render.Preset.DLAA", made.model),
        ] {
            map.u32(name, value);
        }
        map.i32(c"PerfQualityValue", made.quality());
        map.i32(c"DLSS.Feature.Create.Flags", made.flags());
        map.i32(c"DLSS.Enable.Output.Subrects", 0);
        map.i32(c"FreeMemOnReleaseFeature", 1);
        // One model for all of it.
        map.i32(c"DLSS.Denoise.Mode", 1);
        let mut handle = std::ptr::null_mut();
        /// `NVSDK_NGX_Feature_RayReconstruction`.
        const RAY_RECONSTRUCTION: i32 = 13;
        // SAFETY: an open list by contract, the parameters just filled, a place
        // for the answer.
        let said = unsafe { (ngx.create)(list.as_raw(), RAY_RECONSTRUCTION, params, &mut handle) };
        if !well(said) || handle.is_null() {
            // SAFETY: made just now.
            unsafe { (ngx.destroy)(params) };
            return Err(format!("{:?} to {:?} is refused ({said:#x})", made.render, made.output));
        }
        Ok(Feature { handle: handle as usize, params: params as usize, made })
    }

    /// Records a picture; `tell` fills in what it is made of.
    ///
    /// # Safety
    /// As [`Feature::new`]; every resource told of lives until the list has run
    /// and is in the state the library wants: read by shaders, the output
    /// written by them. What a pointer names lives for the call.
    pub(super) unsafe fn evaluate(&self, list: &ID3D12GraphicsCommandList, tell: impl FnOnce(Map)) -> Result<(), String> {
        let ngx = NGX.get().ok_or("NGX is not there")?;
        let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tell(Map(self.params as *mut Params));
        // SAFETY: by contract; the feature and its parameters are live.
        let said = unsafe { (ngx.evaluate)(list.as_raw(), self.handle as *const c_void, self.params as *const Params, std::ptr::null()) };
        if well(said) { Ok(()) } else { Err(format!("the library refuses a picture ({said:#x})")) }
    }

    /// Gives its memory back.
    ///
    /// # Safety
    /// No list that used it is still running or can still be submitted.
    pub(super) unsafe fn free(self) {
        let Some(ngx) = NGX.get() else { return };
        let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: made by the library for us; by contract unused.
        unsafe {
            (ngx.release)(self.handle as *mut c_void);
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}
