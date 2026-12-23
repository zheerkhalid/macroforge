//! The low-level keyboard and mouse hooks, on a thread of their own.
//!
//! The hook procedures only decide (with [`Matcher`], [`Expander`] and
//! [`Remapper`]) and hand work to the engine through a channel: macros never
//! run inside the hook, so input never lags and Windows never drops the hook
//! for being slow. A watchdog puts the hooks back if Windows removed them
//! anyway. The hooks end with the thread; nothing stays installed after
//! MacroForge exits.
//!
//! Keystrokes are never stored, except while the user records a macro.

use super::input::{self, MAGIC_REMAP, MAGIC_SEND};
use crate::expand::{Entry, Expander, Expansion};
use crate::keys::{format_chord, key_name, modifier_of_vk, Chord, Key, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use crate::matcher::{Binding, Decision, Event, Matcher, ID_PICKER};
use crate::model::{AppInfo, Remap};
use crate::recorder::{RecEvent, Recorded};
use crate::remap::Remapper;
use crate::usage::UsageRing;
use std::cell::RefCell;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, GetKeyboardLayout, ToUnicodeEx};
use windows::Win32::UI::WindowsAndMessaging::*;

/// What the hook tells the engine.
#[derive(Clone, Debug, PartialEq)]
pub enum HookMsg {
    /// A hotkey fired (binding id).
    Fire(u64),
    Expand(u64, Expansion),
    Panic,
    Picker,
    Toggle,
    /// A captured shortcut ("" when cancelled with Esc).
    Captured(String),
    /// Recording ended (stopped with the stop key, or asked to stop).
    Recorded(Vec<Recorded>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptureKind {
    /// A hotkey: modifiers plus a key, a lone modifier, or a mouse button.
    Chord,
    /// One key (for remaps).
    Key,
}

#[derive(Clone, Default)]
pub struct HookConfig {
    pub enabled: bool,
    pub hotkeys_on: bool,
    pub snippets_on: bool,
    pub remaps_on: bool,
    pub bindings: Vec<Binding>,
    pub snippets: Vec<Entry>,
    pub remaps: Vec<Remap>,
    pub panic: Option<Chord>,
    pub pause_stops: bool,
    pub toggle: Option<Chord>,
}

pub enum HookCmd {
    Config(Box<HookConfig>),
    StartRecording { moves: bool },
    StopRecording,
    Capture(CaptureKind),
    CancelCapture,
    /// Forget held keys and anything in progress (after the panic key or a lock).
    Reset,
    Quit,
}

const WM_HOOK_CMD: u32 = WM_APP + 40;

struct Recording {
    start: Instant,
    moves: bool,
    events: Vec<Recorded>,
    last_move: Option<(u64, i32, i32)>,
}

struct State {
    cfg: HookConfig,
    matcher: Matcher,
    expander: Expander,
    remapper: Remapper,
    /// Remap use for the log: a fixed ring of atomics, never waits.
    uses: Arc<UsageRing>,
    out: Sender<HookMsg>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Stops the running macros at once, from this thread: the engine thread
    /// may be busy (a tray menu is open, a network folder is slow) and the
    /// stop key must not wait for it.
    on_panic: Arc<dyn Fn() + Send + Sync>,
    keystate: [u8; 256],
    fg: isize,
    app: AppInfo,
    title_at: u64,
    swallow_up: Vec<Key>,
    recording: Option<Recording>,
    capture: Option<(CaptureKind, Option<Key>)>,
    pending_high: Option<u16>,
    last_kb_tick: u64,
    kb_hook: Option<HHOOK>,
    mouse_hook: Option<HHOOK>,
}

/// What a hook procedure does after its state is no longer borrowed.
#[derive(Default)]
struct Act {
    suppress: bool,
    sends: Vec<(Event, usize)>,
    msgs: Vec<HookMsg>,
    mask: bool,
    stop: Option<Arc<dyn Fn() + Send + Sync>>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn now() -> u64 {
    // SAFETY: a plain query.
    unsafe { GetTickCount64() }
}

fn is_navigation(vk: u32) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x1B | 0x5B | 0x5C | 0x5D)
}

impl State {
    fn refresh_app(&mut self, t: u64) {
        // SAFETY: plain queries.
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        if fg != self.fg {
            self.fg = fg;
            let (_, app) = super::windows::foreground_app();
            self.app = app;
            self.title_at = t;
            self.expander.reset();
        } else if t.saturating_sub(self.title_at) > 300 {
            self.app.title = super::windows::title_of(super::hwnd(fg));
            self.title_at = t;
        }
    }

    /// Caps Lock and Num Lock change once per press that reaches Windows.
    fn flip_lock(&mut self, vk: u32) {
        if vk == 0x14 || vk == 0x90 {
            self.keystate[vk as usize] ^= 0x01;
        }
    }

    /// The up of this key is kept from the apps, as its down was.
    fn swallow(&mut self, key: Key) {
        if !key.is_wheel() && !self.swallow_up.contains(&key) {
            self.swallow_up.push(key);
        }
    }

    /// Lets go of everything held through remaps and forgets what is held.
    fn let_go(&mut self, act: &mut Act) {
        for k in self.remapper.held_targets() {
            act.sends.push((Event::up(k), MAGIC_SEND));
            // Our own events are not seen by the hook: note the release here.
            if let Some(vk) = k.vk() {
                self.set_keystate(vk as u32, false);
            }
            self.matcher.released(k);
        }
        self.remapper.reset();
        self.matcher.reset();
        self.expander.reset();
    }

    /// Windows showed another desktop (lock screen, administrator prompt):
    /// keys let go of there were never seen here.
    fn forget_held(&mut self, act: &mut Act) {
        self.let_go(act);
        self.matcher.retain_down(|_| false);
        self.swallow_up.clear();
        self.pending_high = None;
        for k in self.keystate.iter_mut() {
            *k &= 0x01;
        }
    }

