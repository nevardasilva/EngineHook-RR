//! NVIDIA Streamline: DLSS, DLSS frame generation and Reflex.
//!
//! The way it is driven is that of larp-dilih 1.2.2 and Darner (both
//! GPL-3.0-or-later): manual hooking, so only the objects handed to
//! `slUpgradeInterface` are proxies. The direct queue is made through the
//! proxy of the device and the native queue behind it does all our work; the
//! window's swap chain is Streamline's, and one `Present` of ours becomes the
//! generated frames and the title's own, at the driver's pace.
//!
//! - [`start`] loads it before the device exists, [`attach`] gives it the
//!   device; what is missing is said in the log and in the menu's row, and the
//!   game runs without it, on exactly the path it has otherwise.
//! - [`numbers`]: one number per frame, from the title's own frame marks. Reflex's
//!   sleep and markers, DLSS and frame generation all name a frame by it.
//! - [`dlss`]: the title's upscale request answered by DLSS.
//! - [`rays`]: the same with Ray Reconstruction, by way of [`ngx`], from the
//!   surfaces [`surfaces`] keeps.
//! - [`raw`]: the rays of reflections for it, as they came.
//! - [`inputs`]: what frame generation reads of a frame, kept from its upscale
//!   request to its present.
//! - [`generation`]: the present itself.
//!
//! NVIDIA's files are never shipped or downloaded: they are read from the
//! folder [`FOLDER`] beside the program.

pub mod abi;
pub mod camera;
pub mod dlss;
pub mod generation;
pub mod inputs;
mod ngx;
pub mod numbers;
pub mod raw;
pub mod rays;
pub(crate) mod surfaces;

use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC,
    D3D12_MEASUREMENTS_ACTION_KEEP_ALL, ID3D12CommandQueue, ID3D12Device, ID3D12Device6,
};
use windows::Win32::Graphics::Dxgi::{IDXGIFactory2, IDXGIFactory6};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, LoadLibraryW,
};
use windows::core::{Interface, PCSTR, PCWSTR};

/// The folder beside the program that holds NVIDIA's files.
pub const FOLDER: &str = "streamline";
/// In it, a library of the player's own that has to be loaded first (such as
/// one that lets a card generate more than one frame); optional.
pub const HELPER: &str = "helper/version.dll";
/// The other tool, the MFG Unlocker, and Intel's two files it makes frames with.
pub const UNLOCKER: &str = "mfg/MFGUnlocker.dll";
const UNLOCKER_XESS: [&str; 2] = ["mfg/RTXMFG-XeSS/libxess_fg.dll", "mfg/RTXMFG-XeSS/libxell.dll"];
/// Its folder and settings file, from the program's folder, and the switch in
/// it that has it make Intel's frames without another tool.
const UNLOCKER_SETTINGS: [&str; 2] = ["MFG-Unlocker", "RTXMFG-Universal.json"];
const UNLOCKER_SWITCH: &str = "\"xemfgStandalone\":1";
/// It follows the count the program asks Streamline for.
const UNLOCKER_FOLLOWS: &str = r#"{"followGame":true,"mode":"follow","multiplier":2,"dlssgDefaults":1,"version":13,"xemfgFrames":3,"xemfgStandalone":1}"#;

/// The tool that makes the generated frames; one a run, they crash together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Sm86,
    XeMfg,
}
const INTERPOSER: &str = "sl.interposer.dll";
const PROJECT_ID: &CStr = c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10";
const ENGINE_VERSION: &CStr = c"3.1";

/// The menu's reasons, on rows that are then closed.
pub const NOT_ASKED: &str = "Switched off in the settings file (streamline = off)";
pub const OTHER_CARD: &str = "Only with an NVIDIA graphics card";
pub const NO_FILES: &str = "NVIDIA's files are not in the folder streamline";
pub const NOT_HERE: &str = "Not available on this card, driver or Windows (see the log)";

