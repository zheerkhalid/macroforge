//! Everything that talks to Windows directly.

pub mod clip;
pub mod dialogs;
pub mod hook;
pub mod input;
pub mod real;
pub mod screen;
pub mod system;
pub mod windows;

use ::windows::core::{w, PCWSTR};
use ::windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND};
use ::windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use ::windows::Win32::System::Console::{AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE};
use ::windows::Win32::System::Threading::CreateMutexW;
use ::windows::Win32::UI::Shell::ShellExecuteW;
use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// NUL-terminated UTF-16 copy of a string.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The string in a NUL-terminated (or full) UTF-16 buffer.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn hwnd(v: isize) -> HWND {
    HWND(v as *mut core::ffi::c_void)
}

unsafe fn std_handle_usable(which: STD_HANDLE) -> bool {
    match GetStdHandle(which) {
        Ok(h) => !h.0.is_null() && !h.is_invalid(),
        Err(_) => false,
    }
}

/// The release build has no console. When it is started from a terminal for
/// a command (`--list`, `--selftest`), this connects its output to that terminal.
pub fn attach_parent_console() {
    // SAFETY: console API calls with constant arguments.
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return;
        }
        for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            if std_handle_usable(which) {
                continue;
            }
            if let Ok(console) = CreateFileW(
                w!("CONOUT$"),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                HANDLE::default(),
            ) {
                let _ = SetStdHandle(which, console);
            }
        }
    }
}

/// Opens a file, folder or address with whatever Windows associates with it.
pub fn shell_open(target: &str, args: &str, verb: Option<&str>) -> Result<(), String> {
    let t = wide(target);
    let a = wide(args);
    let v = verb.map(wide);
    // SAFETY: NUL-terminated strings that outlive the call.
    let r = unsafe {
        ShellExecuteW(
            HWND::default(),
            v.as_ref().map(|v| PCWSTR(v.as_ptr())).unwrap_or(w!("open")),
            PCWSTR(t.as_ptr()),
            if args.is_empty() { PCWSTR::null() } else { PCWSTR(a.as_ptr()) },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open \"{target}\" (error {}).", r.0 as isize))
    }
}

/// Holds the named mutex that marks the running MacroForge.
pub struct InstanceGuard(HANDLE);

// SAFETY: a mutex handle may be closed from any thread.
unsafe impl Send for InstanceGuard {}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // SAFETY: the handle was created by `single_instance` and is closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Whether another program has registered this shortcut as a hotkey. Tried
/// by registering it for a moment (and releasing it at once). Only shortcuts
/// with modifiers and a keyboard key can be checked this way.
pub fn registered_elsewhere(chord: &crate::keys::Chord) -> bool {
    use crate::keys::{Key, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
    let Key::Vk(vk) = chord.key else { return false };
    if chord.prefix.is_some() || chord.mods == 0 || crate::keys::modifier_of_vk(vk) != 0 {
        return false;
    }
    let mut mods = 0x4000u32; // MOD_NOREPEAT
    if chord.mods & MOD_ALT != 0 {
        mods |= 1;
    }
    if chord.mods & MOD_CTRL != 0 {
        mods |= 2;
    }
    if chord.mods & MOD_SHIFT != 0 {
        mods |= 4;
    }
    if chord.mods & MOD_WIN != 0 {
        mods |= 8;
    }
    const ID: i32 = 0xBF00;
    // SAFETY: a thread hotkey that is released straight away.
    unsafe {
        if RegisterHotKey(HWND::default(), ID, HOT_KEY_MODIFIERS(mods), vk as u32).is_ok() {
            let _ = UnregisterHotKey(HWND::default(), ID);
            false
        } else {
            // 1409: ERROR_HOTKEY_ALREADY_REGISTERED
            GetLastError().0 == 1409
        }
    }
}


/// Claims the single-instance mutex. `None`: another one is running.
pub fn single_instance(name: &str) -> Option<InstanceGuard> {
    let name = wide(name);
    // SAFETY: creating a named mutex; the name outlives the call.
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(InstanceGuard(handle))
    }
}

/// Waits up to `ms` for window messages of this thread and handles them.
pub fn pump_messages(ms: u32) {
    use ::windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, TranslateMessage, MSG, MWMO_INPUTAVAILABLE,
        PM_REMOVE, QS_ALLINPUT,
    };
    // SAFETY: handles only messages of the calling thread.
    unsafe {
        MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut msg = MSG::default();
        // A bound, so that a flood of messages cannot hold the caller here.
        for _ in 0..1000 {
            if !PeekMessageW(&mut msg, ::windows::Win32::Foundation::HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_and_instance() {
        assert_eq!(from_wide(&wide("سڵاو hello")), "سڵاو hello");
        let name = format!("MacroForge.Test.{}", std::process::id());
        let first = single_instance(&name);
        assert!(first.is_some());
        assert!(single_instance(&name).is_none());
        drop(first);
        assert!(single_instance(&name).is_some());
    }
}
