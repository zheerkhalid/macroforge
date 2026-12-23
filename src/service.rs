//! The engine loop on the real PC: a hidden window with the tray icon and
//! its menu, balloon notifications, a half-second timer for the triggers,
//! the hook thread, and the text a second start hands over.

use crate::engine::{lock, Cmd, Core, Inbox, UiRequest};
use crate::win::hook::{Hook, HookMsg};
use crate::win::{from_wide, hwnd, wide};
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WINDOW_CLASS: PCWSTR = w!("MacroForge.Engine");
const WM_TRAY: u32 = WM_APP + 1;
pub const WM_WAKE: u32 = WM_APP + 2;
const TIMER_TICK: usize = 1;
const COPYDATA_MAGIC: usize = 0x4D46_4F52; // "MFOR"

const MENU_OPEN: usize = 1;
const MENU_ENABLED: usize = 2;
const MENU_RECORD: usize = 3;
const MENU_STOP: usize = 4;
const MENU_PICKER: usize = 5;
const MENU_QUIT: usize = 6;
const MENU_PROFILE: usize = 100;
const MENU_MACRO: usize = 1000;

enum Event {
    TrayLeft,
    TrayMenu,
    Text(String),
    TaskbarCreated,
    Tick,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static TASKBAR_MSG: RefCell<u32> = const { RefCell::new(0) };
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static NOTES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn push(e: Event) {
    EVENTS.with(|q| q.borrow_mut().push(e));
}

/// Wakes the engine loop.
pub fn post_wake(window: isize) {
    // SAFETY: posting a private message to our own window.
    unsafe {
        let _ = PostMessageW(hwnd(window), WM_WAKE, WPARAM(0), LPARAM(0));
    }
}

/// Shows a tray balloon (from any thread).
pub fn notify(title: &str, text: &str) {
    lock(&NOTES).push((title.to_string(), text.to_string()));
    let w = WINDOW.load(Ordering::SeqCst);
    if w != 0 {
        post_wake(w);
    }
}

/// Hands text to the running MacroForge. False when none runs.
pub fn send_text(text: &str) -> bool {
    let data = wide(text);
    // SAFETY: the window is found by class; the data outlives the
    // synchronous, time-limited send.
    unsafe {
        let Ok(target) = FindWindowW(WINDOW_CLASS, PCWSTR::null()) else {
            return false;
        };
        if target.0.is_null() {
            return false;
        }
        let cds = COPYDATASTRUCT {
            dwData: COPYDATA_MAGIC,
            cbData: (data.len() * 2) as u32,
            lpData: data.as_ptr() as *mut core::ffi::c_void,
        };
        let mut result = 0usize;
        SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            3000,
            Some(&mut result as *mut usize),
        )
        .0 != 0
    }
}

unsafe extern "system" fn wnd_proc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match (lparam.0 as u32) & 0xffff {
                WM_LBUTTONUP => push(Event::TrayLeft),
                WM_RBUTTONUP => push(Event::TrayMenu),
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            push(Event::Tick);
            LRESULT(0)
        }
        WM_COPYDATA => {
            // SAFETY: lparam points to a COPYDATASTRUCT for the duration of the message.
            let cds = &*(lparam.0 as *const COPYDATASTRUCT);
            if cds.dwData == COPYDATA_MAGIC && !cds.lpData.is_null() && cds.cbData < 8192 {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                push(Event::Text(from_wide(units)));
            }
            LRESULT(1)
        }
        WM_WAKE => LRESULT(0),
        _ => {
            let taskbar = TASKBAR_MSG.with(|m| *m.borrow());
            if taskbar != 0 && msg == taskbar {
                push(Event::TaskbarCreated);
                return LRESULT(0);
            }
            DefWindowProcW(window, msg, wparam, lparam)
        }
    }
}

struct Tray {
    window: HWND,
    shown: bool,
    tip: String,
}

impl Tray {
    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            ..Default::default()
        };
        // SAFETY: loading the icon embedded by the build script (resource 1).
        unsafe {
            let module = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            data.hIcon = LoadIconW(HINSTANCE(module.0), PCWSTR(std::ptr::without_provenance(1)))
                .or_else(|_| LoadIconW(HINSTANCE::default(), IDI_APPLICATION))
                .unwrap_or_default();
        }
        copy(&mut data.szTip, &self.tip);
        data
    }

    fn show(&mut self) {
        let data = self.data();
        // SAFETY: the structure is initialised and outlives the call.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            self.shown = Shell_NotifyIconW(NIM_ADD, &data).as_bool();
        }
    }

    fn set_tip(&mut self, tip: String) {
        if tip == self.tip {
            return;
        }
        self.tip = tip;
        if self.shown {
            let data = self.data();
            // SAFETY: as above.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
    }

    fn balloon(&self, title: &str, text: &str) {
        if !self.shown {
            return;
        }
        let mut data = self.data();
        data.uFlags |= NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy(&mut data.szInfoTitle, title);
        copy(&mut data.szInfo, text);
        // SAFETY: as above.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn remove(&mut self) {
        if self.shown {
            let data = self.data();
            // SAFETY: as above.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
            self.shown = false;
        }
    }
}

