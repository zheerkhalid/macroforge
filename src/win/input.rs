//! Sending keys, mouse buttons, the wheel and text with `SendInput`.
//!
//! Everything MacroForge sends carries a tag in `dwExtraInfo` so that its
//! own hook can tell it apart from what the user types: text MacroForge
//! types never triggers snippets or hotkeys, and remapped keys are not
//! remapped again.

use crate::keys::{is_extended, Key, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use crate::matcher::Event;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

/// Input typed or pressed by a macro, a snippet or a replayed key.
pub const MAGIC_SEND: usize = 0x4D46_5345;
/// Keys produced by a remap: hotkeys and snippets still see them.
pub const MAGIC_REMAP: usize = 0x4D46_524D;

/// An unassigned key code, pressed so that releasing Win or Alt does not
/// open the Start menu or the menu bar.
pub const MASK_VK: u16 = crate::remap::MASK_VK;

fn key_input(vk: u16, up: bool, tag: usize) -> INPUT {
    let vk = match vk {
        0x10 => 0xA0,
        0x11 => 0xA2,
        0x12 => 0xA4,
        v => v,
    };
    // SAFETY: a pure lookup.
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC_EX) };
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if is_extended(vk) || scan & 0xE000 == 0xE000 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: (scan & 0xFF) as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag,
            },
        },
    }
}

fn unicode_input(unit: u16, up: bool, tag: usize) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag,
            },
        },
    }
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: i32, tag: usize) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag,
            },
        },
    }
}

fn event_input(ev: Event, tag: usize) -> INPUT {
    let up = !ev.down;
    match ev.key {
        Key::Vk(vk) => key_input(vk, up, tag),
        Key::MouseLeft => mouse_input(if up { MOUSEEVENTF_LEFTUP } else { MOUSEEVENTF_LEFTDOWN }, 0, tag),
        Key::MouseRight => mouse_input(if up { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_RIGHTDOWN }, 0, tag),
        Key::MouseMiddle => mouse_input(if up { MOUSEEVENTF_MIDDLEUP } else { MOUSEEVENTF_MIDDLEDOWN }, 0, tag),
        Key::MouseX1 => mouse_input(if up { MOUSEEVENTF_XUP } else { MOUSEEVENTF_XDOWN }, 1, tag),
        Key::MouseX2 => mouse_input(if up { MOUSEEVENTF_XUP } else { MOUSEEVENTF_XDOWN }, 2, tag),
        Key::WheelUp => mouse_input(MOUSEEVENTF_WHEEL, 120, tag),
        Key::WheelDown => mouse_input(MOUSEEVENTF_WHEEL, -120, tag),
        Key::WheelRight => mouse_input(MOUSEEVENTF_HWHEEL, 120, tag),
        Key::WheelLeft => mouse_input(MOUSEEVENTF_HWHEEL, -120, tag),
    }
}

fn send_inputs(inputs: &[INPUT]) -> Result<(), String> {
    if inputs.is_empty() {
        return Ok(());
    }
    // SAFETY: the inputs are fully initialised and outlive the call.
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err("Windows refused the input (another program, or a window running as administrator, is blocking it).".into())
    }
}

/// Presses and releases keys, buttons and wheel notches, in order. Wheel
/// events are sent one by one with a short pause, like a real wheel.
pub fn send_events(events: &[Event], tag: usize) -> Result<(), String> {
    let mut batch: Vec<INPUT> = Vec::new();
    for ev in events {
        if ev.key.is_wheel() {
            send_inputs(&batch)?;
            batch.clear();
            send_inputs(&[event_input(*ev, tag)])?;
            std::thread::sleep(std::time::Duration::from_millis(8));
        } else {
            batch.push(event_input(*ev, tag));
        }
    }
    send_inputs(&batch)
}

/// The inputs that type `text`: Enter for line breaks, Tab for tabs, and
/// every other character as a Unicode key (so it works in any keyboard
/// layout, Kurdish and Arabic included; characters beyond the basic plane
/// are sent as two halves of a surrogate pair).
pub fn text_inputs(text: &str, tag: usize) -> Vec<INPUT> {
    let mut out = Vec::with_capacity(text.len() * 2);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push(key_input(0x0D, false, tag));
                    out.push(key_input(0x0D, true, tag));
                }
            }
            '\n' => {
                out.push(key_input(0x0D, false, tag));
                out.push(key_input(0x0D, true, tag));
            }
            '\t' => {
                out.push(key_input(0x09, false, tag));
                out.push(key_input(0x09, true, tag));
            }
            c => {
                let mut buf = [0u16; 2];
                let units = c.encode_utf16(&mut buf);
                for u in units.iter() {
                    out.push(unicode_input(*u, false, tag));
                }
                for u in units.iter() {
                    out.push(unicode_input(*u, true, tag));
                }
            }
        }
    }
    out
}

