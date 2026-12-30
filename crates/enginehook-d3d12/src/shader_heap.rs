//! How large the NVIDIA driver makes its heap of compiled programs for this
//! executable: read from the driver's own profiles, and set there when the
//! player agrees ([`set`]; the driver lets only an administrator).
//!
//! The driver's default is 512 MiB. Darner and larp report that this title
//! fills it with the pipelines it binds right after the loading screen, and that
//! the device is then lost with `0x887A0005`; a profile setting makes it 1024
//! or 2048 MiB (`docs/building.md`). The setting's number, the interface ids,
//! the structure sizes and the way it is set are theirs (Darner's
//! `driver_profile.rs`, GPL-3.0-or-later); NVIDIA documents the calls (NVAPI,
//! driver settings).

use std::ffi::c_void;

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{s, w};

/// The heap's size in bytes.
const SETTING: u32 = 0x001A_BC0F;
/// The driver's own size.
const DEFAULT: u32 = 512 << 20;
/// With this much nothing is asked.
pub const ENOUGH: u32 = 1 << 30;
/// The profile made for a program that is in none.
const PROFILE_NAME: &str = "EngineHook (shader heap)";
/// A name in the driver's profiles, in UTF-16 units.
const NAME: usize = 2048;
/// `NVDRS_APPLICATION_V1`: version, flag, three names.
const APPLICATION: usize = 2 + 3 * NAME / 2;
/// `NVDRS_PROFILE_V1`: version, name, four words.
const PROFILE: usize = 1 + NAME / 2 + 4;
/// `NVDRS_SETTING_V1`: version, name, five words, the default and the present
/// value of 4,100 bytes each.
const SETTING_WORDS: usize = 1 + NAME / 2 + 5 + 2 * 1025;
/// The word with the setting's number, behind its name.
const NUMBER: usize = 1 + NAME / 2;
/// The word the present value starts at.
const PRESENT: usize = SETTING_WORDS - 1025;

const INITIALIZE: u32 = 0x0150_E828;
const CREATE_SESSION: u32 = 0x0694_D52E;
const DESTROY_SESSION: u32 = 0xDAD9_CFF8;
const LOAD_SETTINGS: u32 = 0x375D_BD6B;
const SAVE_SETTINGS: u32 = 0xFCBC_7E14;
const FIND_APPLICATION: u32 = 0xEEE5_66B2;
const FIND_PROFILE: u32 = 0x7E4A_9A0B;
const CREATE_PROFILE: u32 = 0xCC17_6068;
const DELETE_PROFILE: u32 = 0x1709_3206;
const CREATE_APPLICATION: u32 = 0x4347_A9DE;
const GET_SETTING: u32 = 0x73BF_8338;
const SET_SETTING: u32 = 0x577D_D202;

/// The driver's answers for "in no profile", "no such profile" and "not set there".
const NO_APPLICATION: i32 = -166;
const NO_PROFILE: i32 = -163;
const NO_SETTING: i32 = -160;

type Handle = *mut c_void;
type Name = [u16; NAME];
type Query = unsafe extern "C" fn(u32) -> *mut c_void;

/// A structure's first word: its size and version 1.
const fn stamped(words: usize) -> u32 {
    (words * 4) as u32 | 1 << 16
}

/// An empty structure of `words` words that says its size.
fn empty(words: usize) -> Vec<u32> {
    let mut new = vec![0; words];
    new[0] = stamped(words);
    new
}

/// `text` as the driver takes names; `None` for one that is too long.
fn name(text: &str) -> Option<Name> {
    let mut to = [0; NAME];
    for (n, unit) in text.encode_utf16().enumerate() {
        *to[..NAME - 1].get_mut(n)? = unit;
    }
    Some(to)
}

/// Puts a name into the words of a structure, from word `at`.
fn put(into: &mut [u32], at: usize, name: &Name) {
    for (to, two) in into[at..at + NAME / 2].iter_mut().zip(name.chunks_exact(2)) {
        *to = u32::from(two[0]) | u32::from(two[1]) << 16;
    }
}

/// What the driver answers for this executable, in the words of the log.
pub(crate) fn words() -> String {
    match read() {
        Ok(Some(bytes)) => format!("{} MiB", bytes >> 20),
        Ok(None) => "not set, the driver's own 512 MiB".to_owned(),
        Err(step) => format!("not known ({step})"),
    }
}

/// The set size in bytes; `None` where no profile sets one.
pub fn read() -> Result<Option<u32>, String> {
    in_session(|session| Ok(session.present()?.1))
}

