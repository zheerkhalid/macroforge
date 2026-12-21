//! Live tests with real input, sent only to a window this test creates.
//!
//! Before every keystroke or click the test checks that its own window is in
//! front; if it is not (another window took the focus, or Windows refused to
//! bring ours forward) the test stops sending and is skipped. It is skipped
//! as well when the PC is locked. The hook it installs belongs to a thread
//! that ends with the test, so nothing stays installed. The mouse moves only
//! inside the test window, which is opened where the pointer already is, and
//! is put back afterwards. No Windows shortcuts are sent.

use macroforge::expand::Entry;
use macroforge::keys::{Hotkey, Key, PressKind};
use macroforge::matcher::{Binding, Event};
use macroforge::model::*;
use macroforge::win::hook::{Hook, HookCmd, HookConfig, HookMsg};
use macroforge::win::input::{self, MAGIC_SEND};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

static EDIT: AtomicIsize = AtomicIsize::new(0);
static MAIN: AtomicIsize = AtomicIsize::new(0);
static CLICKS: AtomicIsize = AtomicIsize::new(0);
const BUTTON_ID: usize = 7;

fn hwnd(v: isize) -> HWND {
    HWND(v as *mut _)
}

unsafe extern "system" fn proc_(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_COMMAND && (wp.0 & 0xFFFF) == BUTTON_ID {
        CLICKS.fetch_add(1, Ordering::SeqCst);
        return LRESULT(0);
    }
    if msg == WM_SETFOCUS {
        let _ = SetFocus(hwnd(EDIT.load(Ordering::SeqCst)));
        return LRESULT(0);
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    DefWindowProcW(w, msg, wp, lp)
}

/// Opens the test window (centred on the pointer) on a thread of its own.
fn open_window() -> std::thread::JoinHandle<()> {
    let (tx, rx) = channel();
    let t = std::thread::spawn(move || unsafe {
        let module = GetModuleHandleW(PCWSTR::null()).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: HINSTANCE(module.0),
            lpszClassName: w!("MacroForgeLiveTest"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(16 as *mut _),
            ..Default::default()
        };
        RegisterClassW(&class);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let main = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("MacroForgeLiveTest"),
            w!("MacroForge live test"),
            WS_OVERLAPPED | WS_CAPTION | WS_VISIBLE,
            pt.x - 220,
            pt.y - 90,
            440,
            180,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(module.0),
            None,
        )
        .unwrap();
        let edit = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0080 /* ES_AUTOHSCROLL */),
            10,
            10,
            400,
            28,
            main,
            HMENU(std::ptr::without_provenance_mut(1)), // control id 1
            HINSTANCE(module.0),
            None,
        )
        .unwrap();
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("Test button"),
            WS_CHILD | WS_VISIBLE,
            10,
            50,
            400,
            70,
            main,
            HMENU(BUTTON_ID as *mut _),
            HINSTANCE(module.0),
            None,
        )
        .unwrap();
        MAIN.store(main.0 as isize, Ordering::SeqCst);
        EDIT.store(edit.0 as isize, Ordering::SeqCst);
        let _ = SetForegroundWindow(main);
        let _ = SetFocus(edit);
        tx.send(()).unwrap();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    rx.recv().unwrap();
    t
}

