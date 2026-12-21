//! System queries and actions: running programs, drives, the network, idle
//! time, administrator rights, the lock screen, sounds, lock and screens off.

use super::wide;
use crate::model::Sound;
use std::collections::BTreeSet;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, MB_ICONASTERISK, MB_ICONEXCLAMATION, MB_ICONHAND, MB_OK, SC_MONITORPOWER, WM_SYSCOMMAND,
};

/// Running program file names, lower case.
pub fn processes() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    // SAFETY: a snapshot handle that is closed before returning.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                out.insert(super::from_wide(&e.szExeFile).to_lowercase());
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Letters of removable and fixed drives (a USB disk shows up as either).
pub fn drives() -> BTreeSet<char> {
    let mut out = BTreeSet::new();
    // SAFETY: plain queries.
    unsafe {
        let mask = GetLogicalDrives();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let root = wide(&format!("{letter}:\\"));
            let t = GetDriveTypeW(PCWSTR(root.as_ptr()));
            // 2 = removable, 3 = fixed.
            if t == 2 || t == 3 {
                out.insert(letter);
            }
        }
    }
    out
}

/// Whether there is a route to the internet (no packets are sent).
pub fn network_up() -> bool {
    let mut index = 0u32;
    // 8.8.8.8 in network byte order, only used to look up a route.
    let dest = u32::from_ne_bytes([8, 8, 8, 8]);
    // SAFETY: writes into a local.
    unsafe { windows::Win32::NetworkManagement::IpHelper::GetBestInterface(dest, &mut index) == 0 }
}

/// Seconds since the last keyboard or mouse input.
pub fn idle_seconds() -> u64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: a query into a local.
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0;
        }
        (GetTickCount().wrapping_sub(info.dwTime) / 1000) as u64
    }
}

/// The local date and time, as Windows keeps it (its own time zone and
/// daylight saving rules).
pub fn local_now() -> jiff::civil::DateTime {
    // SAFETY: a plain query into a local.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    jiff::civil::DateTime::new(
        t.wYear as i16,
        t.wMonth as i8,
        t.wDay as i8,
        t.wHour as i8,
        t.wMinute as i8,
        t.wSecond as i8,
        t.wMilliseconds as i32 * 1_000_000,
    )
    .unwrap_or_default()
}

/// Whether MacroForge runs with administrator rights.
pub fn elevated() -> bool {
    // SAFETY: the token handle is closed before returning.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut TOKEN_ELEVATION as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

/// Whether the lock screen (or another secure desktop) is showing.
pub fn session_locked() -> bool {
    // SAFETY: the desktop handle is closed when it was opened.
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(0x0100)) {
            Ok(d) => {
                let _ = CloseDesktop(d);
                false
            }
            Err(_) => true,
        }
    }
}

pub fn play_sound(sound: &Sound) {
    // SAFETY: plain calls; the file name outlives the (asynchronous start of the) call.
    unsafe {
        match sound {
            Sound::Beep => {
                let _ = MessageBeep(MB_OK);
            }
            Sound::Info => {
                let _ = MessageBeep(MB_ICONASTERISK);
            }
            Sound::Warning => {
                let _ = MessageBeep(MB_ICONEXCLAMATION);
            }
            Sound::Error => {
                let _ = MessageBeep(MB_ICONHAND);
            }
            Sound::File(path) => {
                let p = wide(path);
                let _ = PlaySoundW(PCWSTR(p.as_ptr()), HMODULE::default(), SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
                // SND_ASYNC copies the name, but keep it alive a moment anyway.
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

pub fn lock_pc() -> Result<(), String> {
    // SAFETY: a plain call.
    unsafe { windows::Win32::System::Shutdown::LockWorkStation() }.map_err(|e| e.to_string())
}

pub fn display_off() -> Result<(), String> {
    // SAFETY: posting a broadcast system command (does not wait on any window).
    unsafe {
        PostMessageW(HWND(0xFFFF as *mut _), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_queries_work() {
        let p = processes();
        assert!(!p.is_empty());
        assert!(p.iter().all(|n| *n == n.to_lowercase()));
        assert!(!drives().is_empty());
        let _ = network_up();
        let _ = idle_seconds();
        let _ = elevated();
        let _ = session_locked();
    }
}