/// The library's exports.
struct Sl {
    init: abi::SlInit,
    is_feature_supported: abi::SlIsFeatureSupported,
    set_tag_for_frame: abi::SlSetTagForFrame,
    get_feature_requirements: abi::SlGetFeatureRequirements,
    get_feature_version: abi::SlGetFeatureVersion,
    upgrade_interface: abi::SlUpgradeInterface,
    set_constants: abi::SlSetConstants,
    get_native_interface: abi::SlGetNativeInterface,
    get_feature_function: abi::SlGetFeatureFunction,
    get_new_frame_token: abi::SlGetNewFrameToken,
    set_d3d_device: abi::SlSetD3DDevice,
    evaluate_feature: abi::SlEvaluateFeature,
    free_resources: abi::SlFreeResources,
}

struct Reflex {
    set_options: abi::SlReflexSetOptions,
    sleep: abi::SlReflexSleep,
    marker: abi::SlPclSetMarker,
}

struct Dlss {
    set_options: abi::SlDlssSetOptions,
    optimal: abi::SlDlssGetOptimalSettings,
}

struct Generation {
    set_options: abi::SlDlssgSetOptions,
    state: abi::SlDlssgGetState,
}

/// Streamline's proxies, kept for the run: the device the direct queue was
/// made with, and that queue, which the swap chain is made on.
struct Proxies {
    _device: ID3D12Device,
    queue: ID3D12CommandQueue,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Proxies {}
// SAFETY: as above.
unsafe impl Sync for Proxies {}

static SL: OnceLock<Sl> = OnceLock::new();
static REFLEX: OnceLock<Reflex> = OnceLock::new();
static DLSS: OnceLock<Dlss> = OnceLock::new();
static GENERATION: OnceLock<Generation> = OnceLock::new();
static PROXIES: OnceLock<Proxies> = OnceLock::new();
/// The native queue behind the proxy, until the device seam takes it.
static QUEUE: Mutex<Option<ID3D12CommandQueue>> = Mutex::new(None);
/// The game's swap chain is Streamline's proxy.
static CHAIN: AtomicBool = AtomicBool::new(false);

/// Why each is not there, for its menu row; set once.
static NO_REFLEX: OnceLock<&'static str> = OnceLock::new();
static NO_DLSS: OnceLock<&'static str> = OnceLock::new();
static NO_GENERATION: OnceLock<&'static str> = OnceLock::new();

/// Why DLSS cannot run; `None`: it can, or nothing was looked for yet.
pub fn no_dlss() -> Option<&'static str> {
    NO_DLSS.get().copied()
}

/// Why no frames can be generated ([`no_dlss`]).
pub fn no_generation() -> Option<&'static str> {
    NO_GENERATION.get().copied()
}

/// Why Reflex cannot run ([`no_dlss`]).
pub fn no_reflex() -> Option<&'static str> {
    NO_REFLEX.get().copied()
}

/// Whether any of it runs.
pub fn loaded() -> bool {
    reflex_ready() || dlss_ready()
}

/// Whether DLSS can answer an upscale request.
pub fn dlss_ready() -> bool {
    DLSS.get().is_some()
}

/// Whether Reflex takes the frames' sleep and markers.
pub(crate) fn reflex_ready() -> bool {
    REFLEX.get().is_some()
}

/// Whether the present lane's chain is Streamline's: frames can be generated.
pub fn chain_ready() -> bool {
    CHAIN.load(Acquire) && GENERATION.get().is_some()
}

fn none(why: &'static str) {
    let _ = NO_REFLEX.set(why);
    let _ = NO_DLSS.set(why);
    let _ = NO_GENERATION.set(why);
}

/// Where the user's choice is read, one relaxed load each.
#[derive(Clone, Copy)]
pub struct Choice {
    /// Frames to generate to each of the title's (0: none, 1: 2x, ...).
    pub generated: fn() -> u32,
    /// Reflex: 0 off, 1 on, 2 on with boost.
    pub reflex: fn() -> u32,
    /// Ray Reconstruction: none, or its model's number (0: by the size).
    pub rays: fn() -> Option<u32>,
}

static CHOICE: OnceLock<Choice> = OnceLock::new();

/// Says where the choice comes from, once, at boot.
pub fn set_choice(choice: Choice) {
    let _ = CHOICE.set(choice);
}

/// Frames wanted to each of the title's; 0 where none can be made.
pub(crate) fn wanted() -> u32 {
    if !chain_ready() {
        return 0;
    }
    CHOICE.get().map_or(0, |choice| (choice.generated)().min(5))
}

