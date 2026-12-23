//! Everything a macro does to the PC goes through [`Backend`]: the real one
//! (`win::RealBackend`) uses Windows, the fake one (`fake::FakeBackend`)
//! records what would have happened, for tests, the self-test and the demo.

use crate::matcher::Event;
use crate::model::{Snap, Sound, SystemAction, WindowOp};
use crate::template::FieldSpec;
use jiff::civil::DateTime as NaiveDateTime;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// A top-level window.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WinInfo {
    pub id: isize,
    pub title: String,
    pub exe: String,
    pub rect: Rect,
}

/// A picture as 0xRRGGBB pixels, row by row.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Bitmap {
    pub fn new(w: usize, h: usize, fill: u32) -> Bitmap {
        Bitmap {
            w,
            h,
            px: vec![fill; w * h],
        }
    }

    pub fn get(&self, x: usize, y: usize) -> u32 {
        self.px[y * self.w + x]
    }

    pub fn set(&mut self, x: usize, y: usize, c: u32) {
        self.px[y * self.w + x] = c;
    }

    /// Reads a PNG or BMP file.
    pub fn load(path: &str) -> Result<Bitmap, String> {
        let img = image::open(path).map_err(|e| format!("Cannot read the picture {path}: {e}"))?;
        let rgb = img.into_rgb8();
        let (w, h) = rgb.dimensions();
        let px = rgb
            .pixels()
            .map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32)
            .collect();
        Ok(Bitmap {
            w: w as usize,
            h: h as usize,
            px,
        })
    }
}

/// Parses "#RRGGBB" or "RRGGBB" (also "0xRRGGBB").
pub fn parse_color(text: &str) -> Option<u32> {
    let t = text.trim();
    let t = t
        .strip_prefix('#')
        .or_else(|| t.strip_prefix("0x"))
        .unwrap_or(t);
    if t.len() != 6 {
        return None;
    }
    u32::from_str_radix(t, 16).ok()
}

pub fn format_color(c: u32) -> String {
    format!("#{:06X}", c & 0xFF_FFFF)
}

/// Whether every channel of two colours differs by at most `tolerance`.
pub fn color_close(a: u32, b: u32, tolerance: u8) -> bool {
    let t = tolerance as i32;
    let d = |shift: u32| (((a >> shift) & 0xFF) as i32 - ((b >> shift) & 0xFF) as i32).abs();
    d(16) <= t && d(8) <= t && d(0) <= t
}

/// Finds `needle` in `hay`; returns the top-left corner of the first match.
/// Each pixel may differ by `tolerance` per channel.
pub fn find_image(hay: &Bitmap, needle: &Bitmap, tolerance: u8) -> Option<(usize, usize)> {
    if needle.w == 0 || needle.h == 0 || needle.w > hay.w || needle.h > hay.h {
        return None;
    }
    let first = needle.get(0, 0);
    // A few pixels spread over the picture, checked before the full comparison.
    let probes = [
        (needle.w / 2, needle.h / 2),
        (needle.w - 1, needle.h - 1),
        (needle.w - 1, 0),
        (0, needle.h - 1),
    ];
    for y in 0..=hay.h - needle.h {
        'next: for x in 0..=hay.w - needle.w {
            if !color_close(hay.get(x, y), first, tolerance) {
                continue;
            }
            for &(px, py) in &probes {
                if !color_close(hay.get(x + px, y + py), needle.get(px, py), tolerance) {
                    continue 'next;
                }
            }
            for ny in 0..needle.h {
                let hrow = &hay.px[(y + ny) * hay.w + x..(y + ny) * hay.w + x + needle.w];
                let nrow = &needle.px[ny * needle.w..(ny + 1) * needle.w];
                if hrow
                    .iter()
                    .zip(nrow)
                    .any(|(a, b)| !color_close(*a, *b, tolerance))
                {
                    continue 'next;
                }
            }
            return Some((x, y));
        }
    }
    None
}

/// The rectangle a window takes when snapped inside a monitor's work area.
pub fn snap_rect(area: Rect, snap: Snap) -> Rect {
    let (x, y, w, h) = (area.x, area.y, area.w, area.h);
    let (hw, hh) = (w / 2, h / 2);
    match snap {
        Snap::Left => Rect::new(x, y, hw, h),
        Snap::Right => Rect::new(x + hw, y, w - hw, h),
        Snap::Top => Rect::new(x, y, w, hh),
        Snap::Bottom => Rect::new(x, y + hh, w, h - hh),
        Snap::TopLeft => Rect::new(x, y, hw, hh),
        Snap::TopRight => Rect::new(x + hw, y, w - hw, hh),
        Snap::BottomLeft => Rect::new(x, y + hh, hw, h - hh),
        Snap::BottomRight => Rect::new(x + hw, y + hh, w - hw, h - hh),
        Snap::Center => {
            let (cw, ch) = (w * 2 / 3, h * 2 / 3);
            Rect::new(x + (w - cw) / 2, y + (h - ch) / 2, cw, ch)
        }
        Snap::Maximize => area,
    }
}

