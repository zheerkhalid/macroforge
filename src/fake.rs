//! A pretend PC for tests, the self-test and the demo: it records every
//! input event and keeps a small text box that typing, Backspace, arrow
//! keys and Ctrl+V act on, plus windows, a clipboard, a screen and a clock.
//! Nothing here touches the real system.

use crate::backend::{snap_rect, Backend, Bitmap, Rect, WinInfo};
use crate::keys::{key_name, modifier_of_vk, Key, MOD_CTRL};
use crate::matcher::Event;
use crate::model::{Sound, SystemAction, WindowOp};
use crate::template::FieldSpec;
use jiff::civil::{date, DateTime as NaiveDateTime};
use jiff::SignedDuration;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

pub struct FakeState {
    /// Everything that happened, one line each ("type:Hello", "down:Ctrl", "open:notepad.exe").
    pub log: Vec<String>,
    pub clipboard: Option<String>,
    /// Other things on the clipboard (a picture, files): format and data.
    pub clip_other: Vec<(u32, Vec<u8>)>,
    pub clip_seq: u32,
    /// Front to back.
    pub windows: Vec<WinInfo>,
    pub cursor: (i32, i32),
    pub screen: Bitmap,
    pub images: HashMap<String, Bitmap>,
    /// Answers for `ask`, in order; `None` cancels.
    pub answers: VecDeque<Option<Vec<String>>>,
    pub confirm: bool,
    pub files: HashSet<String>,
    pub now: NaiveDateTime,
    /// The text box of the window in front.
    pub text: Vec<char>,
    pub caret: usize,
    pub held: HashSet<Key>,
    pub outputs: HashMap<String, String>,
    pub next_window: isize,
}

pub struct FakeBackend {
    pub st: Mutex<FakeState>,
}

impl Default for FakeBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeBackend {
    pub fn new() -> FakeBackend {
        FakeBackend {
            st: Mutex::new(FakeState {
                log: Vec::new(),
                clipboard: None,
                clip_other: Vec::new(),
                clip_seq: 1,
                windows: vec![WinInfo {
                    id: 1,
                    title: "Untitled - Notepad".into(),
                    exe: "notepad.exe".into(),
                    rect: Rect::new(100, 100, 800, 600),
                }],
                cursor: (500, 400),
                screen: Bitmap::new(320, 200, 0x1E1E1E),
                images: HashMap::new(),
                answers: VecDeque::new(),
                confirm: true,
                files: HashSet::new(),
                now: date(2026, 12, 5).at(9, 30, 0, 0),
                text: Vec::new(),
                caret: 0,
                held: HashSet::new(),
                outputs: HashMap::new(),
                next_window: 100,
            }),
        }
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    pub fn text(&self) -> String {
        self.state().text.iter().collect()
    }

    pub fn set_text(&self, text: &str) {
        let mut s = self.state();
        s.text = text.chars().collect();
        s.caret = s.text.len();
    }

    pub fn caret(&self) -> usize {
        self.state().caret
    }

    pub fn add_window(&self, title: &str, exe: &str) -> isize {
        let mut s = self.state();
        s.next_window += 1;
        let id = s.next_window;
        s.windows.insert(
            0,
            WinInfo {
                id,
                title: title.into(),
                exe: exe.into(),
                rect: Rect::new(50, 50, 640, 480),
            },
        );
        id
    }
}

impl FakeState {
    fn insert(&mut self, s: &str) {
        for c in s.chars() {
            let c = if c == '\r' { '\n' } else { c };
            self.text.insert(self.caret, c);
            self.caret += 1;
        }
    }

    fn mods(&self) -> u8 {
        self.held
            .iter()
            .filter_map(|k| k.vk())
            .fold(0, |m, v| m | modifier_of_vk(v))
    }