/// Ray Reconstruction's model, if it is wanted.
fn rays_choice() -> Option<u32> {
    CHOICE.get().and_then(|choice| (choice.rays)())
}

/// Reflex's mode now. While frames are generated it is never off: NVIDIA's
/// frame generation does not run without it.
pub(crate) fn reflex_mode() -> u32 {
    mode_with(CHOICE.get().map_or(0, |choice| (choice.reflex)()), wanted())
}

fn mode_with(chosen: u32, generated: u32) -> u32 {
    chosen.min(2).max(u32::from(generated > 0))
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// `<the program's folder>/streamline`.
fn folder() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(FOLDER))
}

/// Loads Streamline, before the title's device is made; `asked`: the settings
/// file does not switch it off. What is not there is logged and left out.
pub fn start(asked: bool, maker: Maker) {
    if !crate::gpu_build::NVIDIA {
        return none(OTHER_CARD);
    }
    if !asked {
        return none(NOT_ASKED);
    }
    let Some(dir) = folder().filter(|dir| dir.join(INTERPOSER).is_file()) else {
        tracing::info!("streamline: no {INTERPOSER} in the folder {FOLDER} beside the program: no DLSS, no frame generation, no Reflex");
        return none(NO_FILES);
    };
    helper(&dir, tool(&dir, maker));
    if let Err(why) = load_and_init(&dir) {
        tracing::warn!("streamline: {why}: no DLSS, no frame generation, no Reflex");
        none(NOT_HERE);
    }
}

/// The library of the tool that makes the frames: the chosen one, and the other
/// when only that one is there.
fn tool(dir: &Path, maker: Maker) -> &'static str {
    match maker {
        Maker::XeMfg => unlocker(dir).unwrap_or_else(|why| {
            tracing::warn!("streamline: XeMFG is chosen, but {why}: {HELPER} makes the frames, if it is there");
            HELPER
        }),
        Maker::Sm86 if dir.join(HELPER).is_file() => HELPER,
        Maker::Sm86 => unlocker(dir).unwrap_or(HELPER),
    }
}

/// Whether `text`, its settings file, has the Unlocker make Intel's frames.
fn makes_xess(text: &str) -> bool {
    text.split_whitespace().collect::<String>().contains(UNLOCKER_SWITCH)
}

/// Readies the MFG Unlocker in `dir`: its files are there and its settings say
/// what it is for. Answers its library.
fn unlocker(dir: &Path) -> Result<&'static str, String> {
    if let Some(missing) = UNLOCKER_XESS.iter().chain([&UNLOCKER]).find(|file| !dir.join(file).is_file()) {
        return Err(format!("{missing} is not in the folder {FOLDER}"));
    }
    let [folder, file] = UNLOCKER_SETTINGS;
    let folder = dir.parent().ok_or("the program's folder is unknown")?.join(folder);
    let file = folder.join(file);
    if !std::fs::read_to_string(&file).is_ok_and(|text| makes_xess(&text)) {
        std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, UNLOCKER_FOLLOWS)).map_err(|why| format!("its settings could not be written ({why})"))?;
    }
    Ok(UNLOCKER)
}

fn helper(dir: &Path, name: &str) {
    let path = dir.join(name);
    if !path.is_file() {
        return;
    }
    let file = wide(&path);
    // SAFETY: a terminated full path; the module stays for the run.
    match unsafe { LoadLibraryW(PCWSTR(file.as_ptr())) } {
        Ok(_) => tracing::info!("streamline: the helper {name} is loaded"),
        Err(why) => tracing::warn!(%why, "streamline: the helper {name} was not loaded"),
    }
}

