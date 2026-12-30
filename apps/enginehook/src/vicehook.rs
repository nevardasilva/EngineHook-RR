//! The folder `mods` beside the program: what the player puts in it runs.
//!
//! ViceHook (0x000NULL, MIT) does the work. It is a program of others and no
//! part of this one; `ViceHook.dll` lies in that folder, and it loads what is
//! next to it: plugins (`.asi`, also those made for VISE and ScriptHook VI) and,
//! with its own plugins, the scripts in `scripts`. Its loaders for other
//! programs come in as a DLL of Windows' name beside the exe; here none is
//! needed: we load it ourselves, once the title is mapped and before its first
//! instruction. Where such a loader brought it in already, nothing is done.
//!
//! `mods\textures\*.dgtex` take the place of the title's textures, with or
//! without ViceHook ([`crate::vise::textures`]).
//!
//! Nothing here stops the title. `--no-mods` and `ENGINEHOOK_VICEHOOK=0` leave
//! the folder out.

use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

const FOLDER: &str = "mods";
const LIBRARY: &str = "ViceHook.dll";

/// The folder this start uses, chosen in [`at_start`].
static USED: OnceLock<PathBuf> = OnceLock::new();

/// The mods folder in `program`, if this start is to use it.
fn chosen(program: &Path, no_mods: bool, switch: Option<&str>) -> Option<PathBuf> {
    let folder = program.join(FOLDER);
    let left_out = no_mods || switch.is_some_and(|v| v.trim() == "0");
    (!left_out && folder.is_dir()).then_some(folder)
}

/// Chooses the folder of this start.
pub(crate) fn at_start(no_mods: bool) {
    let switch = std::env::var("ENGINEHOOK_VICEHOOK").ok();
    let program = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_owned));
    if let Some(folder) = program.and_then(|program| chosen(&program, no_mods, switch.as_deref())) {
        let _ = USED.set(folder);
    }
}

/// The folder this start uses.
pub(crate) fn folder() -> Option<&'static Path> {
    USED.get().map(PathBuf::as_path)
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// Loads ViceHook. The title is mapped, every seam of ours is in and no
/// instruction of it has run.
pub(crate) fn hand_over() {
    let Some(library) = folder().map(|folder| folder.join(LIBRARY)).filter(|library| library.is_file()) else { return };
    match load(&library) {
        Ok(true) => tracing::info!("vicehook: loaded from the folder mods; what it loads is in mods/ViceHook.log"),
        Ok(false) => tracing::info!("vicehook: here already, by a loader of its own"),
        Err(why) => tracing::warn!("vicehook: not in use: {why}"),
    }
}

/// `false`: a library of that name is in this process already.
fn load(library: &Path) -> Result<bool, std::io::Error> {
    let name = wide(library.file_name().unwrap_or_default());
    // SAFETY: a terminated name.
    if !unsafe { GetModuleHandleW(name.as_ptr()) }.is_null() {
        return Ok(false);
    }
    let path = wide(library.as_os_str());
    // SAFETY: a terminated absolute path; what it needs is looked for in its
    // own folder. It stays for the life of the process.
    let module = unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() { Err(std::io::Error::last_os_error()) } else { Ok(true) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_used_unless_the_start_is_without_mods() {
        let program = tempfile::tempdir().unwrap();
        assert_eq!(chosen(program.path(), false, None), None, "none there");
        let folder = program.path().join(FOLDER);
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(chosen(program.path(), false, None), Some(folder.clone()));
        assert_eq!(chosen(program.path(), false, Some("1")), Some(folder));
        assert_eq!(chosen(program.path(), true, None), None);
        assert_eq!(chosen(program.path(), false, Some(" 0 ")), None);
    }

    #[test]
    fn a_library_that_is_there_is_not_loaded_again_and_a_broken_one_is_an_error() {
        assert!(!load(Path::new(r"C:\nowhere\KERNEL32.dll")).unwrap());
        let folder = tempfile::tempdir().unwrap();
        let broken = folder.path().join("ViceHookTest.dll");
        std::fs::write(&broken, b"no library").unwrap();
        assert!(load(&broken).is_err());
    }
}