fn close_window(t: std::thread::JoinHandle<()>) {
    unsafe {
        let _ = PostMessageW(hwnd(MAIN.load(Ordering::SeqCst)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    let _ = t.join();
}

fn ours_in_front() -> bool {
    let fg = unsafe { GetForegroundWindow() }.0 as isize;
    fg != 0 && fg == MAIN.load(Ordering::SeqCst)
}

fn bring_forward() -> bool {
    for _ in 0..20 {
        if ours_in_front() {
            return true;
        }
        let _ = macroforge::win::windows::activate(hwnd(MAIN.load(Ordering::SeqCst)));
        std::thread::sleep(Duration::from_millis(100));
    }
    ours_in_front()
}

fn focus_edit() {
    // Activating the window gives the focus to the edit box (see WM_SETFOCUS).
    let _ = bring_forward();
    std::thread::sleep(Duration::from_millis(80));
}

fn text() -> String {
    std::thread::sleep(Duration::from_millis(150));
    let edit = hwnd(EDIT.load(Ordering::SeqCst));
    let mut buf = [0u16; 512];
    let n = unsafe { SendMessageW(edit, WM_GETTEXT, WPARAM(buf.len()), LPARAM(buf.as_mut_ptr() as isize)) }.0;
    String::from_utf16_lossy(&buf[..n as usize])
}

fn clear() {
    let edit = hwnd(EDIT.load(Ordering::SeqCst));
    let empty = [0u16];
    unsafe {
        SendMessageW(edit, WM_SETTEXT, WPARAM(0), LPARAM(empty.as_ptr() as isize));
    }
}

/// Sends only while the test window is in front.
macro_rules! guarded {
    ($e:expr) => {{
        if !ours_in_front() {
            println!("SKIPPED: the test window lost the focus; no more input is sent");
            return false;
        }
        $e
    }};
}

fn recv_until(rx: &Receiver<HookMsg>, ms: u64, want: impl Fn(&HookMsg) -> bool) -> Option<HookMsg> {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if let Ok(m) = rx.recv_timeout(Duration::from_millis(50)) {
            if want(&m) {
                return Some(m);
            }
        }
    }
    None
}

fn scenario() -> bool {
    // 1. Unicode typing: Kurdish, Arabic and an emoji, as the backend types them.
    focus_edit();
    guarded!(input::type_text("Hi سڵاو مرحبا 👍", MAGIC_SEND).unwrap());
    let got = text();
    assert_eq!(got, "Hi سڵاو مرحبا 👍", "typed text arrives in the test window");
    println!("ok: Unicode typing ({got})");

    // 2. Keys: Backspace twice (the emoji is one character, two UTF-16 units) and End.
    guarded!(macroforge::runner::send_keys(
        &macroforge::win::real::RealBackend::new(Arc::new(|_: &str, _: &str| {})),
        "Backspace*2, End"
    )
    .unwrap());
    assert_eq!(text(), "Hi سڵاو مرحبا", "Backspace removes the emoji and the space");
    println!("ok: send keys");
    clear();

    // 3. The hook: a snippet, a hotkey and a remap, with input that looks typed.
    let mut lib = Library::default();
    lib.snippets.push(Snippet::new(1, ";mfx", "MacroForge سڵاو"));
    let (tx, rx) = channel();
    let cfg = HookConfig {
        enabled: true,
        hotkeys_on: true,
        snippets_on: true,
        remaps_on: true,
        bindings: vec![Binding::parse(9, &Hotkey { keys: "F24".into(), press: PressKind::Press, pass_through: false }, &Scope::default()).unwrap()],
        snippets: lib.snippets.iter().map(Entry::from_snippet).collect(),
        remaps: vec![Remap {
            id: 2,
            from: Key::Vk(0x86).into(), // F23
            to: RemapTo::Key(Key::Vk(0x08)), // Backspace
            enabled: true,
            scope: Scope::default(),
            note: String::new(),
        }],
        panic: macroforge::keys::parse_chord("Ctrl+Alt+Escape").ok(),
        pause_stops: false,
        toggle: None,
    };
    let uses = Arc::new(macroforge::usage::UsageRing::new());
    let hook = Hook::start(cfg, tx, Arc::new(|| {}), Arc::new(|| {}), uses.clone()).expect("the hook thread starts");
    std::thread::sleep(Duration::from_millis(200));
    let backend = macroforge::win::real::RealBackend::new(Arc::new(|_: &str, _: &str| {}));
    focus_edit();

    // Typed abbreviation (tag 0, as if from a keyboard) expands.
    guarded!(input::type_text("x ;mfx", 0).unwrap());
    let Some(HookMsg::Expand(id, x)) = recv_until(&rx, 2000, |m| matches!(m, HookMsg::Expand(..))) else {
        panic!("the abbreviation was not seen by the hook");
    };
    assert_eq!(id, 1);
    let sn = lib.snippets[0].clone();
    guarded!(macroforge::runner::perform_expansion(&backend, &lib, &sn, &x).unwrap());
    assert_eq!(text(), "x MacroForge سڵاو", "the snippet replaced the abbreviation");
    println!("ok: snippet expansion through the hook");

    // F24 is swallowed and fires the binding.
    guarded!(input::send_events(&[Event::down(Key::Vk(0x87)), Event::up(Key::Vk(0x87))], 0).unwrap());
    assert!(recv_until(&rx, 2000, |m| *m == HookMsg::Fire(9)).is_some(), "F24 fired the hotkey");
    println!("ok: hotkey");

    // F23 acts as Backspace.
    guarded!(input::send_events(&[Event::down(Key::Vk(0x86)), Event::up(Key::Vk(0x86))], 0).unwrap());
    assert_eq!(text(), "x MacroForge سڵا", "F23 was remapped to Backspace");
    let mut noted = Vec::new();
    uses.drain(|id| noted.push(id));
    assert_eq!(noted, vec![2], "the hook noted the remap press for the log, and only that");
    println!("ok: remap (noted for the log)");

    // Recording sees keys typed into the test window, and the stop key ends it.
    hook.send(HookCmd::StartRecording { moves: false });
    std::thread::sleep(Duration::from_millis(100));
    guarded!(input::send_events(&[Event::down(Key::Vk(0x87)), Event::up(Key::Vk(0x87))], 0).unwrap());
    hook.send(HookCmd::StopRecording);
    let Some(HookMsg::Recorded(ev)) = recv_until(&rx, 2000, |m| matches!(m, HookMsg::Recorded(_))) else {
        panic!("no recording came back");
    };
    assert!(ev.len() >= 2, "the recording has the key: {ev:?}");
    println!("ok: recorder ({} events)", ev.len());
    hook.stop();

    // 4. A click on the test window's own button; the pointer is put back.
    let before = input::cursor();
    let main = hwnd(MAIN.load(Ordering::SeqCst));
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = GetWindowRect(main, &mut r);
    }
    let (bx, by) = ((r.left + r.right) / 2, r.bottom - 60);
    guarded!(input::move_mouse(bx, by).unwrap());
    guarded!(input::send_events(&[Event::down(Key::MouseLeft), Event::up(Key::MouseLeft)], MAGIC_SEND).unwrap());
    std::thread::sleep(Duration::from_millis(200));
    let _ = input::move_mouse(before.0, before.1);
    assert_eq!(CLICKS.load(Ordering::SeqCst), 1, "the button got the click");
    println!("ok: mouse click");

    // 5. MacroForge's own fill-in dialog (a window of this process).
    let asked = std::thread::spawn(|| {
        macroforge::win::dialogs::ask(
            "Live test",
            &[macroforge::template::FieldSpec { name: "City".into(), default: "x".into(), options: vec![] }],
        )
    });
    let mut ready = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        let fg = unsafe { GetForegroundWindow() };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
        if pid == std::process::id() && fg.0 as isize != MAIN.load(Ordering::SeqCst) {
            ready = true;
            break;
        }
    }
    if !ready {
        println!("SKIPPED: the dialog did not come to the front");
        unsafe {
            let fg = FindWindowW(w!("MacroForge.Dialog"), PCWSTR::null()).unwrap_or_default();
            let _ = PostMessageW(fg, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        let _ = asked.join();
        return false;
    }
    input::type_text("هەولێر", MAGIC_SEND).unwrap();
    input::send_events(&[Event::down(Key::Vk(0x0D)), Event::up(Key::Vk(0x0D))], MAGIC_SEND).unwrap();
    let got = asked.join().unwrap();
    assert_eq!(got, Some(vec!["هەولێر".to_string()]), "the dialog returned what was typed");
    println!("ok: fill-in dialog");
    true
}

#[test]
fn live_input_in_own_window() {
    if macroforge::win::system::session_locked() {
        println!("SKIPPED: the PC is locked");
        return;
    }
    if std::env::var_os("MACROFORGE_NO_LIVE").is_some() {
        println!("SKIPPED: MACROFORGE_NO_LIVE is set");
        return;
    }
    let t = open_window();
    if !bring_forward() {
        println!("SKIPPED: Windows did not bring the test window to the front");
        close_window(t);
        return;
    }
    let done = std::panic::catch_unwind(scenario);
    // Never leave keys held.
    input::release_modifiers();
    close_window(t);
    match done {
        Ok(true) => println!("LIVE TESTS PASSED"),
        Ok(false) => println!("LIVE TESTS SKIPPED PART-WAY"),
        Err(e) => std::panic::resume_unwind(e),
    }
}