fn load_and_init(dir: &Path) -> Result<(), String> {
    let path = std::path::absolute(dir.join(INTERPOSER)).map_err(|e| e.to_string())?;
    signature::verify(&path)?;
    let loaded = load(&path)?;
    let sl = SL.get_or_init(|| loaded);
    let dir = wide(dir);
    let paths = [dir.as_ptr()];
    let features = [abi::FEATURE_DLSS, abi::FEATURE_DLSS_G, abi::FEATURE_REFLEX, abi::FEATURE_PCL];
    let preferences = abi::Preferences {
        base: abi::BaseStructure::new(abi::PREFERENCES, 1),
        show_console: false,
        log_level: abi::LOG_DEFAULT,
        paths_to_plugins: paths.as_ptr(),
        num_paths_to_plugins: paths.len() as u32,
        path_to_logs_and_data: std::ptr::null(),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(log_message),
        // No downloads: only what is in the folder runs.
        flags: abi::DISABLE_CL_STATE_TRACKING
            | abi::DISABLE_DEBUG_TEXT
            | abi::USE_MANUAL_HOOKING
            | abi::USE_DXGI_FACTORY_PROXY
            | abi::USE_FRAME_BASED_RESOURCE_TAGGING,
        features_to_load: features.as_ptr(),
        num_features_to_load: features.len() as u32,
        application_id: 0,
        engine: abi::ENGINE_CUSTOM,
        engine_version: ENGINE_VERSION.as_ptr(),
        project_id: PROJECT_ID.as_ptr(),
        render_api: abi::RENDER_API_D3D12,
    };
    // SAFETY: a filled structure; the library copies what it keeps.
    said("slInit", unsafe { (sl.init)(&preferences, abi::SDK_VERSION) })?;
    tracing::info!(sdk = "2.14.16", "streamline: loaded (manual hooking, no downloads)");
    Ok(())
}

/// `Err` with the call and Streamline's word for any answer but OK.
fn said(call: &str, code: i32) -> Result<(), String> {
    if code == abi::RESULT_OK { Ok(()) } else { Err(format!("{call}: {} ({code})", abi::result_name(code))) }
}

