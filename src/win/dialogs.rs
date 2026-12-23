//! Small native dialogs used while macros run, also when the MacroForge
//! window is closed: fill-in fields, messages, confirmations and the
//! snippet picker. They are plain Windows controls, so Kurdish, Arabic and
//! other right-to-left text is shown and typed correctly.
//!
//! The window that was in front is brought back afterwards, so that typed
//! text goes where the user was working.

use super::{from_wide, wide};
use crate::template::FieldSpec;
use std::cell::RefCell;
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateFontW, DeleteObject, HFONT, HGDIOBJ};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_DOWN, VK_ESCAPE, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MacroForge.Dialog");
const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const ID_SEARCH: usize = 100;
const ID_LIST: usize = 101;
const EN_CHANGE: u32 = 0x0300;
const LBN_DBLCLK: u32 = 2;

#[derive(Default)]
struct State {
    done: Option<bool>,
    items: Vec<String>,
    shown: Vec<usize>,
    search: isize,
    list: isize,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn hw(v: isize) -> HWND {
    super::hwnd(v)
}

unsafe extern "system" fn proc_(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match (id, code) {
                (ID_OK, _) => STATE.with(|s| s.borrow_mut().done = Some(true)),
                (ID_CANCEL, _) => STATE.with(|s| s.borrow_mut().done = Some(false)),
                (ID_SEARCH, EN_CHANGE) => refilter(),
                (ID_LIST, LBN_DBLCLK) => STATE.with(|s| s.borrow_mut().done = Some(true)),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            STATE.with(|s| s.borrow_mut().done = Some(false));
            LRESULT(0)
        }
        _ => DefWindowProcW(window, msg, wparam, lparam),
    }
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: registering a window class with a static name and procedure.
        unsafe {
            let module = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: HINSTANCE(module.0),
                lpszClassName: CLASS,
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((15 + 1) as *mut _),
                hCursor: LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default(),
                hIcon: LoadIconW(HINSTANCE(module.0), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&class);
        }
    });
}

fn scale() -> f32 {
    // SAFETY: a plain query.
    (unsafe { GetDpiForSystem() } as f32 / 96.0).max(1.0)
}

struct Form {
    window: HWND,
    font: HFONT,
    s: f32,
    previous: HWND,
}

impl Form {
    fn new(title: &str, width: i32, height: i32) -> Option<Form> {
        register();
        let s = scale();
        let t = wide(title);
        // SAFETY: creating our own window; destroyed in Drop.
        unsafe {
            let previous = GetForegroundWindow();
            let module = GetModuleHandleW(PCWSTR::null()).ok()?;
            let (w, h) = ((width as f32 * s) as i32, (height as f32 * s) as i32);
            let sw = GetSystemMetrics(SM_CXSCREEN);
            let sh = GetSystemMetrics(SM_CYSCREEN);
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                CLASS,
                PCWSTR(t.as_ptr()),
                WS_POPUP | WS_CAPTION | WS_SYSMENU,
                (sw - w) / 2,
                (sh - h) / 3,
                w,
                h,
                HWND::default(),
                HMENU::default(),
                HINSTANCE(module.0),
                None,
            )
            .ok()?;
            let font = CreateFontW(
                -(15.0 * s) as i32,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Segoe UI"),
            );
            Some(Form {
                window,
                font,
                s,
                previous,
            })
        }
    }

    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.s) as i32
    }

    #[allow(clippy::too_many_arguments)]
    fn child(&self, class: PCWSTR, text: &str, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, id: usize, x: i32, y: i32, w: i32, h: i32) -> HWND {
        let t = wide(text);
        // SAFETY: a child control of our own window.
        unsafe {
            let c = CreateWindowExW(
                ex,
                class,
                PCWSTR(t.as_ptr()),
                WS_CHILD | WS_VISIBLE | style,
                self.px(x),
                self.px(y),
                self.px(w),
                self.px(h),
                self.window,
                HMENU(id as *mut _),
                HINSTANCE::default(),
                None,
            )
            .unwrap_or_default();
            SendMessageW(c, WM_SETFONT, WPARAM(self.font.0 as usize), LPARAM(1));
            c
        }
    }

    fn buttons(&self, y: i32, width: i32, ok: &str) {
        self.child(w!("BUTTON"), ok, WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), WINDOW_EX_STYLE(0), ID_OK, width - 200, y, 90, 30);
        self.child(w!("BUTTON"), "Cancel", WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32), WINDOW_EX_STYLE(0), ID_CANCEL, width - 104, y, 90, 30);
    }

    /// Shows the window and runs its own message loop until OK or Cancel.
    fn run(&self, first: HWND, on_key: impl Fn(&MSG) -> bool) -> bool {
        STATE.with(|s| s.borrow_mut().done = None);
        // SAFETY: a message loop for our own window on this thread.
        unsafe {
            let _ = ShowWindow(self.window, SW_SHOW);
            let _ = super::windows::activate(self.window);
            let _ = SetFocus(first);
            let mut msg = MSG::default();
            loop {
                if STATE.with(|s| s.borrow().done.is_some()) {
                    break;
                }
                if !GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    break;
                }
                if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize {
                    STATE.with(|s| s.borrow_mut().done = Some(false));
                    continue;
                }
                if msg.message == WM_KEYDOWN && on_key(&msg) {
                    continue;
                }
                if !IsDialogMessageW(self.window, &msg).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        STATE.with(|s| s.borrow().done == Some(true))
    }
}

