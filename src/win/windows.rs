//! Top-level windows: listing, the one in front, and moving / snapping /
//! closing them. Titles are read with `InternalGetWindowText`, which never
//! waits on the other program, so a hung app cannot hang MacroForge.

use super::{from_wide, hwnd};
use crate::backend::{Rect, WinInfo};
use crate::model::{AppInfo, Toggle, WindowOp};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::*;

type ExeCache = HashMap<u32, (Instant, String)>;
static EXE_CACHE: Mutex<Option<ExeCache>> = Mutex::new(None);
/// Windows gives the number of an ended process to a new one, so what is
/// known about it is soon looked up again.
const EXE_CACHE_FOR: Duration = Duration::from_secs(5);

/// The program file name of a process ("notepad.exe"), remembered for a moment.
pub fn exe_of_pid(pid: u32) -> String {
    let Ok(mut c) = EXE_CACHE.lock() else {
        return query_exe(pid);
    };
    let cache = c.get_or_insert_with(HashMap::new);
    if let Some((at, e)) = cache.get(&pid) {
        if at.elapsed() < EXE_CACHE_FOR {
            return e.clone();
        }
    }
    let name = query_exe(pid);
    cache.retain(|_, (at, _)| at.elapsed() < EXE_CACHE_FOR);
    if !name.is_empty() {
        cache.insert(pid, (Instant::now(), name.clone()));
    }
    name
}

fn query_exe(pid: u32) -> String {
    // SAFETY: opening a process for a name query; the handle is closed here.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit(['\\', '/']).next().unwrap_or("").to_string()
    }
}

pub fn title_of(w: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: writes into a local buffer; never sends a message to the window.
    let n = unsafe { InternalGetWindowText(w, &mut buf) };
    from_wide(&buf[..n.max(0) as usize])
}

pub fn pid_of(w: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: writes into a local.
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    pid
}

fn rect_of(w: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: writes into a local.
    let _ = unsafe { GetWindowRect(w, &mut r) };
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn info_of(w: HWND) -> WinInfo {
    WinInfo {
        id: w.0 as isize,
        title: title_of(w),
        exe: exe_of_pid(pid_of(w)),
        rect: rect_of(w),
    }
}

/// The app in front.
pub fn foreground_app() -> (isize, AppInfo) {
    // SAFETY: a plain query.
    let w = unsafe { GetForegroundWindow() };
    if w.0.is_null() {
        return (0, AppInfo::default());
    }
    (
        w.0 as isize,
        AppInfo {
            exe: exe_of_pid(pid_of(w)),
            title: title_of(w),
        },
    )
}

pub fn active_window() -> Option<WinInfo> {
    // SAFETY: a plain query.
    let w = unsafe { GetForegroundWindow() };
    (!w.0.is_null()).then(|| info_of(w))
}

fn is_listed(w: HWND) -> bool {
    // SAFETY: plain queries on a window handle from EnumWindows.
    unsafe {
        if !IsWindowVisible(w).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        if GetWindow(w, GW_OWNER).map(|o| !o.0.is_null()).unwrap_or(false) {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4).is_ok() && cloaked != 0 {
            return false;
        }
        InternalGetWindowText(w, &mut [0u16; 2]) > 0
    }
}

unsafe extern "system" fn collect(w: HWND, l: LPARAM) -> BOOL {
    let list = &mut *(l.0 as *mut Vec<isize>);
    if is_listed(w) {
        list.push(w.0 as isize);
    }
    BOOL(1)
}

/// Visible top-level windows with a title, front to back.
pub fn windows() -> Vec<WinInfo> {
    let mut ids: Vec<isize> = Vec::new();
    // SAFETY: the callback only pushes into the vector, which outlives the call.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut ids as *mut Vec<isize> as isize));
    }
    ids.into_iter().map(|id| info_of(hwnd(id))).collect()
}

/// The work area (screen minus taskbar) of the monitor a window is on.
pub fn work_area(id: isize) -> Rect {
    // SAFETY: plain queries into locals.
    unsafe {
        let mon = MonitorFromWindow(hwnd(id), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            let r = info.rcWork;
            Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
        } else {
            Rect::new(0, 0, 1920, 1040)
        }
    }
}

/// Brings a window to the front, also when another program has the focus.
pub fn activate(w: HWND) -> Result<(), String> {
    // SAFETY: standard calls on a window handle; the input queues are
    // detached again before returning.
    unsafe {
        if IsIconic(w).as_bool() {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        if SetForegroundWindow(w).as_bool() {
            return Ok(());
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, true).as_bool();
        let _ = BringWindowToTop(w);
        let ok = SetForegroundWindow(w).as_bool();
        if attached {
            let _ = AttachThreadInput(me, fg_thread, false);
        }
        if ok || GetForegroundWindow() == w {
            Ok(())
        } else {
            Err("Windows did not let MacroForge bring that window to the front.".into())
        }
    }
}

/// The invisible resize border around a window (Windows 10 and 11 draw it
/// outside the visible frame), so that snapped windows meet without gaps.
fn frame_margins(w: HWND) -> (i32, i32, i32, i32) {
    let outer = rect_of(w);
    let mut r = RECT::default();
    // SAFETY: writes into a local of the right size.
    let ok = unsafe {
        DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32).is_ok()
    };
    if !ok {
        return (0, 0, 0, 0);
    }
    (
        r.left - outer.x,
        r.top - outer.y,
        outer.x + outer.w - r.right,
        outer.y + outer.h - r.bottom,
    )
}

pub fn window_op(id: isize, op: &WindowOp) -> Result<(), String> {
    let w = hwnd(id);
    // SAFETY: standard window calls on a handle that may be stale (then they fail harmlessly).
    unsafe {
        if !IsWindow(w).as_bool() {
            return Err("That window has closed.".into());
        }
        match op {
            WindowOp::Activate => activate(w)?,
            WindowOp::Minimize => {
                let _ = ShowWindow(w, SW_MINIMIZE);
            }
            WindowOp::Maximize => {
                let _ = ShowWindow(w, SW_MAXIMIZE);
            }
            WindowOp::Restore => {
                if IsIconic(w).as_bool() || IsZoomed(w).as_bool() {
                    let _ = ShowWindow(w, SW_RESTORE);
                }
            }
            WindowOp::Close => {
                PostMessageW(w, WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(|e| e.to_string())?;
            }
            WindowOp::AlwaysOnTop { set } => {
                let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
                let on_now = ex & WS_EX_TOPMOST.0 != 0;
                let want = match set {
                    Toggle::On => true,
                    Toggle::Off => false,
                    Toggle::Toggle => !on_now,
                };
                let after = if want { HWND_TOPMOST } else { HWND_NOTOPMOST };
                SetWindowPos(w, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).map_err(|e| e.to_string())?;
            }
            WindowOp::Move { x, y, width, height } => {
                // A maximised or minimised window has no place of its own to change.
                if IsIconic(w).as_bool() || IsZoomed(w).as_bool() {
                    let _ = ShowWindow(w, SW_RESTORE);
                }
                let (l, t, r, b) = frame_margins(w);
                SetWindowPos(
                    w,
                    HWND::default(),
                    x - l,
                    y - t,
                    (width + l + r).max(1),
                    (height + t + b).max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
                .map_err(|e| e.to_string())?;
            }
            WindowOp::Snap { .. } => return Err("Snapping is worked out by the runner.".into()),
        }
    }
    Ok(())
}
