use super::*;
use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, ERROR_NOT_ENOUGH_MEMORY, GetLastError, SetLastError};
use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_CURRENT, GetFileInformationByHandle, SetFilePointerEx};
use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};

/// Takes the bytes of a read whose destination is on the graphics card: the
/// file's identity, the offset in it, the destination, the bytes.
#[derive(Clone, Copy)]
pub struct CardReads {
    pub on_the_card: fn(usize) -> bool,
    pub land: fn(u64, u64, usize, &[u8]),
}

static CARD_READS: std::sync::OnceLock<CardReads> = std::sync::OnceLock::new();

/// From now on a read into such a destination goes to `reads` (boot, once).
pub fn use_card_reads(reads: CardReads) {
    let _ = CARD_READS.set(reads);
}

/// Whether `buffer` is a destination of the [`use_card_reads`] kind. No
/// address a program can write to has bit 47 set, so nothing else is asked.
pub(super) fn wanted(buffer: *mut u8) -> Option<CardReads> {
    if buffer as usize >> 47 != 1 {
        return None;
    }
    CARD_READS.get().copied().filter(|reads| (reads.on_the_card)(buffer as usize))
}

/// Memory a file opened without buffering can be read into.
struct Pages(*mut u8, std::alloc::Layout);

impl Pages {
    fn new(len: usize) -> Option<Pages> {
        let layout = std::alloc::Layout::from_size_align(len.max(1), 0x1000).ok()?;
        // SAFETY: a size that is not zero.
        let at = unsafe { std::alloc::alloc(layout) };
        (!at.is_null()).then_some(Pages(at, layout))
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this layout.
        unsafe { std::alloc::dealloc(self.0, self.1) };
    }
}

/// Which file this is, whatever name it was opened by: another content is
/// another size or write time.
fn identity(file: Handle) -> u64 {
    // SAFETY: zeroed plain data the call fills.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the title's open file; a failed call leaves the zeros.
    unsafe { GetFileInformationByHandle(file, &mut info) };
    let words = [
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.nFileSizeHigh,
        info.nFileSizeLow,
        info.ftLastWriteTime.dwHighDateTime,
        info.ftLastWriteTime.dwLowDateTime,
    ];
    // FNV-1a over the words: a name within one run, never stored.
    words.iter().fold(0xCBF2_9CE4_8422_2325, |h, &w| (h ^ u64::from(w)).wrapping_mul(0x0100_0000_01B3))
}

/// `ReadFile` with a destination on the card: the answer is the one the system
/// gives for the same read into memory, and by then the bytes are on the card.
pub(super) fn read(reads: CardReads, file: Handle, buffer: *mut u8, len: u32, read: *mut u32, overlapped: *mut c_void) -> i32 {
    let Some(pages) = Pages::new(len as usize) else {
        // SAFETY: trivially.
        unsafe { SetLastError(ERROR_NOT_ENOUGH_MEMORY) };
        return 0;
    };
    let record = overlapped.cast::<OVERLAPPED>();
    let offset = if record.is_null() {
        let mut at = 0i64;
        // SAFETY: the title's open file, not moved.
        unsafe { SetFilePointerEx(file, 0, &mut at, FILE_CURRENT) };
        at as u64
    } else {
        // SAFETY: the title's record; the union's plain form.
        let at = unsafe { (*record).Anonymous.Anonymous };
        u64::from(at.Offset) | u64::from(at.OffsetHigh) << 32
    };
    let mut got = 0u32;
    let host = host!("kernel32.dll", "ReadFile": extern "system" fn(*mut c_void, *mut u8, u32, *mut u32, *mut c_void) -> i32);
    let mut done = host(file, pages.0, len, &mut got, overlapped);
    // SAFETY: the read just issued on this record; its buffer lives until it ended.
    if done == 0 && unsafe { GetLastError() } == ERROR_IO_PENDING {
        done = unsafe { GetOverlappedResult(file, record, &mut got, 1) };
    }
    // SAFETY: trivially.
    let error = unsafe { GetLastError() };
    if !read.is_null() {
        // SAFETY: the title's own out value.
        unsafe { read.write(got) };
    }
    if done != 0 {
        // SAFETY: the bytes the system just wrote.
        (reads.land)(identity(file), offset, buffer as usize, unsafe { std::slice::from_raw_parts(pages.0, got as usize) });
    }
    // SAFETY: the read's own answer.
    unsafe { SetLastError(error) };
    done
}