    fn set_keystate(&mut self, vk: u32, down: bool) {
        let vk = (vk & 0xFF) as usize;
        if down {
            if self.keystate[vk] & 0x80 == 0 {
                self.flip_lock(vk as u32);
            }
            self.keystate[vk] |= 0x80;
        } else {
            self.keystate[vk] &= !0x80;
        }
        let both = |a: usize, b: usize, s: &[u8; 256]| (s[a] | s[b]) & 0x80;
        self.keystate[0x10] = both(0xA0, 0xA1, &self.keystate);
        self.keystate[0x11] = both(0xA2, 0xA3, &self.keystate);
        self.keystate[0x12] = both(0xA4, 0xA5, &self.keystate);
    }

    fn mods(&self) -> u8 {
        let s = &self.keystate;
        let mut m = 0;
        if s[0x11] & 0x80 != 0 {
            m |= MOD_CTRL;
        }
        if s[0x12] & 0x80 != 0 {
            m |= MOD_ALT;
        }
        if s[0x10] & 0x80 != 0 {
            m |= MOD_SHIFT;
        }
        if (s[0x5B] | s[0x5C]) & 0x80 != 0 {
            m |= MOD_WIN;
        }
        m
    }

    fn chord_now(&self, key: Key) -> Chord {
        let own = key.vk().map(modifier_of_vk).unwrap_or(0);
        Chord::new(self.mods() & !own, key)
    }

    fn is_chord(&self, want: &Option<Chord>, key: Key) -> bool {
        match want {
            Some(c) => crate::matcher::key_matches(c.key, key) && c.mods == self.chord_now(key).mods,
            None => false,
        }
    }

    fn record(&mut self, ev: RecEvent) {
        if let Some(r) = &mut self.recording {
            let t = r.start.elapsed().as_millis() as u64;
            if let RecEvent::Move { x, y } = ev {
                if !r.moves {
                    return;
                }
                if let Some((lt, lx, ly)) = r.last_move {
                    if t.saturating_sub(lt) < 15 || ((x - lx).abs() < 3 && (y - ly).abs() < 3) {
                        return;
                    }
                }
                r.last_move = Some((t, x, y));
            }
            if r.events.len() < 200_000 {
                r.events.push(Recorded { t, ev });
            }
        }
    }

    fn finish_recording(&mut self, from_ui: bool) -> Option<Vec<Recorded>> {
        let r = self.recording.take()?;
        let mut ev = r.events;
        // The stop key's modifiers, pressed last, are not part of the macro.
        while let Some(Recorded { ev: RecEvent::Key { key, down: true }, .. }) = ev.last() {
            if key.modifier() != 0 {
                ev.pop();
            } else {
                break;
            }
        }
        // Stopped with a click on MacroForge's Stop button: drop that click.
        if from_ui {
            while matches!(ev.last(), Some(Recorded { ev: RecEvent::Button { .. } | RecEvent::Move { .. }, .. })) {
                ev.pop();
            }
        }
        Some(ev)
    }

    fn panic(&mut self, act: &mut Act) {
        act.stop = Some(self.on_panic.clone());
        act.msgs.push(HookMsg::Panic);
        self.let_go(act);
        self.capture = None;
        if let Some(ev) = self.finish_recording(false) {
            act.msgs.push(HookMsg::Recorded(ev));
        }
    }

    fn chars_for(&self, vk: u32, scan: u32) -> Vec<char> {
        let mut buf = [0u16; 8];
        // SAFETY: plain queries; flag 0x4 leaves the keyboard state (dead keys) untouched.
        let n = unsafe {
            let thread = GetWindowThreadProcessId(super::hwnd(self.fg), None);
            let hkl = GetKeyboardLayout(thread);
            ToUnicodeEx(vk, scan, &self.keystate, &mut buf, 0x4, hkl)
        };
        if n <= 0 {
            return Vec::new();
        }
        String::from_utf16_lossy(&buf[..n as usize]).chars().collect()
    }

    fn feed_expander(&mut self, vk: u32, scan: u32, act: &mut Act) {
        if !self.cfg.snippets_on || self.expander.is_empty() {
            return;
        }
        let m = self.mods();
        // Ctrl or Win shortcuts end the word; Ctrl+Alt is AltGr and types.
        if m & MOD_WIN != 0 || (m & MOD_CTRL != 0 && m & MOD_ALT == 0) || (m & MOD_ALT != 0 && m & MOD_CTRL == 0) {
            if modifier_of_vk(vk as u16) == 0 {
                self.expander.reset();
            }
            return;
        }
        let chars: Vec<char> = if vk == 0xE7 {
            // VK_PACKET: a character typed by an IME or an on-screen keyboard.
            let unit = (scan & 0xFFFF) as u16;
            if (0xD800..0xDC00).contains(&unit) {
                self.pending_high = Some(unit);
                return;
            }
            let units: Vec<u16> = match self.pending_high.take() {
                Some(h) => vec![h, unit],
                None => vec![unit],
            };
            String::from_utf16_lossy(&units).chars().collect()
        } else {
            if modifier_of_vk(vk as u16) != 0 || vk == 0x14 || vk == 0x90 {
                return;
            }
            if is_navigation(vk) {
                self.expander.reset();
                return;
            }
            self.chars_for(vk, scan)
        };
        for c in chars {
            if let Some(x) = self.expander.on_char(c, &self.app) {
                act.msgs.push(HookMsg::Expand(x.id, x));
            }
        }
    }

    fn apply(&mut self, d: Decision, act: &mut Act) {
        for id in d.fire {
            if id == ID_PICKER {
                act.msgs.push(HookMsg::Picker);
            } else {
                act.msgs.push(HookMsg::Fire(id));
            }
        }
        for ev in d.replay {
            act.sends.push((ev, MAGIC_SEND));
        }
        act.mask |= d.mask;
        act.suppress |= d.suppress;
    }