fn copy(dst: &mut [u16], text: &str) {
    let max = dst.len() - 1;
    let units: Vec<u16> = text.encode_utf16().collect();
    let n = units.len().min(max);
    dst[..n].copy_from_slice(&units[..n]);
    if units.len() > max && max > 3 {
        for u in &mut dst[max - 3..max] {
            *u = '.' as u16;
        }
    }
    dst[n] = 0;
}

/// The real-PC engine loop. Returns when asked to quit.
pub fn run(mut core: Core, rx: Receiver<Inbox>, _tx: Sender<Inbox>, window_slot: Arc<AtomicU64>) {
    // SAFETY: a hidden window, a timer and a message loop owned by this
    // thread and removed before it returns.
    unsafe {
        let module = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: HINSTANCE(module.0),
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let Ok(window) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            WINDOW_CLASS,
            w!("MacroForge engine"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(module.0),
            None,
        ) else {
            return;
        };
        let raw = window.0 as isize;
        window_slot.store(raw as u64, Ordering::SeqCst);
        WINDOW.store(raw, Ordering::SeqCst);
        TASKBAR_MSG.with(|m| *m.borrow_mut() = RegisterWindowMessageW(w!("TaskbarCreated")));

        let mut tray = Tray {
            window,
            shown: false,
            tip: "MacroForge".into(),
        };
        tray.show();

        let (htx, hrx) = channel::<HookMsg>();
        let cfg = crate::engine::hook_config(&lock(&core.shared.data));
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || post_wake(raw));
        let shared = core.shared.clone();
        let on_panic: Arc<dyn Fn() + Send + Sync> = Arc::new(move || shared.cancel_runs());
        core.hook = Hook::start(cfg, htx, wake, on_panic, core.shared.uses.clone());
        core.shared.hook_running.store(core.hook.is_some(), Ordering::SeqCst);
        if core.hook.is_none() {
            notify("MacroForge", "The keyboard hook could not be started: hotkeys, snippets and remaps are off.");
        }
        SetTimer(window, TIMER_TICK, 500, None);
        core.tick(true);

        let mut running = true;
        let mut msg = MSG::default();
        while running && GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            while let Ok(m) = hrx.try_recv() {
                running &= core.handle(Inbox::Hook(m));
            }
            while running {
                match rx.try_recv() {
                    Ok(m) => running &= core.handle(m),
                    Err(_) => break,
                }
            }
            let events: Vec<Event> = EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
            for event in events {
                if !running {
                    break;
                }
                match event {
                    Event::TrayLeft => request(&core, UiRequest::Open(None)),
                    Event::TrayMenu => {
                        if let Some(choice) = tray_menu(window, &core) {
                            running &= menu_choice(choice, &mut core);
                        }
                    }
                    Event::Text(t) => running &= core.handle(Inbox::Cmd(Cmd::Handover(t))),
                    Event::TaskbarCreated => tray.show(),
                    Event::Tick => core.tick(true),
                }
            }
            let notes: Vec<(String, String)> = std::mem::take(&mut *lock(&NOTES));
            if let Some((t, x)) = notes.last() {
                tray.balloon(t, x);
            }
            let (enabled, profile) = {
                let d = lock(&core.shared.data);
                (d.settings.enabled, d.library.active_profile.clone())
            };
            let n = lock(&core.shared.running).len();
            let mut tip = String::from("MacroForge");
            if !enabled {
                tip.push_str(" (paused)");
            } else if profile != crate::model::default_profile_name() {
                tip.push_str(&format!(": {profile}"));
            }
            if n > 0 {
                tip.push_str(&format!("\n{n} running"));
            }
            tray.set_tip(tip);
        }

        if let Some(h) = core.hook.take() {
            h.stop();
        }
        core.shared.hook_running.store(false, Ordering::SeqCst);
        core.stop_all();
        core.take_remap_uses();
        core.shared.flush_log(crate::win::system::local_now(), true);
        let _ = KillTimer(window, TIMER_TICK);
        tray.remove();
        window_slot.store(0, Ordering::SeqCst);
        WINDOW.store(0, Ordering::SeqCst);
        let _ = DestroyWindow(window);
        if let Some(tx) = &core.requests {
            let _ = tx.send(UiRequest::Quit);
        }
    }
}