/// Has the driver keep `mib` MiB for this executable, from the next process on.
/// Refused to all but an administrator.
pub fn set(mib: u32) -> Result<(), String> {
    in_session(|session| {
        let profile = match session.present()?.0 {
            Some(profile) => profile,
            None => session.join()?,
        };
        session.write(profile, mib << 20)?;
        session.save()
    })
}

/// Undoes [`set`]: the profile it made goes; in another's the driver's own size
/// is set again.
pub fn undo() -> Result<(), String> {
    in_session(|session| {
        let (of_the_program, there) = session.present()?;
        if let Some(ours) = session.ours()? {
            session.done(DELETE_PROFILE, ours, "delete profile")?;
            if of_the_program == Some(ours) {
                return session.save();
            }
        }
        if let (Some(profile), Some(_)) = (of_the_program, there) {
            session.write(profile, DEFAULT)?;
        }
        session.save()
    })
}

/// MiB for the largest NVIDIA card of this PC; `None` without one.
pub fn fitting() -> Option<u32> {
    // SAFETY: plain DXGI calls.
    let memory = unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..).map_while(|n| factory.EnumAdapters1(n).ok()).filter_map(|adapter| adapter.GetDesc1().ok()).filter(|card| card.VendorId == 0x10de).map(|card| card.DedicatedVideoMemory as u64).max()?
    };
    Some(mib_for(memory))
}

/// Less on a card with 8 GB, which has other use for it.
fn mib_for(memory: u64) -> u32 {
    if memory < 10 << 30 { 1024 } else { 2048 }
}

/// The driver's settings, loaded.
struct Session {
    query: Query,
    all: Handle,
    /// The executable's whole path, by which the driver finds its profile, and
    /// its file name, which a new profile gets.
    path: Name,
    file: Name,
}

fn done(status: i32, step: &str) -> Result<(), String> {
    if status == 0 { Ok(()) } else { Err(format!("{step} {status}")) }
}