    /// Capture mode: the next shortcut is reported instead of acting.
    fn on_capture(&mut self, key: Key, down: bool, act: &mut Act) -> bool {
        let Some((kind, pending_mod)) = self.capture else {
            return false;
        };
        act.suppress = true;
        if down {
            if key == Key::Vk(0x1B) && self.mods() & !key.modifier() == 0 {
                self.capture = None;
                act.msgs.push(HookMsg::Captured(String::new()));
                self.swallow(key);
                return true;
            }
            if kind == CaptureKind::Key {
                self.capture = None;
                act.msgs.push(HookMsg::Captured(key_name(key)));
                self.swallow(key);
                return true;
            }
            if key.modifier() != 0 {
                // Wait: a modifier may be the start of a combination or a key of its own.
                self.capture = Some((kind, Some(key)));
                act.suppress = false;
                return true;
            }
            if key == Key::MouseLeft || key == Key::MouseRight {
                act.suppress = false;
                return true;
            }
            let chord = self.chord_now(key);
            self.capture = None;
            act.msgs.push(HookMsg::Captured(format_chord(&chord)));
            self.swallow(key);
            // Releasing Win or Alt after a swallowed key must not open menus.
            act.mask |= chord.mods & (MOD_WIN | MOD_ALT) != 0;
        } else {
            act.suppress = false;
            if pending_mod == Some(key) {
                self.capture = None;
                act.msgs.push(HookMsg::Captured(key_name(key)));
                act.mask |= key.modifier() & (MOD_WIN | MOD_ALT) != 0;
            }
        }
        true
    }

    fn on_key(&mut self, vk: u32, scan: u32, flags: u32, extra: usize, down: bool) -> Act {
        let act = self.decide_key(vk, scan, flags, extra, down);
        self.note_use();
        act
    }