/// What was on the clipboard (text, pictures, files...), to put it back.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct ClipSave(pub Vec<(u32, Vec<u8>)>);

pub trait Backend: Send + Sync {
    /// Presses / releases keys, mouse buttons and wheel notches, in order.
    fn send(&self, events: &[Event]) -> Result<(), String>;
    /// Types text character by character (any language; `\n` is Enter, `\t` Tab).
    fn type_text(&self, text: &str) -> Result<(), String>;
    /// Ctrl / Alt / Shift / Win as they are physically held now.
    fn modifiers_down(&self) -> u8;
    /// Sends key-ups for modifiers that are down.
    fn release_modifiers(&self);
    fn mouse_move(&self, x: i32, y: i32) -> Result<(), String>;
    fn cursor(&self) -> (i32, i32);

    fn clipboard_text(&self) -> Option<String>;
    fn set_clipboard_text(&self, text: &str) -> Result<(), String>;
    fn clear_clipboard(&self) -> Result<(), String>;
    /// Everything on the clipboard, for [`Backend::clipboard_restore`].
    fn clipboard_save(&self) -> ClipSave;
    /// Puts it back, without adding it to the clipboard history again.
    fn clipboard_restore(&self, saved: &ClipSave) -> Result<(), String>;
    /// Text that is on the clipboard only to be pasted at once: kept out of
    /// the clipboard history and clipboard managers.
    fn set_clipboard_passing(&self, text: &str) -> Result<(), String>;
    /// Changes whenever the clipboard changes.
    fn clipboard_seq(&self) -> u32;

    /// Opens a program, file, folder or web address.
    fn open(&self, target: &str, args: &str) -> Result<(), String>;
    /// Runs a command line (through cmd.exe). Returns what it printed when waiting.
    fn run(&self, command: &str, visible: bool, wait: bool, cancel: &AtomicBool) -> Result<String, String>;

    /// Visible top-level windows, front to back.
    fn windows(&self) -> Vec<WinInfo>;
    fn active_window(&self) -> Option<WinInfo>;
    fn window_op(&self, id: isize, op: &WindowOp) -> Result<(), String>;
    /// The work area of the monitor a window is on.
    fn work_area(&self, id: isize) -> Rect;

    /// The colour of a screen pixel (0xRRGGBB).
    fn pixel(&self, x: i32, y: i32) -> Option<u32>;
    /// The whole screen (all monitors) and where it starts.
    fn capture(&self) -> Option<(Rect, Bitmap)>;
    fn load_image(&self, path: &str) -> Result<Bitmap, String>;

    fn notify(&self, title: &str, text: &str);
    fn message(&self, title: &str, text: &str);
    /// Asks for values; `None` when the user cancels.
    fn ask(&self, title: &str, fields: &[FieldSpec]) -> Option<Vec<String>>;
    fn confirm(&self, title: &str, text: &str) -> bool;
    fn play_sound(&self, sound: &Sound);
    fn system(&self, action: SystemAction) -> Result<(), String>;
    fn file_exists(&self, path: &str) -> bool;

    fn now(&self) -> NaiveDateTime;
    /// Sleeps (the fake backend only moves its clock).
    fn sleep(&self, ms: u64);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("#FF8000"), Some(0xFF8000));
        assert_eq!(parse_color("0x00ff00"), Some(0x00FF00));
        assert_eq!(parse_color("12345"), None);
        assert_eq!(format_color(0xAB12CD), "#AB12CD");
        assert!(color_close(0x101010, 0x141414, 4));
        assert!(!color_close(0x101010, 0x151010, 4));
    }

    #[test]
    fn image_search() {
        let mut hay = Bitmap::new(60, 40, 0x202020);
        let mut needle = Bitmap::new(5, 4, 0);
        for y in 0..4 {
            for x in 0..5 {
                let c = 0x400000 + (x as u32) * 0x10 + (y as u32) * 0x1000;
                needle.set(x, y, c);
                hay.set(31 + x, 17 + y, c + 0x020202);
            }
        }
        assert_eq!(find_image(&hay, &needle, 4), Some((31, 17)));
        assert_eq!(find_image(&hay, &needle, 0), None);
        assert_eq!(find_image(&needle, &hay, 50), None);
        assert_eq!(find_image(&hay, &Bitmap::default(), 0), None);
    }

    #[test]
    fn snapping() {
        let area = Rect::new(0, 0, 1920, 1040);
        assert_eq!(snap_rect(area, Snap::Left), Rect::new(0, 0, 960, 1040));
        assert_eq!(snap_rect(area, Snap::BottomRight), Rect::new(960, 520, 960, 520));
        assert_eq!(snap_rect(area, Snap::Center), Rect::new(320, 173, 1280, 693));
        assert_eq!(snap_rect(area, Snap::Maximize), area);
        let second = Rect::new(1920, 0, 1280, 1000);
        assert_eq!(snap_rect(second, Snap::Right), Rect::new(2560, 0, 640, 1000));
        assert!(area.contains(0, 0) && !area.contains(1920, 0));
    }
}