    fn key_down(&mut self, key: Key) {
        let ctrl = self.mods() & MOD_CTRL != 0;
        match key {
            Key::Vk(0x08) => {
                if self.caret > 0 {
                    self.caret -= 1;
                    self.text.remove(self.caret);
                }
            }
            Key::Vk(0x25) => self.caret = self.caret.saturating_sub(1),
            Key::Vk(0x27) => self.caret = (self.caret + 1).min(self.text.len()),
            Key::Vk(0x24) => self.caret = 0,
            Key::Vk(0x23) => self.caret = self.text.len(),
            Key::Vk(0x0D) => self.insert("\n"),
            Key::Vk(0x09) => self.insert("\t"),
            Key::Vk(0x56) if ctrl => {
                if let Some(c) = self.clipboard.clone() {
                    self.insert(&c);
                }
            }
            Key::Vk(0x43) if ctrl => {
                // Copy: the whole text stands in for the selection.
                self.clipboard = Some(self.text.iter().collect());
                self.clip_seq += 1;
            }
            Key::Vk(0x41) if ctrl => self.caret = self.text.len(),
            Key::Vk(v) if (0x41..=0x5A).contains(&v) || (0x30..=0x39).contains(&v) => {
                if self.mods() == 0 {
                    self.insert(&(v as u8 as char).to_lowercase().to_string());
                }
            }
            Key::Vk(0x20) => self.insert(" "),
            _ => {}
        }
    }
}

impl Backend for FakeBackend {
    fn send(&self, events: &[Event]) -> Result<(), String> {
        let mut s = self.state();
        for ev in events {
            let name = key_name(ev.key);
            if ev.key.is_wheel() {
                s.log.push(format!("wheel:{name}"));
                continue;
            }
            if ev.down {
                s.log.push(format!("down:{name}"));
                s.held.insert(ev.key);
                s.key_down(ev.key);
            } else {
                s.log.push(format!("up:{name}"));
                s.held.remove(&ev.key);
            }
        }
        Ok(())
    }

    fn type_text(&self, text: &str) -> Result<(), String> {
        let mut s = self.state();
        s.log.push(format!("type:{text}"));
        s.insert(text);
        Ok(())
    }

    fn modifiers_down(&self) -> u8 {
        self.state().mods()
    }

    fn release_modifiers(&self) {
        let mut s = self.state();
        let mods: Vec<Key> = s.held.iter().copied().filter(|k| k.modifier() != 0).collect();
        for k in mods {
            s.held.remove(&k);
            s.log.push(format!("up:{}", key_name(k)));
        }
    }

    fn mouse_move(&self, x: i32, y: i32) -> Result<(), String> {
        let mut s = self.state();
        s.cursor = (x, y);
        s.log.push(format!("move:{x},{y}"));
        Ok(())
    }

    fn cursor(&self) -> (i32, i32) {
        self.state().cursor
    }

    fn clipboard_text(&self) -> Option<String> {
        self.state().clipboard.clone()
    }

    fn set_clipboard_text(&self, text: &str) -> Result<(), String> {
        let mut s = self.state();
        s.clipboard = Some(text.to_string());
        s.clip_other.clear();
        s.clip_seq += 1;
        s.log.push(format!("clipboard:{text}"));
        Ok(())
    }

    fn clear_clipboard(&self) -> Result<(), String> {
        let mut s = self.state();
        s.clipboard = None;
        s.clip_seq += 1;
        s.log.push("clipboard-clear".into());
        Ok(())
    }

    fn clipboard_save(&self) -> crate::backend::ClipSave {
        let s = self.state();
        let text = s.clipboard.iter().map(|t| (13u32, t.clone().into_bytes()));
        crate::backend::ClipSave(text.chain(s.clip_other.clone()).collect())
    }

    fn clipboard_restore(&self, saved: &crate::backend::ClipSave) -> Result<(), String> {
        let mut s = self.state();
        s.clipboard = None;
        s.clip_other.clear();
        for (f, d) in &saved.0 {
            if *f == 13 {
                s.clipboard = Some(String::from_utf8_lossy(d).into_owned());
            } else {
                s.clip_other.push((*f, d.clone()));
            }
        }
        s.clip_seq += 1;
        s.log.push("clipboard-restore".into());
        Ok(())
    }

    fn set_clipboard_passing(&self, text: &str) -> Result<(), String> {
        self.set_clipboard_text(text)
    }

    fn clipboard_seq(&self) -> u32 {
        self.state().clip_seq
    }

    fn open(&self, target: &str, args: &str) -> Result<(), String> {
        let mut s = self.state();
        if args.is_empty() {
            s.log.push(format!("open:{target}"));
        } else {
            s.log.push(format!("open:{target} {args}"));
        }
        Ok(())
    }

    fn run(&self, command: &str, visible: bool, wait: bool, _cancel: &AtomicBool) -> Result<String, String> {
        let mut s = self.state();
        s.log.push(format!(
            "run:{command}{}{}",
            if visible { " [visible]" } else { "" },
            if wait { " [wait]" } else { "" }
        ));
        Ok(s.outputs.get(command).cloned().unwrap_or_default())
    }