    fn on_mouse(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> Act {
        let act = self.decide_mouse(msg, info);
        self.note_use();
        act
    }

    /// Notes a remap that was just pressed (a new press, not a repeat) for
    /// the log: the remap's id only, into the ring; no waiting, no allocation.
    fn note_use(&mut self) {
        if let Some(id) = self.remapper.take_fired() {
            self.uses.push(id);
        }
    }

    fn decide_key(&mut self, vk: u32, scan: u32, flags: u32, extra: usize, down: bool) -> Act {
        let mut act = Act::default();
        let injected = flags & LLKHF_INJECTED.0 != 0;
        if injected && extra == MAGIC_SEND {
            if down {
                self.flip_lock(vk);
            }
            return act;
        }
        let from_remap = injected && extra == MAGIC_REMAP;
        let t = now();
        self.last_kb_tick = t;
        let key = Key::Vk(vk as u16);
        let ev = Event { key, down };
        if !from_remap {
            // Shortcut remaps (the Copilot key) need to know which
            // modifiers are physically held, whatever happens below.
            self.remapper.observe(ev);
        }
        let was_down = self.keystate[(vk & 0xFF) as usize] & 0x80 != 0;
        if down {
            self.refresh_app(t);
        }
        // The keystate follows the keys the app will see; remapped originals
        // are updated after the remap decision below.
        let physical_remapped = !from_remap && self.cfg.enabled && self.cfg.remaps_on && !self.remapper.is_empty();

        // Auto-repeat of a key whose press was already acted on.
        if down && self.swallow_up.contains(&key) {
            act.suppress = true;
            return act;
        }
        // The stop key works always, even with MacroForge paused.
        if down && !was_down && !from_remap {
            let pause = self.cfg.pause_stops && vk == 0x13 && self.mods() == 0;
            if pause || self.is_chord(&self.cfg.panic, key) {
                self.panic(&mut act);
                self.swallow(key);
                act.suppress = true;
                act.mask = self.mods() & (MOD_WIN | MOD_ALT) != 0;
                return act;
            }
        }
        if !down {
            if let Some(i) = self.swallow_up.iter().position(|k| *k == key) {
                self.swallow_up.remove(i);
                self.set_keystate(vk, false);
                self.matcher.released(key);
                act.suppress = true;
                return act;
            }
        }
        // The release of a remapped key goes to its target even when remaps
        // were switched off or MacroForge was paused while it was held:
        // otherwise the target (say Ctrl) would stay down.
        if !down && !from_remap && self.remapper.is_held(key) {
            if let Some(out) = self.remapper.on_event(ev, &self.app) {
                for e in &out {
                    act.sends.push((*e, MAGIC_REMAP));
                }
                act.suppress = true;
                return act;
            }
        }
        if self.capture.is_some() {
            self.set_keystate(vk, down);
            self.on_capture(key, down, &mut act);
            if down && !was_down && act.suppress {
                self.flip_lock(vk);
            }
            if !down {
                self.matcher.released(key);
            }
            return act;
        }
        if down && !was_down && self.is_chord(&self.cfg.toggle, key) {
            act.msgs.push(HookMsg::Toggle);
            self.swallow(key);
            act.suppress = true;
            act.mask = self.mods() & (MOD_WIN | MOD_ALT) != 0;
            return act;
        }
        if !self.cfg.enabled {
            self.set_keystate(vk, down);
            if !down {
                self.matcher.released(key);
            }
            return act;
        }
        if physical_remapped {
            if let Some(out) = self.remapper.on_event(ev, &self.app) {
                for e in &out {
                    act.sends.push((*e, MAGIC_REMAP));
                }
                act.suppress = true;
                return act;
            }
        }
        self.set_keystate(vk, down);
        if self.recording.is_some() {
            self.record(RecEvent::Key { key, down });
            if !down {
                self.matcher.released(key);
            }
            return act;
        }
        if self.cfg.hotkeys_on || self.cfg.snippets_on {
            let d = self.matcher.on_event(ev, t, &self.app);
            let suppressed = d.suppress;
            self.apply(d, &mut act);
            if suppressed {
                if down && !was_down {
                    // Held back: Caps Lock did not change (a replayed tap will).
                    self.flip_lock(vk);
                }
                return act;
            }
        }
        if down {
            self.feed_expander(vk, scan, &mut act);
        } else {
            self.matcher.released(key);
        }
        act
    }

    fn decide_mouse(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> Act {
        let mut act = Act::default();
        let injected = info.flags & 0x1 != 0;
        if injected && info.dwExtraInfo == MAGIC_SEND {
            return act;
        }
        let (x, y) = (info.pt.x, info.pt.y);
        let hi = (info.mouseData >> 16) as u16;
        let (key, down) = match msg {
            WM_MOUSEMOVE => {
                self.record(RecEvent::Move { x, y });
                return act;
            }
            WM_LBUTTONDOWN => (Key::MouseLeft, true),
            WM_LBUTTONUP => (Key::MouseLeft, false),
            WM_RBUTTONDOWN => (Key::MouseRight, true),
            WM_RBUTTONUP => (Key::MouseRight, false),
            WM_MBUTTONDOWN => (Key::MouseMiddle, true),
            WM_MBUTTONUP => (Key::MouseMiddle, false),
            WM_XBUTTONDOWN => (if hi == 1 { Key::MouseX1 } else { Key::MouseX2 }, true),
            WM_XBUTTONUP => (if hi == 1 { Key::MouseX1 } else { Key::MouseX2 }, false),
            WM_MOUSEWHEEL => (if hi as i16 > 0 { Key::WheelUp } else { Key::WheelDown }, true),
            WM_MOUSEHWHEEL => (if hi as i16 > 0 { Key::WheelRight } else { Key::WheelLeft }, true),
            _ => return act,
        };
        if down {
            self.expander.reset();
        }
        if self.capture.is_some() {
            self.on_capture(key, down, &mut act);
            if !down {
                self.matcher.released(key);
            }
            return act;
        }
        if !down {
            if let Some(i) = self.swallow_up.iter().position(|k| *k == key) {
                self.swallow_up.remove(i);
                self.matcher.released(key);
                act.suppress = true;
                return act;
            }
        }
        let ev = Event { key, down };
        if !down && !injected && self.remapper.is_held(key) {
            if let Some(out) = self.remapper.on_event(ev, &self.app) {
                for e in &out {
                    act.sends.push((*e, MAGIC_REMAP));
                }
                act.suppress = true;
                return act;
            }
        }
        if !self.cfg.enabled {
            if !down {
                self.matcher.released(key);
            }
            return act;
        }
        if self.cfg.remaps_on && !injected && self.remapper.uses_mouse() {
            if down {
                self.refresh_app(now());
            }
            if let Some(out) = self.remapper.on_event(ev, &self.app) {
                for e in &out {
                    act.sends.push((*e, MAGIC_REMAP));
                }
                act.suppress = true;
                return act;
            }
        }
        if self.recording.is_some() {
            if key.is_wheel() {
                self.record(RecEvent::Wheel { key, x, y });
            } else {
                self.record(RecEvent::Button { key, down, x, y });
                if !down {
                    self.matcher.released(key);
                }
            }
            return act;
        }
        if self.cfg.hotkeys_on {
            if down {
                self.refresh_app(now());
            }
            let d = self.matcher.on_event(ev, now(), &self.app);
            self.apply(d, &mut act);
        }
        act
    }

    fn wants_mouse(&self) -> bool {
        let b = self.cfg.enabled
            && self.cfg.hotkeys_on
            // A lone modifier needs to know about "Ctrl+click", too.
            && self.cfg.bindings.iter().any(|b| b.is_lone_modifier() || b.chords.iter().any(|c| c.key.is_mouse() || c.prefix.is_some_and(|p| p.is_mouse())));
        b || self.recording.is_some()
            || self.capture.is_some()
            || (self.cfg.enabled && self.cfg.remaps_on && self.remapper.uses_mouse())
            || self.remapper.holds_mouse()
            || (self.cfg.enabled && self.cfg.snippets_on && !self.expander.is_empty())
    }
}

fn finish(act: Act, out: &Sender<HookMsg>, wake: &Arc<dyn Fn() + Send + Sync>) {
    if let Some(stop) = &act.stop {
        stop();
    }
    if act.mask {
        input::mask();
    }
    if !act.sends.is_empty() {
        let mut i = 0;
        while i < act.sends.len() {
            let tag = act.sends[i].1;
            let mut batch = Vec::new();
            while i < act.sends.len() && act.sends[i].1 == tag {
                batch.push(act.sends[i].0);
                i += 1;
            }
            let _ = input::send_events(&batch, tag);
        }
    }
    if !act.msgs.is_empty() {
        for m in act.msgs {
            let _ = out.send(m);
        }
        wake();
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL, lparam points to a KBDLLHOOKSTRUCT.
        let k = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let done = STATE.with(|s| {
            let mut s = s.try_borrow_mut().ok()?;
            let st = s.as_mut()?;
            let act = st.on_key(k.vkCode, k.scanCode, k.flags.0, k.dwExtraInfo, down);
            Some((act, st.out.clone(), st.wake.clone()))
        });
        if let Some((act, out, wake)) = done {
            let suppress = act.suppress;
            finish(act, &out, &wake);
            if suppress {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_MOUSE_LL, lparam points to an MSLLHOOKSTRUCT.
        let m = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let done = STATE.with(|s| {
            let mut s = s.try_borrow_mut().ok()?;
            let st = s.as_mut()?;
            let act = st.on_mouse(wparam.0 as u32, m);
            Some((act, st.out.clone(), st.wake.clone()))
        });
        if let Some((act, out, wake)) = done {
            let suppress = act.suppress;
            finish(act, &out, &wake);
            if suppress {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

thread_local! {
    /// The last window event, for the message loop of the hook thread.
    static SIGNAL: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Windows asks the hook installed last first. Remote desktop programs and
/// games install one of their own when their window comes to the front and
/// keep the Windows key for themselves, so a remapped Copilot key
/// (Win+Shift+F23) would arrive without its Win. The hook is put back in
/// front shortly after each window change. A desktop switch wins over it.
unsafe extern "system" fn win_event(_: HWINEVENTHOOK, event: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    SIGNAL.with(|s| {
        if s.get() != EVENT_SYSTEM_DESKTOPSWITCH {
            s.set(event);
        }
    });
    // Out-of-context events are delivered inside GetMessage, which goes on
    // waiting: wake the loop.
    let _ = PostThreadMessageW(GetCurrentThreadId(), WM_HOOK_CMD, WPARAM(0), LPARAM(0));
}

unsafe fn install(kind: WINDOWS_HOOK_ID) -> Option<HHOOK> {
    let module = GetModuleHandleW(None).unwrap_or_default();
    let proc_: HOOKPROC = if kind == WH_KEYBOARD_LL { Some(keyboard_proc) } else { Some(mouse_proc) };
    SetWindowsHookExW(kind, proc_, HINSTANCE(module.0), 0).ok()
}

/// The hook thread and how to reach it.
pub struct Hook {
    thread_id: u32,
    cmds: Arc<Mutex<Vec<HookCmd>>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Hook {
    /// Starts the thread with the hooks. `wake` is called after messages were sent on `out`.
    /// `on_panic` is called on the hook thread when the stop key is pressed.
    pub fn start(
        config: HookConfig,
        out: Sender<HookMsg>,
        wake: Arc<dyn Fn() + Send + Sync>,
        on_panic: Arc<dyn Fn() + Send + Sync>,
        uses: Arc<UsageRing>,
    ) -> Option<Hook> {
        let cmds: Arc<Mutex<Vec<HookCmd>>> = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let thread_cmds = cmds.clone();
        let join = std::thread::Builder::new()
            .name("macroforge-hook".into())
            .spawn(move || run(config, out, wake, on_panic, uses, thread_cmds, tx))
            .ok()?;
        let thread_id = rx.recv_timeout(std::time::Duration::from_secs(5)).ok()?;
        Some(Hook {
            thread_id,
            cmds,
            join: Some(join),
        })
    }

    pub fn send(&self, cmd: HookCmd) {
        if let Ok(mut q) = self.cmds.lock() {
            q.push(cmd);
        }
        // SAFETY: posting to our own thread's queue.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_HOOK_CMD, WPARAM(0), LPARAM(0));
        }
    }

    pub fn stop(mut self) {
        self.send(HookCmd::Quit);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        if self.join.is_some() {
            self.send(HookCmd::Quit);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }
}

fn apply_config(st: &mut State, cfg: HookConfig) {
    let mut bindings = cfg.bindings.clone();
    if !cfg.hotkeys_on {
        bindings.retain(|b| b.id == ID_PICKER);
    }
    if !cfg.snippets_on {
        bindings.retain(|b| b.id != ID_PICKER);
    }
    st.matcher.set_bindings(bindings);
    st.expander.set_entries(if cfg.snippets_on { cfg.snippets.clone() } else { Vec::new() });
    st.remapper.set(if cfg.remaps_on { &cfg.remaps } else { &[] });
    st.cfg = cfg;
}

fn sync_mouse_hook(st: &mut State) {
    let want = st.wants_mouse();
    // SAFETY: installing / removing our own hook on this thread.
    unsafe {
        match (want, st.mouse_hook) {
            (true, None) => st.mouse_hook = install(WH_MOUSE_LL),
            (false, Some(h)) => {
                let _ = UnhookWindowsHookEx(h);
                st.mouse_hook = None;
            }
            _ => {}
        }
    }
}

fn run(
    config: HookConfig,
    out: Sender<HookMsg>,
    wake: Arc<dyn Fn() + Send + Sync>,
    on_panic: Arc<dyn Fn() + Send + Sync>,
    uses: Arc<UsageRing>,
    cmds: Arc<Mutex<Vec<HookCmd>>>,
    ready: std::sync::mpsc::Sender<u32>,
) {
    // SAFETY: the hooks, timers and message queue all belong to this thread
    // and are removed before it ends.
    unsafe {
        let mut msg = MSG::default();
        // Create the message queue before anyone posts to it.
        let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
        let mut keystate = [0u8; 256];
        keystate[0x14] = (GetKeyState(0x14) & 1) as u8;
        keystate[0x90] = (GetKeyState(0x90) & 1) as u8;
        let mut st = State {
            cfg: HookConfig::default(),
            matcher: Matcher::default(),
            expander: Expander::default(),
            remapper: Remapper::default(),
            uses,
            out,
            wake,
            on_panic,
            keystate,
            fg: 0,
            app: AppInfo::default(),
            title_at: 0,
            swallow_up: Vec::new(),
            recording: None,
            capture: None,
            pending_high: None,
            last_kb_tick: now(),
            kb_hook: None,
            mouse_hook: None,
        };
        apply_config(&mut st, config);
        st.kb_hook = install(WH_KEYBOARD_LL);
        sync_mouse_hook(&mut st);
        STATE.with(|s| *s.borrow_mut() = Some(st));
        let _ = ready.send(GetCurrentThreadId());
        let watchdog_timer = SetTimer(HWND::default(), 0, 5000, None);
        // Another window came to the front, or another desktop was shown.
        let watch = |event: u32| SetWinEventHook(event, event, None, Some(win_event), 0, 0, WINEVENT_OUTOFCONTEXT);
        let watches = [watch(EVENT_SYSTEM_FOREGROUND), watch(EVENT_SYSTEM_DESKTOPSWITCH)];
        let mut first_timer = 0usize;
        let mut first_left = 0u8;
        let mut poll_timer = 0usize;
        let mut running = true;
        while running && GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            if msg.message == WM_HOOK_CMD {
                let list: Vec<HookCmd> = cmds.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
                let mut acts = Vec::new();
                STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    let Some(st) = s.as_mut() else { return };
                    for c in list {
                        match c {
                            HookCmd::Config(cfg) => {
                                apply_config(st, *cfg);
                                // Without the mouse hook, a button's release is not seen.
                                st.matcher.retain_down(|k| !k.is_mouse());
                            }
                            HookCmd::StartRecording { moves } => {
                                st.recording = Some(Recording {
                                    start: Instant::now(),
                                    moves,
                                    events: Vec::new(),
                                    last_move: None,
                                });
                            }
                            HookCmd::StopRecording => {
                                if let Some(ev) = st.finish_recording(true) {
                                    let _ = st.out.send(HookMsg::Recorded(ev));
                                    (st.wake)();
                                }
                            }
                            HookCmd::Capture(kind) => st.capture = Some((kind, None)),
                            HookCmd::CancelCapture => st.capture = None,
                            HookCmd::Reset => {
                                let mut act = Act::default();
                                st.forget_held(&mut act);
                                acts.push((act, st.out.clone(), st.wake.clone()));
                            }
                            HookCmd::Quit => running = false,
                        }
                    }
                    sync_mouse_hook(st);
                });
                for (a, o, w) in acts {
                    finish(a, &o, &w);
                }
            } else if msg.message == WM_TIMER && msg.hwnd.0.is_null() {
                let id = msg.wParam.0;
                let mut done = None;
                STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    let Some(st) = s.as_mut() else { return };
                    if id == first_timer && id != 0 {
                        // Put the hook first in line again (see `win_event`).
                        // The new one goes in before the old one leaves: no gap.
                        if let Some(new) = install(WH_KEYBOARD_LL) {
                            if let Some(old) = st.kb_hook.replace(new) {
                                let _ = UnhookWindowsHookEx(old);
                            }
                        }
                        first_left = first_left.saturating_sub(1);
                    } else if id == poll_timer {
                        let d = st.matcher.poll(now());
                        let mut act = Act::default();
                        st.apply(d, &mut act);
                        act.suppress = false;
                        done = Some((act, st.out.clone(), st.wake.clone()));
                    } else if id == watchdog_timer {
                        // Windows removes a hook that once took too long, silently.
                        // If input arrived recently but the keyboard hook has been
                        // quiet for a minute, put the hooks back.
                        let idle_ms = super::system::idle_seconds() * 1000;
                        if idle_ms < 5000 && now().saturating_sub(st.last_kb_tick) > 60_000 {
                            if let Some(h) = st.kb_hook.take() {
                                let _ = UnhookWindowsHookEx(h);
                            }
                            st.kb_hook = install(WH_KEYBOARD_LL);
                            if let Some(h) = st.mouse_hook.take() {
                                let _ = UnhookWindowsHookEx(h);
                            }
                            sync_mouse_hook(st);
                            st.last_kb_tick = now();
                        }
                    }
                });
                if let Some((a, o, w)) = done {
                    finish(a, &o, &w);
                }
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            match SIGNAL.with(|s| s.replace(0)) {
                EVENT_SYSTEM_FOREGROUND => {
                    if first_timer != 0 {
                        let _ = KillTimer(HWND::default(), first_timer);
                    }
                    first_timer = SetTimer(HWND::default(), 0, 300, None);
                    first_left = 3;
                }
                EVENT_SYSTEM_DESKTOPSWITCH => {
                    let mut act = Act::default();
                    let done = STATE.with(|s| {
                        s.borrow_mut().as_mut().map(|st| {
                            st.forget_held(&mut act);
                            (st.out.clone(), st.wake.clone())
                        })
                    });
                    if let Some((o, w)) = done {
                        finish(act, &o, &w);
                    }
                }
                _ => {}
            }
            if first_timer != 0 && first_left == 0 {
                let _ = KillTimer(HWND::default(), first_timer);
                first_timer = 0;
            }
            // A fast timer only while a hold or a sequence is pending.
            let pending = STATE.with(|s| s.borrow().as_ref().map(|st| st.matcher.pending()).unwrap_or(false));
            if pending && poll_timer == 0 {
                poll_timer = SetTimer(HWND::default(), 0, 25, None);
            } else if !pending && poll_timer != 0 {
                let _ = KillTimer(HWND::default(), poll_timer);
                poll_timer = 0;
            }
        }
        STATE.with(|s| {
            if let Some(st) = s.borrow_mut().take() {
                if let Some(h) = st.kb_hook {
                    let _ = UnhookWindowsHookEx(h);
                }
                if let Some(h) = st.mouse_hook {
                    let _ = UnhookWindowsHookEx(h);
                }
            }
        });
        for w in watches {
            if !w.is_invalid() {
                let _ = UnhookWinEvent(w);
            }
        }
        for t in [poll_timer, first_timer, watchdog_timer] {
            if t != 0 {
                let _ = KillTimer(HWND::default(), t);
            }
        }
    }
}

/// The text a binding id maps to for picker / system keys (for tests).
pub fn is_system(id: u64) -> bool {
    id > crate::matcher::SYSTEM_IDS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_keys() {
        assert!(is_navigation(0x25));
        assert!(is_navigation(0x1B));
        assert!(!is_navigation(0x41));
        assert!(is_system(ID_PICKER));
        assert!(!is_system(42));
    }

    /// A hook state without the hooks: the decisions only, nothing is sent.
    fn state(cfg: HookConfig) -> (State, std::sync::mpsc::Receiver<HookMsg>, Arc<std::sync::atomic::AtomicUsize>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let stops = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let s2 = stops.clone();
        let mut st = State {
            cfg: HookConfig::default(),
            matcher: Matcher::default(),
            expander: Expander::default(),
            remapper: Remapper::default(),
            uses: Arc::new(UsageRing::new()),
            out: tx,
            wake: Arc::new(|| {}),
            on_panic: Arc::new(move || {
                s2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }),
            keystate: [0; 256],
            fg: 0,
            app: AppInfo::default(),
            title_at: 0,
            swallow_up: Vec::new(),
            recording: None,
            capture: None,
            pending_high: None,
            last_kb_tick: 0,
            kb_hook: None,
            mouse_hook: None,
        };
        apply_config(&mut st, cfg);
        (st, rx, stops)
    }

    #[test]
    fn the_stop_key_stops_macros_without_waiting_for_the_engine() {
        let cfg = HookConfig {
            enabled: false,
            panic: crate::keys::parse_chord("Ctrl+Alt+Esc").ok(),
            pause_stops: true,
            ..Default::default()
        };
        let (mut st, rx, stops) = state(cfg);
        let act = st.on_key(0x13, 0x45, 0, 0, true);
        assert!(act.suppress);
        assert!(act.msgs.contains(&HookMsg::Panic));
        // The macros are told to stop on the hook thread itself.
        let out = st.out.clone();
        let wake = st.wake.clone();
        finish(act, &out, &wake);
        assert_eq!(stops.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(rx.try_recv(), Ok(HookMsg::Panic));
        // An ordinary key does not.
        let act = st.on_key(0x41, 0x1E, 0, 0, true);
        assert!(act.stop.is_none());
    }

    #[test]
    fn a_remapped_key_is_released_after_pausing_or_switching_remaps_off() {
        let remap = Remap {
            id: 1,
            from: Key::Vk(0x14).into(),
            to: crate::model::RemapTo::Key(Key::Vk(0xA2)),
            enabled: true,
            scope: Default::default(),
            note: String::new(),
        };
        let cfg = HookConfig {
            enabled: true,
            remaps_on: true,
            remaps: vec![remap],
            ..Default::default()
        };
        for change in 0..2 {
            let (mut st, _rx, _) = state(cfg.clone());
            let act = st.on_key(0x14, 0x3A, 0, 0, true);
            assert!(act.suppress);
            assert_eq!(act.sends, vec![(Event::down(Key::Vk(0xA2)), MAGIC_REMAP)]);
            // CapsLock (now Ctrl) is held while MacroForge is paused, or remaps are switched off.
            let mut off = cfg.clone();
            if change == 0 {
                off.enabled = false;
            } else {
                off.remaps_on = false;
            }
            apply_config(&mut st, off);
            let act = st.on_key(0x14, 0x3A, 0, 0, false);
            assert!(act.suppress, "case {change}");
            assert_eq!(act.sends, vec![(Event::up(Key::Vk(0xA2)), MAGIC_REMAP)], "case {change}: Ctrl is let go");
            // After that the key is no longer remapped.
            let act = st.on_key(0x14, 0x3A, 0, 0, true);
            assert!(act.sends.is_empty() && !act.suppress);
        }
    }

    #[test]
    fn the_copilot_key_as_left_ctrl_through_the_hook() {
        let remap = Remap {
            id: 1,
            from: crate::model::RemapFrom::COPILOT,
            to: crate::model::RemapTo::Key(Key::Vk(0xA2)),
            enabled: true,
            scope: Default::default(),
            note: String::new(),
        };
        let cfg = HookConfig {
            enabled: true,
            remaps_on: true,
            hotkeys_on: true,
            remaps: vec![remap],
            bindings: vec![Binding::parse(9, &crate::keys::Hotkey::new("Ctrl+C"), &Default::default()).unwrap()],
            ..Default::default()
        };
        let (mut st, _rx, _) = state(cfg);
        let inj = LLKHF_INJECTED.0;
        // What MacroForge sends comes back through the hook, marked as its own.
        let echo = |st: &mut State, act: &Act| {
            for (e, tag) in &act.sends {
                let a = st.on_key(e.key.vk().unwrap() as u32, 0, inj, *tag, e.down);
                assert!(!a.suppress, "MacroForge's own keys pass");
            }
        };
        // The keyboard sends LWin, LShift, F23.
        assert!(!st.on_key(0x5B, 0x5B, 0, 0, true).suppress);
        assert!(!st.on_key(0xA0, 0x2A, 0, 0, true).suppress);
        let act = st.on_key(0x86, 0x6E, 0, 0, true);
        assert!(act.suppress, "F23 does not reach the apps (Copilot does not open)");
        let sent: Vec<Event> = act.sends.iter().map(|(e, _)| *e).collect();
        assert_eq!(
            sent,
            vec![
                Event::down(Key::Vk(0xE8)),
                Event::up(Key::Vk(0xE8)),
                Event::up(Key::Vk(0xA0)),
                Event::up(Key::Vk(0x5B)),
                Event::down(Key::Vk(0xA2)),
            ]
        );
        assert!(act.sends.iter().all(|(_, t)| *t == MAGIC_REMAP));
        echo(&mut st, &act);
        // The apps now see only Ctrl held.
        assert_eq!(st.mods(), MOD_CTRL);
        // Key repeat.
        let act = st.on_key(0x86, 0x6E, 0, 0, true);
        assert_eq!(act.sends, vec![(Event::down(Key::Vk(0xA2)), MAGIC_REMAP)]);
        echo(&mut st, &act);
        // C while held is Ctrl+C: the Ctrl+C hotkey fires.
        let act = st.on_key(0x43, 0x2E, 0, 0, true);
        assert!(act.msgs.contains(&HookMsg::Fire(9)), "Ctrl+C was seen: {:?}", act.msgs);
        st.on_key(0x43, 0x2E, 0, 0, false);
        // Release: F23, LShift, LWin.
        let act = st.on_key(0x86, 0x6E, 0, 0, false);
        assert!(act.suppress);
        assert_eq!(act.sends, vec![(Event::up(Key::Vk(0xA2)), MAGIC_REMAP)]);
        echo(&mut st, &act);
        for vk in [0xA0, 0x5B] {
            let act = st.on_key(vk, 0, 0, 0, false);
            assert!(act.suppress && act.sends.is_empty(), "the second release of {vk:#x} is kept from the apps");
            assert!(!act.mask);
        }
        assert_eq!(st.mods(), 0, "nothing is left held");
        // Win on its own works again.
        assert!(!st.on_key(0x5B, 0x5B, 0, 0, true).suppress);
        assert!(!st.on_key(0x5B, 0x5B, 0, 0, false).suppress);
    }

    #[test]
    fn remap_presses_reach_the_log_ring_without_repeats_or_other_keys() {
        let remap = Remap {
            id: 31,
            from: Key::Vk(0x14).into(),
            to: crate::model::RemapTo::Key(Key::Vk(0xA2)),
            enabled: true,
            scope: Default::default(),
            note: String::new(),
        };
        let cfg = HookConfig {
            enabled: true,
            remaps_on: true,
            snippets_on: true,
            remaps: vec![remap],
            ..Default::default()
        };
        let (mut st, _rx, _) = state(cfg.clone());
        for _ in 0..3 {
            st.on_key(0x14, 0x3A, 0, 0, true);
            // Auto-repeat while held.
            st.on_key(0x14, 0x3A, 0, 0, true);
            st.on_key(0x14, 0x3A, 0, 0, true);
            // Typing in between is never noted.
            st.on_key(0x41, 0x1E, 0, 0, true);
            st.on_key(0x41, 0x1E, 0, 0, false);
            st.on_key(0x14, 0x3A, 0, 0, false);
        }
        // Paused: the key is not remapped, so it is not a use.
        let mut off = cfg.clone();
        off.enabled = false;
        apply_config(&mut st, off);
        st.on_key(0x14, 0x3A, 0, 0, true);
        st.on_key(0x14, 0x3A, 0, 0, false);
        let mut got = Vec::new();
        st.uses.drain(|id| got.push(id));
        assert_eq!(got, vec![31, 31, 31]);
    }

    fn chord(t: &str) -> Option<Chord> {
        crate::keys::parse_chord(t).ok()
    }

    #[test]
    fn holding_the_stop_or_the_on_off_shortcut_acts_once() {
        let cfg = HookConfig {
            enabled: true,
            hotkeys_on: true,
            panic: chord("Ctrl+Alt+Escape"),
            toggle: chord("Ctrl+F9"),
            pause_stops: true,
            ..Default::default()
        };
        let (mut st, _rx, _) = state(cfg);
        st.on_key(0xA2, 0x1D, 0, 0, true);
        let mut toggles = 0;
        for _ in 0..5 {
            let act = st.on_key(0x78, 0x43, 0, 0, true);
            assert!(act.suppress);
            toggles += act.msgs.iter().filter(|m| **m == HookMsg::Toggle).count();
        }
        assert_eq!(toggles, 1);
        assert!(st.on_key(0x78, 0x43, 0, 0, false).suppress);
        st.on_key(0xA2, 0x1D, 0, 0, false);
        // Nothing stays behind that would eat the next F9.
        assert!(!st.on_key(0x78, 0x43, 0, 0, true).suppress);
        assert!(!st.on_key(0x78, 0x43, 0, 0, false).suppress);
        let stops = (0..5).filter(|_| st.on_key(0x13, 0x45, 0, 0, true).stop.is_some()).count();
        assert_eq!(stops, 1);
    }

    #[test]
    fn keys_let_go_on_the_lock_screen_are_forgotten() {
        let cfg = HookConfig {
            enabled: true,
            hotkeys_on: true,
            bindings: vec![Binding::new(5, vec![chord("F6").unwrap()], crate::keys::PressKind::Press, false, Default::default())],
            ..Default::default()
        };
        let (mut st, _rx, _) = state(cfg);
        // Win+L: the lock screen gets the releases.
        st.on_key(0x5B, 0x5B, 0, 0, true);
        st.on_key(0x4C, 0x26, 0, 0, true);
        assert_eq!(st.mods(), MOD_WIN);
        st.forget_held(&mut Act::default());
        assert_eq!(st.mods(), 0);
        assert_eq!(st.on_key(0x75, 0x40, 0, 0, true).msgs, vec![HookMsg::Fire(5)]);
    }

    #[test]
    fn the_stop_key_lets_go_of_a_remapped_modifier() {
        let cfg = HookConfig {
            enabled: true,
            remaps_on: true,
            hotkeys_on: true,
            pause_stops: true,
            remaps: vec![Remap {
                id: 1,
                from: Key::Vk(0x14).into(),
                to: crate::model::RemapTo::Key(Key::Vk(0xA2)),
                enabled: true,
                scope: Default::default(),
                note: String::new(),
            }],
            ..Default::default()
        };
        let (mut st, _rx, _) = state(cfg);
        st.on_key(0x14, 0x3A, 0, 0, true);
        // The target comes back through the hook.
        st.on_key(0xA2, 0x1D, LLKHF_INJECTED.0, MAGIC_REMAP, true);
        assert_eq!(st.mods(), MOD_CTRL);
        let mut act = Act::default();
        st.panic(&mut act);
        assert!(act.sends.contains(&(Event::up(Key::Vk(0xA2)), MAGIC_SEND)));
        assert_eq!(st.mods(), 0);
        assert_eq!(st.matcher.mods(), 0);
    }

    #[test]
    fn caps_lock_changes_once_per_press_that_reaches_windows() {
        let cfg = HookConfig {
            enabled: true,
            hotkeys_on: true,
            bindings: vec![Binding::new(
                5,
                crate::keys::parse_sequence("CapsLock & J").unwrap(),
                crate::keys::PressKind::Press,
                false,
                Default::default(),
            )],
            ..Default::default()
        };
        let (mut st, _rx, _) = state(cfg);
        // Used as a prefix: held back, no change.
        st.on_key(0x14, 0x3A, 0, 0, true);
        st.on_key(0x14, 0x3A, 0, 0, true);
        st.on_key(0x4A, 0x24, 0, 0, true);
        st.on_key(0x4A, 0x24, 0, 0, false);
        st.on_key(0x14, 0x3A, 0, 0, false);
        assert_eq!(st.keystate[0x14] & 1, 0);
        // Tapped alone: replayed by us, and that press counts.
        st.on_key(0x14, 0x3A, 0, 0, true);
        let act = st.on_key(0x14, 0x3A, 0, 0, false);
        assert_eq!(act.sends.len(), 2);
        st.on_key(0x14, 0x3A, LLKHF_INJECTED.0, MAGIC_SEND, true);
        st.on_key(0x14, 0x3A, LLKHF_INJECTED.0, MAGIC_SEND, false);
        assert_eq!(st.keystate[0x14] & 1, 1);
        // Without hotkeys: auto-repeat does not flicker it.
        apply_config(&mut st, HookConfig { enabled: true, ..Default::default() });
        for _ in 0..4 {
            st.on_key(0x14, 0x3A, 0, 0, true);
        }
        st.on_key(0x14, 0x3A, 0, 0, false);
        assert_eq!(st.keystate[0x14] & 1, 0);
    }
}