impl Drop for Form {
    fn drop(&mut self) {
        // SAFETY: destroying our own window and font; then giving the focus
        // back to the window that had it.
        unsafe {
            let _ = DestroyWindow(self.window);
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            if !self.previous.0.is_null() {
                let _ = super::windows::activate(self.previous);
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
    }
}

fn text_of(c: HWND) -> String {
    // SAFETY: reads a control's text into a buffer of the reported length.
    unsafe {
        let n = GetWindowTextLengthW(c).max(0) as usize;
        let mut buf = vec![0u16; n + 1];
        let got = GetWindowTextW(c, &mut buf);
        from_wide(&buf[..got.max(0) as usize])
    }
}

/// Asks for one or more values. `None` when cancelled.
pub fn ask(title: &str, fields: &[FieldSpec]) -> Option<Vec<String>> {
    let width = 440;
    let row = 58;
    let height = 70 + row * fields.len() as i32 + 60;
    let form = Form::new(title, width, height)?;
    let mut controls: Vec<HWND> = Vec::new();
    let mut y = 16;
    for f in fields {
        form.child(w!("STATIC"), &f.name, WINDOW_STYLE(0x80 /* SS_NOPREFIX: "&" is shown */), WINDOW_EX_STYLE(0), 0, 16, y, width - 40, 20);
        let c = if f.options.is_empty() {
            let e = form.child(
                w!("EDIT"),
                &f.default,
                WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                WS_EX_CLIENTEDGE,
                0,
                16,
                y + 22,
                width - 40,
                26,
            );
            // SAFETY: selecting the default text so typing replaces it.
            unsafe {
                SendMessageW(e, 0x00B1 /* EM_SETSEL */, WPARAM(0), LPARAM(-1));
            }
            e
        } else {
            let cb = form.child(
                w!("COMBOBOX"),
                "",
                WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(0x0003 /* CBS_DROPDOWNLIST */),
                WINDOW_EX_STYLE(0),
                0,
                16,
                y + 22,
                width - 40,
                200,
            );
            for o in &f.options {
                let t = wide(o);
                // SAFETY: adding strings to our own combo box.
                unsafe {
                    SendMessageW(cb, CB_ADDSTRING, WPARAM(0), LPARAM(t.as_ptr() as isize));
                }
            }
            let sel = f.options.iter().position(|o| *o == f.default).unwrap_or(0);
            // SAFETY: as above.
            unsafe {
                SendMessageW(cb, CB_SETCURSEL, WPARAM(sel), LPARAM(0));
            }
            cb
        };
        controls.push(c);
        y += row;
    }
    form.buttons(y + 6, width, "OK");
    let ok = form.run(controls.first().copied().unwrap_or_default(), |_| false);
    let values = controls.iter().map(|c| text_of(*c)).collect();
    drop(form);
    ok.then_some(values)
}

pub fn message(title: &str, text: &str) {
    let t = wide(title);
    let x = wide(text);
    // SAFETY: a standard message box.
    unsafe {
        MessageBoxW(
            HWND::default(),
            PCWSTR(x.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_OK | MB_ICONINFORMATION | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

/// Yes / No, with No as the default.
pub fn confirm(title: &str, text: &str) -> bool {
    let t = wide(title);
    let x = wide(text);
    // SAFETY: a standard message box.
    unsafe {
        MessageBoxW(
            HWND::default(),
            PCWSTR(x.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDYES
    }
}

/// Which items contain every word of the search (case does not matter).
pub fn filter(items: &[String], search: &str) -> Vec<usize> {
    let words: Vec<String> = search.split_whitespace().map(|w| w.to_lowercase()).collect();
    items
        .iter()
        .enumerate()
        .filter(|(_, it)| {
            let l = it.to_lowercase();
            words.iter().all(|w| l.contains(w))
        })
        .map(|(i, _)| i)
        .collect()
}

fn refilter() {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        let search = text_of(hw(st.search));
        st.shown = filter(&st.items, &search);
        let list = hw(st.list);
        // SAFETY: refilling our own list box.
        unsafe {
            SendMessageW(list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
            for &i in &st.shown {
                let t = wide(&st.items[i]);
                SendMessageW(list, LB_ADDSTRING, WPARAM(0), LPARAM(t.as_ptr() as isize));
            }
            SendMessageW(list, LB_SETCURSEL, WPARAM(0), LPARAM(0));
        }
    });
}

/// The snippet picker: a search box over a list. Returns the index of the chosen item.
pub fn pick(title: &str, items: Vec<String>) -> Option<usize> {
    let width = 520;
    let height = 420;
    let form = Form::new(title, width, height)?;
    let search = form.child(
        w!("EDIT"),
        "",
        WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        WS_EX_CLIENTEDGE,
        ID_SEARCH,
        12,
        12,
        width - 32,
        28,
    );
    let list = form.child(
        w!("LISTBOX"),
        "",
        WS_TABSTOP | WS_VSCROLL | WS_BORDER | WINDOW_STYLE(0x0001 /* LBS_NOTIFY */ | 0x0100 /* LBS_NOINTEGRALHEIGHT */),
        WINDOW_EX_STYLE(0),
        ID_LIST,
        12,
        48,
        width - 32,
        height - 150,
    );
    form.child(
        w!("STATIC"),
        "Type to search. Up / Down to choose, Enter to insert, Esc to close.",
        WINDOW_STYLE(0),
        WINDOW_EX_STYLE(0),
        0,
        12,
        height - 96,
        width - 32,
        20,
    );
    form.buttons(height - 74, width, "Insert");
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.items = items;
        st.search = search.0 as isize;
        st.list = list.0 as isize;
    });
    refilter();
    let ok = form.run(search, |msg| {
        // Up and Down in the search box move through the list.
        if msg.hwnd == search && (msg.wParam.0 == VK_UP.0 as usize || msg.wParam.0 == VK_DOWN.0 as usize) {
            // SAFETY: reading and setting the selection of our own list box.
            unsafe {
                let cur = SendMessageW(list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                let count = SendMessageW(list, LB_GETCOUNT, WPARAM(0), LPARAM(0)).0;
                let next = if msg.wParam.0 == VK_UP.0 as usize { (cur - 1).max(0) } else { (cur + 1).min(count - 1) };
                SendMessageW(list, LB_SETCURSEL, WPARAM(next.max(0) as usize), LPARAM(0));
            }
            return true;
        }
        false
    });
    // SAFETY: reading the selection of our own list box.
    let sel = unsafe { SendMessageW(list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
    let chosen = STATE.with(|s| {
        let st = s.borrow();
        (sel >= 0).then(|| st.shown.get(sel as usize).copied()).flatten()
    });
    drop(form);
    if ok {
        chosen
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_filter() {
        let items = vec![
            ";addr  Home address".to_string(),
            ";sig  Signature".to_string(),
            "سڵو  سڵاو، چۆنی؟".to_string(),
        ];
        assert_eq!(filter(&items, ""), vec![0, 1, 2]);
        assert_eq!(filter(&items, "ADDR"), vec![0]);
        assert_eq!(filter(&items, "sig nat"), vec![1]);
        assert_eq!(filter(&items, "چۆنی"), vec![2]);
        assert!(filter(&items, "zzz").is_empty());
    }
}
