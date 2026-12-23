//! The clipboard: text, and everything else long enough to put it back.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    CountClipboardFormats, EnumClipboardFormats, RegisterClipboardFormatW, SetClipboardData,
};
use crate::backend::ClipSave;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Opens the clipboard, retrying for a moment while another program has it.
fn open() -> Result<(), String> {
    for _ in 0..20 {
        // SAFETY: a plain call; closed by the caller.
        if unsafe { OpenClipboard(HWND::default()) }.is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    Err("The clipboard is in use by another program.".into())
}

pub fn seq() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetClipboardSequenceNumber() }
}

pub fn get_text() -> Option<String> {
    // SAFETY: a plain query.
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32) }.is_err() {
        return None;
    }
    open().ok()?;
    // SAFETY: the clipboard is open; the global memory is locked while read
    // and stays owned by the clipboard.
    let text = unsafe {
        let r = match GetClipboardData(CF_UNICODETEXT.0 as u32) {
            Ok(h) if !h.0.is_null() => {
                let g = HGLOBAL(h.0);
                let p = GlobalLock(g) as *const u16;
                if p.is_null() {
                    None
                } else {
                    // The text may lack its closing zero: never read past the memory.
                    let max = GlobalSize(g) / 2;
                    let mut len = 0usize;
                    while len < max && *p.add(len) != 0 {
                        len += 1;
                    }
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
                    let _ = GlobalUnlock(g);
                    Some(s)
                }
            }
            _ => None,
        };
        let _ = CloseClipboard();
        r
    };
    text
}

/// Puts bytes on the open and emptied clipboard.
///
/// # Safety
/// The clipboard must be open.
unsafe fn put(format: u32, data: &[u8]) -> Result<(), String> {
    let g = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)).map_err(|e| e.to_string())?;
    let p = GlobalLock(g) as *mut u8;
    if p.is_null() {
        let _ = GlobalFree(g);
        return Err("Out of memory for the clipboard.".to_string());
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
    let _ = GlobalUnlock(g);
    // On success the memory belongs to the clipboard.
    SetClipboardData(format, HANDLE(g.0)).map(|_| ()).map_err(|e| {
        let _ = GlobalFree(g);
        e.to_string()
    })
}

fn text_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16().chain(std::iter::once(0)).flat_map(|u| u.to_le_bytes()).collect()
}

/// The marks that keep something out of Win+V, cloud sync and clipboard managers.
unsafe fn put_passing_marks() {
    let mark = |name: PCWSTR| {
        let f = RegisterClipboardFormatW(name);
        if f != 0 {
            let _ = put(f, &0u32.to_le_bytes());
        }
    };
    mark(w!("ExcludeClipboardContentFromMonitorProcessing"));
    mark(w!("CanIncludeInClipboardHistory"));
    mark(w!("CanUploadToCloudClipboard"));
}

fn replace(data: &[(u32, Vec<u8>)], passing: bool) -> Result<(), String> {
    open()?;
    // SAFETY: the clipboard is open until the end of the block.
    unsafe {
        let result = EmptyClipboard().map_err(|e| e.to_string()).and_then(|_| {
            let mut result = Ok(());
            for (f, d) in data {
                let r = put(*f, d);
                result = result.and(r);
            }
            if passing && !data.is_empty() {
                put_passing_marks();
            }
            result
        });
        let _ = CloseClipboard();
        result
    }
}

pub fn set_text(text: &str) -> Result<(), String> {
    replace(&[(CF_UNICODETEXT.0 as u32, text_bytes(text))], false)
}

/// Text only to be pasted at once.
pub fn set_passing(text: &str) -> Result<(), String> {
    replace(&[(CF_UNICODETEXT.0 as u32, text_bytes(text))], true)
}

pub fn restore(saved: &ClipSave) -> Result<(), String> {
    replace(&saved.0, true)
}

/// Whether a format's data is plain memory that can be copied. Windows makes
/// the others (bitmap handles, ANSI text) from the ones that are.
fn is_copyable(format: u32) -> bool {
    !matches!(format, 0 | 1 | 2 | 3 | 7 | 9 | 14 | 0x80..=0x8E | 0x200..=0x3FF)
}

const SAVE_BYTES: usize = 64 * 1024 * 1024;
const SAVE_MS: u128 = 700;

/// Copies what is on the clipboard. Bounded in size and time: a program that
/// offers many formats may make each of them only when asked.
pub fn save() -> ClipSave {
    let mut out = Vec::new();
    if open().is_err() {
        return ClipSave(out);
    }
    // SAFETY: the clipboard is open; its memory is locked while it is copied
    // and stays owned by the clipboard.
    unsafe {
        let mut formats = Vec::new();
        let mut f = 0;
        for _ in 0..CountClipboardFormats().max(0) {
            f = EnumClipboardFormats(f);
            if f == 0 {
                break;
            }
            if is_copyable(f) {
                formats.push(f);
            }
        }
        let start = std::time::Instant::now();
        let mut total = 0;
        for f in formats {
            if start.elapsed().as_millis() > SAVE_MS {
                break;
            }
            let Ok(h) = GetClipboardData(f) else { continue };
            let g = HGLOBAL(h.0);
            let size = GlobalSize(g);
            if h.0.is_null() || size == 0 || total + size > SAVE_BYTES {
                continue;
            }
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                continue;
            }
            out.push((f, std::slice::from_raw_parts(p, size).to_vec()));
            let _ = GlobalUnlock(g);
            total += size;
        }
        let _ = CloseClipboard();
    }
    ClipSave(out)
}

pub fn clear() -> Result<(), String> {
    open()?;
    // SAFETY: the clipboard is open.
    unsafe {
        let r = EmptyClipboard().map_err(|e| e.to_string());
        let _ = CloseClipboard();
        r
    }
}