fn in_session<R>(work: impl FnOnce(&Session) -> Result<R, String>) -> Result<R, String> {
    let exe = std::env::current_exe().map_err(|_| "executable")?;
    let path = exe.to_str().map(|path| path.strip_prefix(r"\\?\").unwrap_or(path)).and_then(name).ok_or("executable path")?;
    let file = exe.file_name().and_then(|file| file.to_str()).and_then(name).ok_or("executable name")?;
    // SAFETY: the driver's own library, from the system folder; it stays loaded.
    let query = unsafe {
        let library = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|_| "nvapi64")?;
        GetProcAddress(library, s!("nvapi_QueryInterface")).ok_or("nvapi_QueryInterface")?
    };
    // SAFETY: the export's documented signature.
    let query: Query = unsafe { std::mem::transmute(query) };
    let mut session = Session { query, all: std::ptr::null_mut(), path, file };
    // SAFETY: the documented signatures; the handle is a live local.
    unsafe {
        let initialize: unsafe extern "C" fn() -> i32 = session.call(INITIALIZE)?;
        let create: unsafe extern "C" fn(*mut Handle) -> i32 = session.call(CREATE_SESSION)?;
        let destroy: unsafe extern "C" fn(Handle) -> i32 = session.call(DESTROY_SESSION)?;
        let load: unsafe extern "C" fn(Handle) -> i32 = session.call(LOAD_SETTINGS)?;
        done(initialize(), "initialize")?;
        done(create(&mut session.all), "session")?;
        let answer = done(load(session.all), "load").and_then(|()| work(&session));
        destroy(session.all);
        answer
    }
}

impl Session {
    /// Function `id` of the driver.
    ///
    /// # Safety
    /// `F` is a pointer to a function of its documented signature.
    unsafe fn call<F: Copy>(&self, id: u32) -> Result<F, String> {
        const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
        // SAFETY: a plain value; null for an id the driver has not; the rest by contract.
        unsafe {
            let at = (self.query)(id);
            if at.is_null() { Err(format!("no {id:#x}")) } else { Ok(std::mem::transmute_copy(&at)) }
        }
    }

    /// The profile this executable is in, and the size set there.
    fn present(&self) -> Result<(Option<Handle>, Option<u32>), String> {
        let mut profile: Handle = std::ptr::null_mut();
        let mut application = empty(APPLICATION);
        let mut setting = empty(SETTING_WORDS);
        // SAFETY: documented signatures; every structure is as long as its first word says.
        unsafe {
            let find: unsafe extern "C" fn(Handle, *const u16, *mut Handle, *mut u32) -> i32 = self.call(FIND_APPLICATION)?;
            let get: unsafe extern "C" fn(Handle, Handle, u32, *mut u32) -> i32 = self.call(GET_SETTING)?;
            match find(self.all, self.path.as_ptr(), &mut profile, application.as_mut_ptr()) {
                NO_APPLICATION => return Ok((None, None)),
                status => done(status, "application")?,
            }
            match get(self.all, profile, SETTING, setting.as_mut_ptr()) {
                NO_SETTING => Ok((Some(profile), None)),
                status => done(status, "setting").map(|()| (Some(profile), Some(setting[PRESENT]))),
            }
        }
    }

    /// The profile of ours, if there is one.
    fn ours(&self) -> Result<Option<Handle>, String> {
        let mut profile: Handle = std::ptr::null_mut();
        let ours = name(PROFILE_NAME).ok_or("name")?;
        // SAFETY: as in `present`.
        unsafe {
            let find: unsafe extern "C" fn(Handle, *const u16, *mut Handle) -> i32 = self.call(FIND_PROFILE)?;
            match find(self.all, ours.as_ptr(), &mut profile) {
                NO_PROFILE => Ok(None),
                status => done(status, "find profile").map(|()| Some(profile)),
            }
        }
    }

    /// Puts this executable into the profile of ours, which is made if need be.
    fn join(&self) -> Result<Handle, String> {
        // SAFETY: as in `present`.
        unsafe {
            let profile = match self.ours()? {
                Some(profile) => profile,
                None => {
                    let create: unsafe extern "C" fn(Handle, *mut u32, *mut Handle) -> i32 = self.call(CREATE_PROFILE)?;
                    let mut made = empty(PROFILE);
                    put(&mut made, 1, &name(PROFILE_NAME).ok_or("name")?);
                    let mut profile: Handle = std::ptr::null_mut();
                    done(create(self.all, made.as_mut_ptr(), &mut profile), "create profile")?;
                    profile
                }
            };
            let add: unsafe extern "C" fn(Handle, Handle, *mut u32) -> i32 = self.call(CREATE_APPLICATION)?;
            let mut application = empty(APPLICATION);
            put(&mut application, 2, &self.file);
            done(add(self.all, profile, application.as_mut_ptr()), "add application")?;
            Ok(profile)
        }
    }

    fn write(&self, profile: Handle, bytes: u32) -> Result<(), String> {
        let mut setting = empty(SETTING_WORDS);
        (setting[NUMBER], setting[PRESENT]) = (SETTING, bytes);
        // SAFETY: as in `present`.
        unsafe {
            let set: unsafe extern "C" fn(Handle, Handle, *mut u32) -> i32 = self.call(SET_SETTING)?;
            done(set(self.all, profile, setting.as_mut_ptr()), "set")
        }
    }

    /// A call that takes a profile and nothing else.
    fn done(&self, id: u32, profile: Handle, step: &str) -> Result<(), String> {
        // SAFETY: as in `present`.
        unsafe {
            let call: unsafe extern "C" fn(Handle, Handle) -> i32 = self.call(id)?;
            done(call(self.all, profile), step)
        }
    }

    fn save(&self) -> Result<(), String> {
        // SAFETY: as in `present`.
        unsafe {
            let save: unsafe extern "C" fn(Handle) -> i32 = self.call(SAVE_SETTINGS)?;
            done(save(self.all), "save")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes the driver checks in the version word (`nvapi.h`).
    #[test]
    fn the_structures_have_the_drivers_sizes() {
        assert_eq!(stamped(APPLICATION), 12_296 | 1 << 16);
        assert_eq!(stamped(SETTING_WORDS), 12_320 | 1 << 16);
        assert_eq!(stamped(PROFILE), 4_116 | 1 << 16);
        assert_eq!(PRESENT * 4, 12_320 - 4_100);
        assert_eq!(NUMBER * 4, 4 + 4_096);
    }

    /// On a computer without the driver the line says so and nothing fails.
    #[test]
    fn a_computer_without_the_driver_is_not_known() {
        if read().is_err() {
            assert!(words().starts_with("not known ("), "{}", words());
        }
    }

    #[test]
    fn a_name_lies_in_a_structure_as_the_driver_reads_it() {
        let mut words = empty(PROFILE);
        put(&mut words, 1, &name("abc").unwrap());
        assert_eq!(words[..4], [stamped(PROFILE), 97 | 98 << 16, 99, 0]);
        assert!(name(&"x".repeat(NAME - 1)).is_some() && name(&"x".repeat(NAME)).is_none());
    }

    /// As Windows tells of an RTX 3060 Ti, an RTX 5070 and an RTX 5070 Ti.
    #[test]
    fn a_card_of_8_gb_gives_less() {
        assert_eq!([8018, 11_867, 15_907].map(|mib| mib_for(mib << 20)), [1024, 2048, 2048]);
    }
}
