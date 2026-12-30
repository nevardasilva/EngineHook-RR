//! Seam `run/vise`: the player's VISE folder beside the program, a mod loader
//! that runs scripts and plugins in the title and puts loose files in place of
//! the title's.
//!
//! VISE is a program of others (MIT) and no part of this one: it runs only when
//! the player put its folder there. It is handed the mapped title once, after
//! our seams are in and before the title's first instruction, through the call
//! it has for launchers of this kind. What it needs of us:
//!
//! - its loose models: `dstorage::piece_store::loose` takes the part of them
//!   that belongs on the card;
//! - its textures (`mods\textures\*.dgtex`): `dstorage::texture_store::mods`.
//!
//! Nothing here stops the title: a folder that cannot be used is named in the
//! log and the title runs as without it. `--no-mods` and `ENGINEHOOK_VISE=0`
//! leave it out.

use std::ffi::{CStr, c_void};
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use enginehook_adapter::dstorage::piece_store::loose;
use enginehook_adapter::dstorage::texture_store::mods;
use enginehook_hle::modules::files::{CardReads, use_card_reads};
use enginehook_d3d12::device::DeviceOpen;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

/// Its folder, from our program's.
const FOLDER: &str = "vise";
/// The library that takes the title over, and the names of its one call.
const LIBRARY: &str = "vise_kelvaroq_hook.dll";
const CALLS: [&CStr; 2] = [c"coroq_on_title_mapped", c"kelvaroq_on_title_mapped"];
/// Where its plugins look for the title's files.
const GAME_FOLDER: &str = "VISE_GAME_DIR";

/// What the call is told (version 1).
#[repr(C)]
struct TitleInfo {
    struct_size: u32,
    version: u32,
    image_base: *mut c_void,
    image_size: u64,
    exe_path: *const u16,
}

const _: () = assert!(size_of::<TitleInfo>() == 32);

type OnTitleMapped = unsafe extern "C" fn(*const TitleInfo) -> i32;

/// The folder this start uses, chosen in [`at_start`].
static USED: OnceLock<PathBuf> = OnceLock::new();

/// Whether the switch `value` (`ENGINEHOOK_VISE`) leaves VISE in.
fn left_in(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// The VISE folder in `program`, when its library is there.
fn folder_in(program: &Path) -> Option<PathBuf> {
    let folder = program.join(FOLDER);
    folder.join(LIBRARY).is_file().then_some(folder)
}

/// Chooses the folder of this start and says so.
pub(crate) fn at_start(no_mods: bool) {
    let Some(folder) = std::env::current_exe().ok().and_then(|exe| folder_in(exe.parent()?)) else { return };
    let switch = std::env::var("ENGINEHOOK_VISE").ok();
    if no_mods || !left_in(switch.as_deref()) {
        println!("vise           left out of this start");
        tracing::info!("vise: left out of this start");
        return;
    }
    let _ = USED.set(folder);
}

/// The player's textures, converted when they are not yet, before the title
/// starts. `open` is the title's
/// device.
pub(crate) fn textures(open: &DeviceOpen, cache: &Path, title_dir: &Path) {
    // VISE's folder for them, or the one in the plain mods folder.
    let of_vise = USED.get().map(|vise| vise.join("mods")).filter(|mods| mods.join("textures").is_dir());
    let Some(mods_folder) = of_vise.or_else(|| crate::vicehook::folder().map(Path::to_owned)) else { return };
    let folder = mods_folder.join("textures");
    if !folder.is_dir() {
        return;
    }
    let Some(program) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_owned)) else { return };
    let program = program.as_path();
    let begun = std::time::Instant::now();
    match mods::prepare(open.device(), cache, title_dir, program, &folder) {
        Ok(report) => {
            told!(
                "mod textures   {} in place of the game's, {} left out, {} pieces converted in {:.1} s",
                report.used,
                report.refused.len(),
                report.converted,
                begun.elapsed().as_secs_f64()
            );
            for (path, why) in &report.refused {
                let name = path.strip_prefix(&folder).unwrap_or(path);
                told!("mod textures   {} left out: {}", name.display(), why.name());
            }
        }
        Err(why) => told!("mod textures   none in use: {}", why.name()),
    }
}

