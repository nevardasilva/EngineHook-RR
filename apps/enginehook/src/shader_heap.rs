//! More room for the game's compiled programs in NVIDIA's driver
//! (`enginehook_d3d12::shader_heap`), before the launcher starts the game.
//!
//! The driver reads the size as a process begins, so the launcher sees to it and
//! the game's own process has it. Only an administrator may set it: this program
//! is started once more for that alone (`shader-heap 2048`), and Windows asks
//! the player. Whatever comes of it, the game starts. After a no, the file
//! [`DECLINED`] in the data folder keeps later starts from asking.
//!
//! The way of asking is Darner's (`driver_room.rs`, GPL-3.0-or-later).

use std::path::Path;

use anyhow::{Result, anyhow, bail};
use enginehook_d3d12::shader_heap;

/// The command, not in the help: `shader-heap <MiB>` or `shader-heap remove`.
const COMMAND: &str = "shader-heap";
const DECLINED: &str = "shader-heap-declined.txt";

/// The command's outcome, if the program was started with it.
pub(crate) fn asked(mut args: impl Iterator<Item = String>) -> Option<Result<()>> {
    if args.next()? != COMMAND {
        return None;
    }
    let done = match (args.next().as_deref(), args.next()) {
        (Some("remove"), None) => shader_heap::undo(),
        (Some(size @ ("1024" | "2048")), None) => shader_heap::set(if size == "1024" { 1024 } else { 2048 }),
        _ => return Some(Err(anyhow!("{COMMAND} takes 1024, 2048 or remove"))),
    };
    Some(done.map_err(|why| anyhow!("the driver's settings: {why}")))
}

/// Asks for the room if the driver has too little for this program.
pub(crate) fn before_the_game(program: &Path, data: &Path) {
    if cfg!(test) {
        return;
    }
    // Without the driver's answer there is nothing to better.
    let Ok(there) = shader_heap::read() else { return };
    let Some(mib) = shader_heap::fitting() else { return };
    offer(there, data, || {
        as_administrator(program, mib)?;
        match shader_heap::read() {
            Ok(Some(now)) if now >= shader_heap::ENOUGH => Ok(()),
            now => bail!("the driver has {now:?} afterwards"),
        }
    });
}

fn offer(there: Option<u32>, data: &Path, ask: impl FnOnce() -> Result<()>) {
    let declined = data.join(DECLINED);
    if there.is_some_and(|bytes| bytes >= shader_heap::ENOUGH) || declined.exists() {
        return;
    }
    if let Err(why) = ask() {
        let text = format!("The driver's room for compiled shaders was not raised: {why:#}\r\nDelete this file, and the next start asks again.\r\n");
        // Without the file the next start asks again: no harm.
        let _ = std::fs::write(declined, text);
    }
}

/// This program as administrator with the one command, until it has ended. On a
/// thread of its own: Windows' question may handle messages, and the window's
/// thread is in the middle of a start.
fn as_administrator(program: &Path, mib: u32) -> Result<()> {
    std::thread::scope(|scope| scope.spawn(|| run_as(program, mib)).join()).map_err(|_| anyhow!("the thread that asks ended early"))?
}

fn run_as(program: &Path, mib: u32) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, arguments) = (wide("runas".as_ref()), wide(program.as_os_str()), wide(format!("{COMMAND} {mib}").as_ref()));
    // SAFETY: plain integers and pointers; all zeroes is a value of it.
    let mut start: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    start.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    start.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    (start.lpVerb, start.lpFile, start.lpParameters) = (verb.as_ptr(), file.as_ptr(), arguments.as_ptr());
    start.nShow = SW_HIDE;
    // SAFETY: terminated texts that outlive the call; the process it gives is ours to close.
    unsafe {
        if ShellExecuteExW(&mut start) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if start.hProcess.is_null() {
            bail!("Windows started no process");
        }
        let mut code = 1;
        WaitForSingleObject(start.hProcess, INFINITE);
        GetExitCodeProcess(start.hProcess, &mut code);
        CloseHandle(start.hProcess);
        if code == 0 { Ok(()) } else { bail!("the driver refused it (code {code})") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_command_is_taken() {
        let args = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>().into_iter();
        assert!(asked(args(&[])).is_none() && asked(args(&["play"])).is_none());
        for wrong in [&["shader-heap"][..], &["shader-heap", "9000"], &["shader-heap", "2048", "more"]] {
            assert!(asked(args(wrong)).unwrap().unwrap_err().to_string().contains("takes"), "{wrong:?}");
        }
    }

    #[test]
    fn it_asks_once_and_not_where_there_is_enough() {
        let data = tempfile::tempdir().unwrap();
        let declined = data.path().join(DECLINED);
        offer(Some(2 << 30), data.path(), || unreachable!("there is enough"));
        offer(None, data.path(), || Ok(()));
        assert!(!declined.exists());
        offer(Some(512 << 20), data.path(), || Err(anyhow!("no")));
        assert!(declined.exists());
        offer(None, data.path(), || unreachable!("asked again"));
    }
}