fn request(core: &Core, r: UiRequest) {
    if core.shared.window_open.load(Ordering::SeqCst) {
        lock(&core.shared.requests).push(r);
        core.shared.wake();
    } else if let Some(tx) = &core.requests {
        let _ = tx.send(r);
    }
}

fn menu_choice(choice: usize, core: &mut Core) -> bool {
    match choice {
        MENU_OPEN => request(core, UiRequest::Open(None)),
        MENU_ENABLED => {
            let on = lock(&core.shared.data).settings.enabled;
            return core.handle(Inbox::Cmd(Cmd::SetEnabled(!on)));
        }
        MENU_RECORD => request(core, UiRequest::Open(Some("recorder".into()))),
        MENU_STOP => core.panic(),
        MENU_PICKER => core.handle_picker(),
        MENU_QUIT => {
            core.shared.quit.store(true, Ordering::SeqCst);
            request(core, UiRequest::Quit);
            return false;
        }
        n if n >= MENU_MACRO => {
            let id = {
                let d = lock(&core.shared.data);
                tray_macros(&d.library).get(n - MENU_MACRO).map(|(id, _)| *id)
            };
            if let Some(id) = id {
                core.start_run(id, "Tray menu".into(), vec![]);
            }
        }
        n if n >= MENU_PROFILE => {
            let name = lock(&core.shared.data).library.profiles.get(n - MENU_PROFILE).map(|p| p.name.clone());
            if let Some(name) = name {
                return core.handle(Inbox::Cmd(Cmd::SetProfile(name)));
            }
        }
        _ => {}
    }
    true
}

/// Macros offered in the tray menu: enabled ones in the active profile.
fn tray_macros(lib: &crate::model::Library) -> Vec<(u64, String)> {
    let mut v: Vec<(u64, String)> = lib.active_macros().map(|m| (m.id, m.name.clone())).collect();
    v.sort_by_key(|(_, n)| n.to_lowercase());
    v.truncate(30);
    v
}

unsafe fn tray_menu(window: HWND, core: &Core) -> Option<usize> {
    let d = core.shared.data();
    let menu = CreatePopupMenu().ok()?;
    let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open MacroForge"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let flags = if d.settings.enabled { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, flags, MENU_ENABLED, w!("Enabled"));
    if let Ok(sub) = CreatePopupMenu() {
        let macros = tray_macros(&d.library);
        if macros.is_empty() {
            let _ = AppendMenuW(sub, MF_STRING | MF_GRAYED, 0, w!("No macros"));
        }
        for (i, (_, name)) in macros.iter().enumerate() {
            let t = wide(&name.replace('&', "&&"));
            let _ = AppendMenuW(sub, MF_STRING, MENU_MACRO + i, PCWSTR(t.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Run a macro"));
    }
    if let Ok(sub) = CreatePopupMenu() {
        for (i, p) in d.library.profiles.iter().enumerate().take(50) {
            let t = wide(&p.name.replace('&', "&&"));
            let f = if p.name == d.library.active_profile { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(sub, f, MENU_PROFILE + i, PCWSTR(t.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Profile"));
    }
    let _ = AppendMenuW(menu, MF_STRING, MENU_PICKER, w!("Insert a snippet..."));
    let _ = AppendMenuW(menu, MF_STRING, MENU_RECORD, w!("Record a macro..."));
    let n = lock(&core.shared.running).len();
    let stop = wide(&format!("Stop all macros\t{}", d.settings.panic_key));
    let f = if n > 0 { MF_STRING } else { MF_STRING | MF_GRAYED };
    let _ = AppendMenuW(menu, f, MENU_STOP, PCWSTR(stop.as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit MacroForge"));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(window);
    let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, 0, window, None);
    let _ = DestroyMenu(menu);
    (choice.0 > 0).then_some(choice.0 as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_text_is_cut_safely() {
        let mut buf = [0u16; 8];
        copy(&mut buf, "MacroForge is long");
        let s = String::from_utf16_lossy(&buf[..7]);
        assert!(s.ends_with("..."), "{s}");
        let mut buf = [0u16; 16];
        copy(&mut buf, "سڵاو");
        assert_eq!(String::from_utf16_lossy(&buf[..4]), "سڵاو");
        assert_eq!(buf[4], 0);
    }
}