    fn windows(&self) -> Vec<WinInfo> {
        self.state().windows.clone()
    }

    fn active_window(&self) -> Option<WinInfo> {
        self.state().windows.first().cloned()
    }

    fn window_op(&self, id: isize, op: &WindowOp) -> Result<(), String> {
        let mut s = self.state();
        let Some(pos) = s.windows.iter().position(|w| w.id == id) else {
            return Err("That window is gone.".into());
        };
        match op {
            WindowOp::Activate => {
                let w = s.windows.remove(pos);
                s.windows.insert(0, w);
            }
            WindowOp::Close => {
                s.windows.remove(pos);
            }
            WindowOp::Move {
                x,
                y,
                width,
                height,
            } => s.windows[pos].rect = Rect::new(*x, *y, *width, *height),
            WindowOp::Snap { to } => {
                let r = snap_rect(Rect::new(0, 0, 1920, 1040), *to);
                s.windows[pos].rect = r;
            }
            _ => {}
        }
        let title = s.windows.get(pos).map(|w| w.title.clone()).unwrap_or_default();
        s.log.push(format!("window:{}:{title}", op.label()));
        Ok(())
    }

    fn work_area(&self, _id: isize) -> Rect {
        Rect::new(0, 0, 1920, 1040)
    }

    fn pixel(&self, x: i32, y: i32) -> Option<u32> {
        let s = self.state();
        (x >= 0 && y >= 0 && (x as usize) < s.screen.w && (y as usize) < s.screen.h)
            .then(|| s.screen.get(x as usize, y as usize))
    }

    fn capture(&self) -> Option<(Rect, Bitmap)> {
        let s = self.state();
        Some((
            Rect::new(0, 0, s.screen.w as i32, s.screen.h as i32),
            s.screen.clone(),
        ))
    }

    fn load_image(&self, path: &str) -> Result<Bitmap, String> {
        self.state()
            .images
            .get(path)
            .cloned()
            .ok_or_else(|| format!("Cannot read the picture {path}"))
    }

    fn notify(&self, title: &str, text: &str) {
        self.state().log.push(format!("notify:{title}|{text}"));
    }

    fn message(&self, title: &str, text: &str) {
        self.state().log.push(format!("message:{title}|{text}"));
    }

    fn ask(&self, title: &str, fields: &[FieldSpec]) -> Option<Vec<String>> {
        let mut s = self.state();
        s.log.push(format!("ask:{title}"));
        match s.answers.pop_front() {
            Some(a) => a,
            None => Some(fields.iter().map(|f| f.default.clone()).collect()),
        }
    }

    fn confirm(&self, title: &str, _text: &str) -> bool {
        let mut s = self.state();
        s.log.push(format!("confirm:{title}"));
        s.confirm
    }

    fn play_sound(&self, sound: &Sound) {
        self.state().log.push(format!("sound:{sound:?}"));
    }

    fn system(&self, action: SystemAction) -> Result<(), String> {
        self.state().log.push(format!("system:{action:?}"));
        Ok(())
    }

    fn file_exists(&self, path: &str) -> bool {
        self.state().files.contains(path)
    }

    fn now(&self) -> NaiveDateTime {
        self.state().now
    }

    fn sleep(&self, ms: u64) {
        let mut s = self.state();
        s.now += SignedDuration::from_millis(ms as i64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_box_follows_typing_and_keys() {
        let b = FakeBackend::new();
        b.type_text("hello").unwrap();
        b.send(&[Event::down(Key::Vk(0x08)), Event::up(Key::Vk(0x08))]).unwrap();
        b.send(&[Event::down(Key::Vk(0x25)), Event::up(Key::Vk(0x25))]).unwrap();
        b.type_text("X").unwrap();
        assert_eq!(b.text(), "helXl");
        b.set_clipboard_text("!").unwrap();
        b.send(&[
            Event::down(Key::Vk(0xA2)),
            Event::down(Key::Vk(0x56)),
            Event::up(Key::Vk(0x56)),
            Event::up(Key::Vk(0xA2)),
        ])
        .unwrap();
        assert_eq!(b.text(), "helX!l");
        let before = b.now();
        b.sleep(1500);
        assert_eq!(b.now().duration_since(before).as_millis(), 1500);
    }
}