/// Hands the mapped title to VISE. Every seam of ours is in and no instruction
/// of the title has run.
pub(crate) fn hand_over(base: usize, size: u32, exe: &Path, title_dir: &Path) {
    let Some(vise) = USED.get() else { return };
    use_card_reads(CardReads { on_the_card: loose::on_the_card, land: loose::land });
    if std::env::var_os(GAME_FOLDER).is_none() {
        // SAFETY: the title has not started; our own threads read no variable
        // of this name.
        unsafe { std::env::set_var(GAME_FOLDER, title_dir) };
    }
    match start(&vise.join(LIBRARY), base, size, exe) {
        Ok(()) => {
            enginehook_hle::modules::lifecycle::keys_to_mods();
            println!("vise           the title is handed over ({})", vise.display());
            tracing::info!("vise: the title is handed over; its own log is vise.log in its folder");
        }
        Err(why) => {
            println!("vise           not in use: {why}");
            tracing::warn!("vise: not in use: {why}");
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn start(library: &Path, base: usize, size: u32, exe: &Path) -> Result<(), String> {
    let name = wide(library);
    // SAFETY: a zero-terminated absolute path. Its own folder is searched for
    // what it needs, not ours. It stays for the life of the process.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        // SAFETY: trivially.
        let error = std::io::Error::from_raw_os_error(unsafe { GetLastError() }.cast_signed());
        return Err(format!("{LIBRARY} did not load: {error}"));
    }
    // SAFETY: a loaded library and zero-terminated names.
    let call = CALLS.iter().find_map(|name| unsafe { GetProcAddress(module, name.as_ptr().cast()) });
    let call = call.ok_or_else(|| format!("{LIBRARY} has no call for a mapped title"))?;
    // SAFETY: both names have this signature.
    let call = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, OnTitleMapped>(call) };
    // The library may keep the pointer: "valid for the whole game".
    let exe: &'static [u16] = Box::leak(wide(exe).into_boxed_slice());
    let info = TitleInfo { struct_size: size_of::<TitleInfo>() as u32, version: 1, image_base: base as *mut c_void, image_size: size.into(), exe_path: exe.as_ptr() };
    // SAFETY: the image is mapped for the life of the process; the record
    // outlives the call.
    match unsafe { call(&info) } {
        0 => Ok(()),
        status => Err(format!("{LIBRARY} refused the title ({status}); its own log says why")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_is_the_one_launchers_hand_over() {
        use std::mem::offset_of;
        assert_eq!(offset_of!(TitleInfo, version), 4);
        assert_eq!(offset_of!(TitleInfo, image_base), 8);
        assert_eq!(offset_of!(TitleInfo, image_size), 16);
        assert_eq!(offset_of!(TitleInfo, exe_path), 24);
    }

    #[test]
    fn only_a_folder_with_the_library_is_one() {
        let program = tempfile::tempdir().unwrap();
        assert_eq!(folder_in(program.path()), None);
        let folder = program.path().join(FOLDER);
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(folder_in(program.path()), None);
        std::fs::write(folder.join(LIBRARY), "").unwrap();
        assert_eq!(folder_in(program.path()), Some(folder));
    }

    #[test]
    fn the_switch_is_on_unless_it_says_off() {
        assert!(left_in(None) && left_in(Some("1")) && left_in(Some("")));
        assert!(!left_in(Some("0")) && !left_in(Some(" 0 ")));
    }

    #[test]
    fn a_library_that_is_none_is_no_stop() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(LIBRARY);
        std::fs::write(&path, "not a library").unwrap();
        assert!(start(&path, 0, 0, Path::new("game.exe")).unwrap_err().contains("did not load"));
    }
}
