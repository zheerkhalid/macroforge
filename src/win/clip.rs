//! Clipboard text.

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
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
                    let mut len = 0usize;
                    while *p.add(len) != 0 && len < 64 * 1024 * 1024 {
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

pub fn set_text(text: &str) -> Result<(), String> {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    open()?;
    // SAFETY: the clipboard is open; the memory is handed over to it on success.
    unsafe {
        let result = (|| {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let g = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).map_err(|e| e.to_string())?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                return Err("Out of memory for the clipboard.".to_string());
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(g.0)).map_err(|e| e.to_string())?;
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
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