fn load(path: &Path) -> Result<Sl, String> {
    let file = wide(path);
    // Its own folder and System32 only, never the current folder.
    // SAFETY: a terminated full path; the module stays for the run.
    let module = unsafe { LoadLibraryExW(PCWSTR(file.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|why| format!("{INTERPOSER} did not load ({why})"))?;
    let find = |name: &CStr| {
        // SAFETY: a loaded module and a terminated name.
        unsafe { GetProcAddress(module, PCSTR(name.as_ptr().cast())) }
            .map(|f| f as *const c_void)
            .ok_or_else(|| format!("{INTERPOSER} has no {}", name.to_string_lossy()))
    };
    macro_rules! get {
        ($name:literal, $t:ty) => {{
            let f = find($name)?;
            // SAFETY: the export of that name has the header's signature.
            unsafe { std::mem::transmute::<*const c_void, $t>(f) }
        }};
    }
    Ok(Sl {
        init: get!(c"slInit", abi::SlInit),
        is_feature_supported: get!(c"slIsFeatureSupported", abi::SlIsFeatureSupported),
        set_tag_for_frame: get!(c"slSetTagForFrame", abi::SlSetTagForFrame),
        get_feature_requirements: get!(c"slGetFeatureRequirements", abi::SlGetFeatureRequirements),
        get_feature_version: get!(c"slGetFeatureVersion", abi::SlGetFeatureVersion),
        upgrade_interface: get!(c"slUpgradeInterface", abi::SlUpgradeInterface),
        set_constants: get!(c"slSetConstants", abi::SlSetConstants),
        get_native_interface: get!(c"slGetNativeInterface", abi::SlGetNativeInterface),
        get_feature_function: get!(c"slGetFeatureFunction", abi::SlGetFeatureFunction),
        get_new_frame_token: get!(c"slGetNewFrameToken", abi::SlGetNewFrameToken),
        set_d3d_device: get!(c"slSetD3DDevice", abi::SlSetD3DDevice),
        evaluate_feature: get!(c"slEvaluateFeature", abi::SlEvaluateFeature),
        free_resources: get!(c"slFreeResources", abi::SlFreeResources),
    })
}

/// Streamline's own lines: errors and warnings in the log, each the first time
/// and then every thousandth, the rest at debug.
unsafe extern "C" fn log_message(kind: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: a terminated message for the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = text.trim_end();
    if !matches!(kind, abi::LOG_ERROR | abi::LOG_WARN) {
        tracing::debug!("streamline says: {text}");
        return;
    }
    if text.contains("was not requested by the host") {
        return;
    }
    static SEEN: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
    // Without its leading `[time][thread]` marks, which change.
    let key = text.rsplit(']').next().unwrap_or(text).trim();
    let times = {
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        match seen.iter_mut().find(|(known, _)| known == key) {
            Some((_, times)) => {
                *times += 1;
                *times
            }
            None => {
                if seen.len() < 256 {
                    seen.push((key.to_owned(), 1));
                }
                1
            }
        }
    };
    if times == 1 || times.is_multiple_of(1000) {
        if kind == abi::LOG_ERROR {
            tracing::error!(times, "streamline says: {text}");
        } else {
            tracing::warn!(times, "streamline says: {text}");
        }
    }
}

/// Asks that the driver make no pipelines anew while the title runs. Behind
/// every start NVIDIA's does that for four to five minutes, on up to ten threads
/// ("D3D Background Thread"), four to five processors' worth, and frames come
/// late as long. Windows forbids it only where the PC is set up for developers;
/// elsewhere all goes on as before. From Tequila (`render/driver.rs`), there
/// after larp-more-better v0.6.3 (GPL-3.0-or-later).
fn leaves_programs(device: &ID3D12Device) {
    let mode = D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK;
    // SAFETY: a plain call on a live device; there is nothing to signal.
    let done = device.cast::<ID3D12Device6>().and_then(|d| unsafe { d.SetBackgroundProcessingMode(mode, D3D12_MEASUREMENTS_ACTION_KEEP_ALL, None, None) });
    match done {
        Ok(()) => tracing::info!("driver: makes no pipelines anew beside the game"),
        Err(why) => tracing::info!("driver: may make pipelines anew beside the game, Windows forbids it only in developer mode ({why})"),
    }
}

/// Gives Streamline the device the boot opened, asks what the card can do and
/// fetches the features' functions. After [`start`], before the title's own
/// device create.
pub fn attach(device: &ID3D12Device) {
    leaves_programs(device);
    let Some(sl) = SL.get() else { return };
    if NO_REFLEX.get().is_some() {
        return;
    }
    // SAFETY: a live device.
    let luid = unsafe { device.GetAdapterLuid() };
    let supported = |feature: u32, name: &str| {
        let info = abi::AdapterInfo {
            base: abi::BaseStructure::new(abi::ADAPTER_INFO, 1),
            device_luid: std::ptr::from_ref(&luid).cast(),
            device_luid_size: size_of_val(&luid) as u32,
            vk_physical_device: std::ptr::null_mut(),
        };
        // SAFETY: a description that lives through the call.
        let code = unsafe { (sl.is_feature_supported)(feature, &info) };
        if code == abi::RESULT_OK {
            return true;
        }
        let hint = match code {
            abi::RESULT_OS_DISABLED_HWS => " (turn on Hardware-accelerated GPU scheduling in Windows' graphics settings)",
            abi::RESULT_DRIVER_OUT_OF_DATE => " (update the NVIDIA driver)",
            _ => "",
        };
        tracing::warn!(requirements = requirements(sl, feature), "streamline: {name} is not supported here: {} ({code}){hint}", abi::result_name(code));
        false
    };
    let [dlss, generation, reflex] = [
        supported(abi::FEATURE_DLSS, "DLSS"),
        supported(abi::FEATURE_DLSS_G, "DLSS frame generation"),
        supported(abi::FEATURE_REFLEX, "Reflex"),
    ];
    // SAFETY: the native device.
    if let Err(why) = said("slSetD3DDevice", unsafe { (sl.set_d3d_device)(device.as_raw()) }) {
        tracing::warn!("streamline: {why}: off for this run");
        return none(NOT_HERE);
    }
    // Also where no frames can be generated: Streamline tidies up in the
    // presents it sees.
    if let Err(why) = proxies(sl, device) {
        tracing::warn!("streamline: {why}");
    }
    fetch(&NO_REFLEX, reflex, "Reflex", || {
        let made = Reflex {
            // SAFETY: the function of that name has the header's signature.
            set_options: unsafe { std::mem::transmute::<*mut c_void, abi::SlReflexSetOptions>(function(sl, abi::FEATURE_REFLEX, c"slReflexSetOptions")?) },
            // SAFETY: as above.
            sleep: unsafe { std::mem::transmute::<*mut c_void, abi::SlReflexSleep>(function(sl, abi::FEATURE_REFLEX, c"slReflexSleep")?) },
            // SAFETY: as above.
            marker: unsafe { std::mem::transmute::<*mut c_void, abi::SlPclSetMarker>(function(sl, abi::FEATURE_PCL, c"slPCLSetMarker")?) },
        };
        let _ = REFLEX.set(made);
        Ok(())
    });
    fetch(&NO_DLSS, dlss, "DLSS", || {
        let made = Dlss {
            // SAFETY: as above.
            set_options: unsafe { std::mem::transmute::<*mut c_void, abi::SlDlssSetOptions>(function(sl, abi::FEATURE_DLSS, c"slDLSSSetOptions")?) },
            // SAFETY: as above.
            optimal: unsafe { std::mem::transmute::<*mut c_void, abi::SlDlssGetOptimalSettings>(function(sl, abi::FEATURE_DLSS, c"slDLSSGetOptimalSettings")?) },
        };
        let _ = DLSS.set(made);
        Ok(())
    });
    // Behind Streamline's own start of NGX, with the same folder.
    if dlss_ready() {
        rays::attach(device, folder().as_deref());
    }
    // Frames are generated only with Reflex.
    fetch(&NO_GENERATION, generation && REFLEX.get().is_some(), "DLSS frame generation", || {
        let made = Generation {
            // SAFETY: as above.
            set_options: unsafe { std::mem::transmute::<*mut c_void, abi::SlDlssgSetOptions>(function(sl, abi::FEATURE_DLSS_G, c"slDLSSGSetOptions")?) },
            // SAFETY: as above.
            state: unsafe { std::mem::transmute::<*mut c_void, abi::SlDlssgGetState>(function(sl, abi::FEATURE_DLSS_G, c"slDLSSGGetState")?) },
        };
        if PROXIES.get().is_none() {
            return Err("the queue is not made through the proxy".into());
        }
        let _ = GENERATION.set(made);
        Ok(())
    });
    for (feature, name, there) in [
        (abi::FEATURE_DLSS, "DLSS", dlss_ready()),
        (abi::FEATURE_DLSS_G, "DLSS frame generation", GENERATION.get().is_some()),
        (abi::FEATURE_REFLEX, "Reflex", reflex_ready()),
    ] {
        if there {
            let mut version = abi::FeatureVersion {
                base: abi::BaseStructure::new(abi::FEATURE_VERSION, 1),
                version_sl: abi::Version::default(),
                version_ngx: abi::Version::default(),
            };
            // SAFETY: a structure to fill.
            unsafe { (sl.get_feature_version)(feature, &mut version) };
            tracing::info!(streamline = %version.version_sl, ngx = %version.version_ngx, "streamline: {name} is ready");
        }
    }
}

/// Makes one feature ready with `make`, or notes why it is not there.
fn fetch(missing: &OnceLock<&'static str>, supported: bool, name: &str, make: impl FnOnce() -> Result<(), String>) {
    if !supported {
        let _ = missing.set(NOT_HERE);
    } else if let Err(why) = make() {
        tracing::warn!("streamline: {name} is left out: {why}");
        let _ = missing.set(NOT_HERE);
    }
}

fn function(sl: &Sl, feature: u32, name: &CStr) -> Result<*mut c_void, String> {
    let mut f = std::ptr::null_mut();
    // SAFETY: a terminated name and an out pointer.
    said(&name.to_string_lossy(), unsafe { (sl.get_feature_function)(feature, name.as_ptr(), &mut f) })?;
    if f.is_null() { Err(format!("no {}", name.to_string_lossy())) } else { Ok(f) }
}

fn requirements(sl: &Sl, feature: u32) -> String {
    // SAFETY: plain data; pointers null, counts zero.
    let mut r: abi::FeatureRequirements = unsafe { std::mem::zeroed() };
    r.base = abi::BaseStructure::new(abi::FEATURE_REQUIREMENTS, 2);
    // SAFETY: a structure to fill.
    if unsafe { (sl.get_feature_requirements)(feature, &mut r) } != abi::RESULT_OK {
        return "not known".into();
    }
    format!(
        "Windows {} (needs {}), driver {} (needs {}){}",
        r.os_version_detected,
        r.os_version_required,
        r.driver_version_detected,
        r.driver_version_required,
        if r.flags & abi::REQUIRES_HARDWARE_SCHEDULING != 0 { ", hardware GPU scheduling" } else { "" },
    )
}

/// The proxy of `device`, the direct queue made through it, and the native
/// queue behind that.
fn proxies(sl: &Sl, device: &ID3D12Device) -> Result<(), String> {
    let mut raw = device.as_raw();
    // SAFETY: a live device; on success `raw` is a new proxy with a reference
    // of its own.
    said("slUpgradeInterface (device)", unsafe { (sl.upgrade_interface)(&mut raw) })?;
    if raw.is_null() || raw == device.as_raw() {
        return Err("the device was not upgraded".into());
    }
    // SAFETY: the proxy's one reference, now ours.
    let proxy_device = unsafe { ID3D12Device::from_raw(raw) };
    // As `Queue::create` makes the title's.
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
    // SAFETY: a plain creation through the proxy.
    let queue: ID3D12CommandQueue = unsafe { proxy_device.CreateCommandQueue(&desc) }.map_err(|why| format!("no queue from the device's proxy ({why})"))?;
    let mut native = std::ptr::null_mut();
    // SAFETY: a proxy; the native object comes back with a reference.
    said("slGetNativeInterface", unsafe { (sl.get_native_interface)(queue.as_raw(), &mut native) })?;
    if native.is_null() {
        return Err("no native queue behind the proxy".into());
    }
    // SAFETY: the reference the call added.
    let native = unsafe { ID3D12CommandQueue::from_raw(native) };
    *QUEUE.lock().unwrap_or_else(PoisonError::into_inner) = Some(native);
    let _ = PROXIES.set(Proxies { _device: proxy_device, queue });
    Ok(())
}

/// The direct queue Streamline made, for the title's device; `None`: the
/// device makes its own as ever.
pub fn take_queue() -> Option<ID3D12CommandQueue> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Streamline's proxy of `factory` and the queue to make the game's swap chain
/// on; `None`: the chain is made as ever.
pub(crate) fn chain_maker(factory: &IDXGIFactory6, native: &ID3D12CommandQueue) -> Option<(IDXGIFactory2, ID3D12CommandQueue)> {
    let (sl, proxies) = (SL.get()?, PROXIES.get()?);
    let mut behind = std::ptr::null_mut();
    // SAFETY: as in `proxies`; the reference is released at once.
    let known = unsafe { (sl.get_native_interface)(proxies.queue.as_raw(), &mut behind) } == abi::RESULT_OK && !behind.is_null() && {
        // SAFETY: the reference the call added.
        let behind = unsafe { ID3D12CommandQueue::from_raw(behind) };
        behind == *native
    };
    // Only for the queue that is Streamline's own (never a test's).
    if !known {
        return None;
    }
    let mut raw = factory.as_raw();
    // SAFETY: as for the device.
    let answer = said("slUpgradeInterface (factory)", unsafe { (sl.upgrade_interface)(&mut raw) });
    if answer.is_err() || raw.is_null() || raw == factory.as_raw() {
        chain_made(Err(answer.err().unwrap_or_else(|| "the DXGI factory was not upgraded".into())));
        return None;
    }
    // SAFETY: the proxy's reference, now ours; a factory proxy has the table
    // of the interface it was made of.
    Some((unsafe { IDXGIFactory2::from_raw(raw) }, proxies.queue.clone()))
}

/// The game's swap chain was made through the proxy, or could not be.
pub(crate) fn chain_made(made: Result<(), String>) {
    match made {
        Ok(()) => {
            CHAIN.store(true, Release);
            tracing::info!(frames_can_be_generated = GENERATION.get().is_some(), "streamline: the swap chain is Streamline's");
        }
        Err(why) => {
            tracing::warn!("streamline: {why}: the swap chain is made as ever, no frame generation");
            let _ = NO_GENERATION.set(NOT_HERE);
        }
    }
}

/// The token of the frame `number`.
fn token(number: u64) -> Option<*mut abi::FrameToken> {
    let sl = SL.get()?;
    let index = (number as u32).max(1);
    let mut token = std::ptr::null_mut();
    // SAFETY: an out pointer and an index.
    let code = unsafe { (sl.get_new_frame_token)(&mut token, &index) };
    (code == abi::RESULT_OK && !token.is_null()).then_some(token)
}

/// The driver's low latency mode; heard once per change.
fn tell_reflex() {
    static TOLD: AtomicU32 = AtomicU32::new(u32::MAX);
    let mode = reflex_mode();
    let Some(reflex) = REFLEX.get().filter(|_| TOLD.load(Relaxed) != mode) else { return };
    let options = abi::ReflexOptions {
        base: abi::BaseStructure::new(abi::REFLEX_OPTIONS, 1),
        mode,
        // The frame cap is held by the pacer, before the sleep: a limit given
        // here would count the generated frames too.
        frame_limit_us: 0,
        use_markers_to_optimize: false,
        virtual_key: 0,
        id_thread: 0,
    };
    // SAFETY: filled options.
    let code = unsafe { (reflex.set_options)(&options) };
    TOLD.store(mode, Relaxed);
    tracing::info!(answer = abi::result_name(code), "reflex: {}", ["off", "on", "on with boost"][mode as usize]);
}

/// Who signed the library: a file that is not validly signed is not loaded.
mod signature {
    use super::*;

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    #[repr(C)]
    struct FileInfo {
        size: u32,
        path: *const u16,
        file: *mut c_void,
        subject: *const Guid,
    }
    #[repr(C)]
    struct TrustData {
        size: u32,
        policy_callback_data: *mut c_void,
        sip_client_data: *mut c_void,
        ui_choice: u32,
        revocation_checks: u32,
        union_choice: u32,
        file: *mut FileInfo,
        state_action: u32,
        state_data: *mut c_void,
        url_reference: *const u16,
        provider_flags: u32,
        ui_context: u32,
        signature_settings: *mut c_void,
    }
    #[link(name = "wintrust")]
    unsafe extern "system" {
        fn WinVerifyTrust(window: *mut c_void, action: *const Guid, data: *mut TrustData) -> i32;
    }

    pub(super) fn verify(path: &Path) -> Result<(), String> {
        const GENERIC_VERIFY_V2: Guid = Guid(0x00aac56b, 0xcd44, 0x11d0, [0x8c, 0xc2, 0x00, 0xc0, 0x4f, 0xc2, 0x95, 0xee]);
        let name = wide(path);
        let mut file = FileInfo { size: size_of::<FileInfo>() as u32, path: name.as_ptr(), file: std::ptr::null_mut(), subject: std::ptr::null() };
        let mut data = TrustData {
            size: size_of::<TrustData>() as u32,
            policy_callback_data: std::ptr::null_mut(),
            sip_client_data: std::ptr::null_mut(),
            ui_choice: 2,         // WTD_UI_NONE
            revocation_checks: 0, // WTD_REVOKE_NONE
            union_choice: 1,      // WTD_CHOICE_FILE
            file: &mut file,
            state_action: 1, // WTD_STATEACTION_VERIFY
            state_data: std::ptr::null_mut(),
            url_reference: std::ptr::null(),
            provider_flags: 0x10, // WTD_REVOCATION_CHECK_NONE
            ui_context: 0,
            signature_settings: std::ptr::null_mut(),
        };
        // SAFETY: structures of the layouts `wintrust.h` gives, alive for the
        // calls; the state is closed again.
        let status = unsafe {
            let status = WinVerifyTrust(std::ptr::null_mut(), &GENERIC_VERIFY_V2, &mut data);
            data.state_action = 2; // WTD_STATEACTION_CLOSE
            WinVerifyTrust(std::ptr::null_mut(), &GENERIC_VERIFY_V2, &mut data);
            status
        };
        if status == 0 { Ok(()) } else { Err(format!("{INTERPOSER} is not validly signed ({:#010x})", status as u32)) }
    }
}

#[cfg(test)]
#[path = "streamline/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "streamline/card_tests.rs"]
mod card_tests;