/// Types text in small batches so that slow apps keep up.
pub fn type_text(text: &str, tag: usize) -> Result<(), String> {
    let inputs = text_inputs(text, tag);
    for (i, chunk) in inputs.chunks(80).enumerate() {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        send_inputs(chunk)?;
    }
    Ok(())
}

pub fn is_down(vk: u16) -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// Ctrl / Alt / Shift / Win as physically held now.
pub fn modifiers_down() -> u8 {
    let mut m = 0;
    if is_down(0x11) {
        m |= MOD_CTRL;
    }
    if is_down(0x12) {
        m |= MOD_ALT;
    }
    if is_down(0x10) {
        m |= MOD_SHIFT;
    }
    if is_down(0x5B) || is_down(0x5C) {
        m |= MOD_WIN;
    }
    m
}

/// Sends key-ups for every modifier that is down.
pub fn release_modifiers() {
    let down: Vec<u16> = [0xA0u16, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0x5B, 0x5C]
        .into_iter()
        .filter(|v| is_down(*v))
        .collect();
    if down.is_empty() {
        return;
    }
    let mut evs = Vec::new();
    if down.iter().any(|v| matches!(v, 0xA4 | 0xA5 | 0x5B | 0x5C)) {
        evs.push(Event::down(Key::Vk(MASK_VK)));
        evs.push(Event::up(Key::Vk(MASK_VK)));
    }
    for v in down {
        evs.push(Event::up(Key::Vk(v)));
    }
    let _ = send_events(&evs, MAGIC_SEND);
}

/// Presses the masking key (see [`MASK_VK`]).
pub fn mask() {
    let _ = send_events(
        &[Event::down(Key::Vk(MASK_VK)), Event::up(Key::Vk(MASK_VK))],
        MAGIC_SEND,
    );
}

pub fn move_mouse(x: i32, y: i32) -> Result<(), String> {
    // SAFETY: a plain call.
    unsafe { SetCursorPos(x, y) }.map_err(|e| format!("Cannot move the pointer: {e}"))
}

pub fn cursor() -> (i32, i32) {
    let mut p = windows::Win32::Foundation::POINT::default();
    // SAFETY: writes into a local.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_unicode_keys_enter_and_tab() {
        // SAFETY: reading the union fields that were just written.
        let units = |i: &INPUT| unsafe { (i.Anonymous.ki.wVk.0, i.Anonymous.ki.wScan, i.Anonymous.ki.dwFlags) };
        let v = text_inputs("سڵ\n\t😀", MAGIC_SEND);
        // 2 letters x 2 + Enter x 2 + Tab x 2 + emoji (2 halves) x 2.
        assert_eq!(v.len(), 4 + 2 + 2 + 4);
        let (vk, scan, flags) = units(&v[0]);
        assert_eq!(vk, 0);
        assert_eq!(scan, 'س' as u16);
        assert!(flags.contains(KEYEVENTF_UNICODE));
        assert!(!flags.contains(KEYEVENTF_KEYUP));
        assert!(units(&v[1]).2.contains(KEYEVENTF_UNICODE));
        assert_eq!(units(&v[4]).0, 0x0D);
        assert_eq!(units(&v[6]).0, 0x09);
        // The emoji as a surrogate pair: high, low down, then high, low up.
        assert_eq!(units(&v[8]).1, 0xD83D);
        assert_eq!(units(&v[9]).1, 0xDE00);
        assert!(units(&v[10]).2.contains(KEYEVENTF_KEYUP));
        // Every input carries the tag.
        // SAFETY: as above.
        assert!(v.iter().all(|i| unsafe { i.Anonymous.ki.dwExtraInfo } == MAGIC_SEND));
        // "\r\n" is one Enter.
        assert_eq!(text_inputs("a\r\nb", 0).len(), 6);
    }

    #[test]
    fn keys_get_scan_codes_and_extended_flags() {
        // SAFETY: reading the union fields that were just written.
        let i = event_input(Event::down(Key::Vk(0x25)), MAGIC_REMAP);
        let ki = unsafe { i.Anonymous.ki };
        assert!(ki.dwFlags.contains(KEYEVENTF_EXTENDEDKEY));
        assert_eq!(ki.dwExtraInfo, MAGIC_REMAP);
        let i = event_input(Event::up(Key::Vk(0x11)), 0);
        let ki = unsafe { i.Anonymous.ki };
        assert_eq!(ki.wVk.0, 0xA2, "generic Ctrl is sent as left Ctrl");
        assert!(ki.dwFlags.contains(KEYEVENTF_KEYUP));
        let w = event_input(Event::down(Key::WheelDown), 0);
        let mi = unsafe { w.Anonymous.mi };
        assert_eq!(mi.mouseData as i32, -120);
        assert!(mi.dwFlags.contains(MOUSEEVENTF_WHEEL));
    }
}
