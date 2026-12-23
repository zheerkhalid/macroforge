//! Keys, chords and hotkeys as text ("Ctrl+Alt+K", "CapsLock & J",
//! "Ctrl+K, Ctrl+C", "Ctrl+WheelUp") and back.
//!
//! Keyboard keys are Windows virtual-key codes; mouse buttons and the wheel
//! are keys of their own so that they can be used in hotkeys.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const MOD_CTRL: u8 = 1;
pub const MOD_ALT: u8 = 2;
pub const MOD_SHIFT: u8 = 4;
pub const MOD_WIN: u8 = 8;

/// A key on the keyboard (virtual-key code) or a mouse button / wheel direction.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Key {
    Vk(u16),
    MouseLeft,
    MouseRight,
    MouseMiddle,
    MouseX1,
    MouseX2,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

impl Serialize for Key {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&key_name(*self))
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        parse_key(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown key \"{s}\"")))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&key_name(*self))
    }
}

impl Key {
    pub fn is_mouse(self) -> bool {
        !matches!(self, Key::Vk(_))
    }

    pub fn is_wheel(self) -> bool {
        matches!(
            self,
            Key::WheelUp | Key::WheelDown | Key::WheelLeft | Key::WheelRight
        )
    }

    pub fn vk(self) -> Option<u16> {
        match self {
            Key::Vk(v) => Some(v),
            _ => None,
        }
    }

    /// The modifier flag this key stands for, if it is Ctrl, Alt, Shift or Win.
    pub fn modifier(self) -> u8 {
        match self {
            Key::Vk(v) => modifier_of_vk(v),
            _ => 0,
        }
    }
}

/// The modifier flag of a virtual-key code (0 for other keys).
pub fn modifier_of_vk(vk: u16) -> u8 {
    match vk {
        0x11 | 0xA2 | 0xA3 => MOD_CTRL,
        0x12 | 0xA4 | 0xA5 => MOD_ALT,
        0x10 | 0xA0 | 0xA1 => MOD_SHIFT,
        0x5B | 0x5C => MOD_WIN,
        _ => 0,
    }
}

/// Keys whose virtual-key code needs the "extended" flag when sent.
pub fn is_extended(vk: u16) -> bool {
    matches!(
        vk,
        0x21..=0x28 // PageUp, PageDown, End, Home, arrows
            | 0x2C | 0x2D | 0x2E // PrintScreen, Insert, Delete
            | 0x5B | 0x5C | 0x5D // Win keys, Apps
            | 0x6F // Num /
            | 0x90 // NumLock
            | 0xA3 | 0xA5 // right Ctrl, right Alt
            | 0xA6..=0xB7 // browser, volume and media keys
    )
}

/// Named keys: (canonical name, virtual-key code). Order matters for
/// formatting: the first name of a code is the canonical one.
const NAMED: &[(&str, u16)] = &[
    ("Backspace", 0x08),
    ("Tab", 0x09),
    ("Enter", 0x0D),
    ("Shift", 0x10),
    ("Ctrl", 0x11),
    ("Alt", 0x12),
    ("Pause", 0x13),
    ("CapsLock", 0x14),
    ("Escape", 0x1B),
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("PrintScreen", 0x2C),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("LWin", 0x5B),
    ("RWin", 0x5C),
    ("Menu", 0x5D),
    ("Sleep", 0x5F),
    ("NumMultiply", 0x6A),
    ("NumAdd", 0x6B),
    ("NumSubtract", 0x6D),
    ("NumDecimal", 0x6E),
    ("NumDivide", 0x6F),
    ("NumLock", 0x90),
    ("ScrollLock", 0x91),
    ("LShift", 0xA0),
    ("RShift", 0xA1),
    ("LCtrl", 0xA2),
    ("RCtrl", 0xA3),
    ("LAlt", 0xA4),
    ("RAlt", 0xA5),
    ("BrowserBack", 0xA6),
    ("BrowserForward", 0xA7),
    ("BrowserRefresh", 0xA8),
    ("BrowserHome", 0xAC),
    ("VolumeMute", 0xAD),
    ("VolumeDown", 0xAE),
    ("VolumeUp", 0xAF),
    ("MediaNext", 0xB0),
    ("MediaPrev", 0xB1),
    ("MediaStop", 0xB2),
    ("MediaPlayPause", 0xB3),
    ("LaunchMail", 0xB4),
    ("LaunchApp1", 0xB6),
    ("LaunchApp2", 0xB7),
    ("Semicolon", 0xBA),
    ("Plus", 0xBB),
    ("Comma", 0xBC),
    ("Minus", 0xBD),
    ("Period", 0xBE),
    ("Slash", 0xBF),
    ("Backtick", 0xC0),
    ("LBracket", 0xDB),
    ("Backslash", 0xDC),
    ("RBracket", 0xDD),
    ("Quote", 0xDE),
    ("IntlBackslash", 0xE2),
];

const MOUSE: &[(&str, Key)] = &[
    ("MouseLeft", Key::MouseLeft),
    ("MouseRight", Key::MouseRight),
    ("MouseMiddle", Key::MouseMiddle),
    ("MouseX1", Key::MouseX1),
    ("MouseX2", Key::MouseX2),
    ("WheelUp", Key::WheelUp),
    ("WheelDown", Key::WheelDown),
    ("WheelLeft", Key::WheelLeft),
    ("WheelRight", Key::WheelRight),
];

/// Other spellings accepted when parsing (lower case, no spaces).
const ALIASES: &[(&str, &str)] = &[
    ("control", "Ctrl"),
    ("ctl", "Ctrl"),
    ("win", "LWin"),
    ("windows", "LWin"),
    ("lwindows", "LWin"),
    ("esc", "Escape"),
    ("return", "Enter"),
    ("bs", "Backspace"),
    ("back", "Backspace"),
    ("del", "Delete"),
    ("ins", "Insert"),
    ("pgup", "PageUp"),
    ("pgdn", "PageDown"),
    ("pgdown", "PageDown"),
    ("arrowup", "Up"),
    ("arrowdown", "Down"),
    ("arrowleft", "Left"),
    ("arrowright", "Right"),
    ("spacebar", "Space"),
    ("apps", "Menu"),
    ("appskey", "Menu"),
    ("contextmenu", "Menu"),
    ("prtsc", "PrintScreen"),
    ("printscr", "PrintScreen"),
    ("break", "Pause"),
    ("capslk", "CapsLock"),
    ("caps", "CapsLock"),
    ("scrlk", "ScrollLock"),
    ("mute", "VolumeMute"),
    ("volup", "VolumeUp"),
    ("voldown", "VolumeDown"),
    ("playpause", "MediaPlayPause"),
    ("play", "MediaPlayPause"),
    ("next", "MediaNext"),
    ("prev", "MediaPrev"),
    ("previous", "MediaPrev"),
    ("lbutton", "MouseLeft"),
    ("rbutton", "MouseRight"),
    ("mbutton", "MouseMiddle"),
    ("leftclick", "MouseLeft"),
    ("rightclick", "MouseRight"),
    ("middleclick", "MouseMiddle"),
    ("xbutton1", "MouseX1"),
    ("xbutton2", "MouseX2"),
    ("mouse4", "MouseX1"),
    ("mouse5", "MouseX2"),
    ("back4", "MouseX1"),
    ("=", "Plus"),
    ("equals", "Plus"),
    ("+", "Plus"),
    ("-", "Minus"),
    (",", "Comma"),
    (".", "Period"),
    (";", "Semicolon"),
    ("/", "Slash"),
    ("\\", "Backslash"),
    ("`", "Backtick"),
    ("[", "LBracket"),
    ("]", "RBracket"),
    ("'", "Quote"),
    ("grave", "Backtick"),
];

/// Parses one key name in any accepted spelling ("ctrl", "F5", "Num7", "MouseX1", "VK3A").
pub fn parse_key(text: &str) -> Option<Key> {
    let squeezed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if squeezed.is_empty() {
        return None;
    }
    let lower = squeezed.to_lowercase();
    let word = ALIASES
        .iter()
        .find(|(a, _)| *a == lower)
        .map(|(_, c)| c.to_ascii_lowercase())
        .unwrap_or(lower);
    let w = word.as_str();
    if let Some((_, k)) = MOUSE.iter().find(|(n, _)| n.eq_ignore_ascii_case(w)) {
        return Some(*k);
    }
    let b = w.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphabetic() {
        return Some(Key::Vk(b[0].to_ascii_uppercase() as u16));
    }
    if b.len() == 1 && b[0].is_ascii_digit() {
        return Some(Key::Vk(b[0] as u16));
    }
    if let Some(n) = w.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        if (1..=24).contains(&n) && !w[1..].starts_with('0') {
            return Some(Key::Vk(0x70 + n - 1));
        }
    }
    for prefix in ["numpad", "num"] {
        if let Some(rest) = w.strip_prefix(prefix) {
            if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
                return Some(Key::Vk(0x60 + (rest.as_bytes()[0] - b'0') as u16));
            }
        }
    }
    if let Some(hex) = w.strip_prefix("vk") {
        if let Ok(v) = u16::from_str_radix(hex, 16) {
            if (1..=0xFE).contains(&v) {
                return Some(Key::Vk(v));
            }
        }
    }
    NAMED
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(w))
        .map(|(_, c)| Key::Vk(*c))
}

/// The canonical name of a key.
pub fn key_name(key: Key) -> String {
    match key {
        Key::Vk(vk) => match vk {
            0x41..=0x5A | 0x30..=0x39 => (vk as u8 as char).to_string(),
            0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
            0x60..=0x69 => format!("Num{}", vk - 0x60),
            _ => NAMED
                .iter()
                .find(|(_, c)| *c == vk)
                .map(|(n, _)| n.to_string())
                .unwrap_or_else(|| format!("VK{vk:02X}")),
        },
        other => MOUSE
            .iter()
            .find(|(_, k)| *k == other)
            .map(|(n, _)| n.to_string())
            .unwrap_or_default(),
    }
}

/// Every key with a name, for pickers in the UI.
pub fn all_named_keys() -> Vec<Key> {
    let mut v = Vec::new();
    for c in b'A'..=b'Z' {
        v.push(Key::Vk(c as u16));
    }
    for c in b'0'..=b'9' {
        v.push(Key::Vk(c as u16));
    }
    for f in 0..24 {
        v.push(Key::Vk(0x70 + f));
    }
    for n in 0..10 {
        v.push(Key::Vk(0x60 + n));
    }
    for (_, c) in NAMED {
        v.push(Key::Vk(*c));
    }
    for (_, k) in MOUSE {
        v.push(*k);
    }
    v
}

/// A key pressed together with modifiers, and optionally while another
/// ordinary key ("prefix") is held: `Ctrl+Alt+K`, `CapsLock & J`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Chord {
    pub mods: u8,
    pub prefix: Option<Key>,
    pub key: Key,
}

impl Chord {
    pub const fn new(mods: u8, key: Key) -> Chord {
        Chord {
            mods,
            prefix: None,
            key,
        }
    }
}

fn modifier_word(word: &str) -> Option<u8> {
    match word {
        "ctrl" | "control" | "ctl" => Some(MOD_CTRL),
        "alt" => Some(MOD_ALT),
        "shift" => Some(MOD_SHIFT),
        "win" | "windows" | "super" | "meta" | "cmd" => Some(MOD_WIN),
        _ => None,
    }
}

/// Parses one chord such as "Ctrl+Alt+K", "ctrl + page up", "Ctrl++",
/// "CapsLock & J" or a lone key ("F13", "MouseX1"). A lone modifier
/// ("Shift", "LCtrl") is a key of its own.
pub fn parse_chord(text: &str) -> Result<Chord, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("The shortcut is empty.".into());
    }
    if let Some((left, right)) = t.split_once('&') {
        let prefix = parse_key(left)
            .ok_or_else(|| format!("\"{}\" is not a key MacroForge knows.", left.trim()))?;
        if prefix.modifier() != 0 {
            return Err("Use Ctrl, Alt, Shift or Win with + instead of &.".into());
        }
        let mut chord = parse_chord(right)?;
        if chord.prefix.is_some() {
            return Err("Only one & is allowed.".into());
        }
        if chord.key == prefix {
            return Err("The two keys around & must differ.".into());
        }
        chord.prefix = Some(prefix);
        return Ok(chord);
    }
    let squeezed: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let lower = squeezed.to_lowercase();
    // "Ctrl++" means Ctrl and the plus key.
    let (body, plus_key) = match lower.strip_suffix("++") {
        Some(rest) => (rest.to_string(), true),
        None if lower == "+" => (String::new(), true),
        None => (lower.clone(), false),
    };
    let mut parts: Vec<&str> = if body.is_empty() {
        Vec::new()
    } else {
        body.split('+').collect()
    };
    if plus_key {
        parts.push("plus");
    }
    // A lone modifier name is the key itself.
    if parts.len() == 1 {
        if let Some(k) = parse_key(parts[0]) {
            return Ok(Chord::new(0, k));
        }
    }
    let mut mods = 0u8;
    let mut key: Option<Key> = None;
    for part in parts {
        if part.is_empty() {
            return Err(format!("\"{t}\" has an empty part between the + signs."));
        }
        if let Some(m) = modifier_word(part) {
            if mods & m != 0 {
                return Err(format!("A modifier is repeated in \"{t}\"."));
            }
            mods |= m;
            continue;
        }
        match parse_key(part) {
            Some(k) => {
                if key.is_some() {
                    return Err("Use only one key together with Ctrl, Alt, Shift or Win (or join two keys with &).".into());
                }
                key = Some(k);
            }
            None => return Err(format!("\"{part}\" is not a key MacroForge knows.")),
        }
    }
    match key {
        Some(k) => Ok(Chord::new(mods, k)),
        None => Err("Add a key to the modifiers, for example Ctrl+Alt+K.".into()),
    }
}

/// The canonical text of a chord.
pub fn format_chord(c: &Chord) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (flag, name) in [
        (MOD_CTRL, "Ctrl"),
        (MOD_ALT, "Alt"),
        (MOD_SHIFT, "Shift"),
        (MOD_WIN, "Win"),
    ] {
        if c.mods & flag != 0 {
            parts.push(name.into());
        }
    }
    parts.push(key_name(c.key));
    let main = parts.join("+");
    match c.prefix {
        Some(p) => format!("{} & {main}", key_name(p)),
        None => main,
    }
}

/// How a hotkey is pressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PressKind {
    /// Fires when the key goes down.
    #[default]
    Press,
    /// Fires on the second press within a short time.
    DoubleTap,
    /// Fires when the key has been held this long; a shorter tap types the key as usual.
    Hold { ms: u32 },
}

/// A hotkey: one chord, or a sequence of chords pressed one after another.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Hotkey {
    /// The chords as text, comma-separated: "Ctrl+K, Ctrl+C".
    pub keys: String,
    #[serde(default)]
    pub press: PressKind,
    /// Let the keys through to the app as well.
    #[serde(default)]
    pub pass_through: bool,
}

impl Hotkey {
    pub fn new(keys: &str) -> Hotkey {
        Hotkey {
            keys: keys.to_string(),
            press: PressKind::Press,
            pass_through: false,
        }
    }

    pub fn chords(&self) -> Result<Vec<Chord>, String> {
        parse_sequence(&self.keys)
    }

    /// A short description: "Ctrl+K, Ctrl+C", "Double CapsLock", "Hold F1 (0.5 s)".
    pub fn describe(&self) -> String {
        let keys = normalize_sequence(&self.keys).unwrap_or_else(|_| self.keys.clone());
        match self.press {
            PressKind::Press => keys,
            PressKind::DoubleTap => format!("Double {keys}"),
            PressKind::Hold { ms } => format!("Hold {keys} ({:.1} s)", ms as f32 / 1000.0),
        }
    }
}

/// Splits on commas that separate chords (a lone "," or "Ctrl+," is the comma key).
fn split_sequence(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ',' {
            let trimmed = cur.trim_end();
            // A comma right after "+" or at the start of a part is the key itself.
            if trimmed.is_empty() || trimmed.ends_with('+') {
                cur.push(c);
            } else {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// Parses "Ctrl+K, Ctrl+C" into chords.
pub fn parse_sequence(text: &str) -> Result<Vec<Chord>, String> {
    let parts = split_sequence(text);
    if parts.is_empty() {
        return Err("The shortcut is empty.".into());
    }
    if parts.len() > 4 {
        return Err("A sequence can have at most 4 steps.".into());
    }
    parts.iter().map(|p| parse_chord(p)).collect()
}

pub fn format_sequence(chords: &[Chord]) -> String {
    chords
        .iter()
        .map(format_chord)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn normalize_sequence(text: &str) -> Result<String, String> {
    parse_sequence(text).map(|c| format_sequence(&c))
}

/// One part of a "send keys" text: a chord pressed `times` times, or a key held / released.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SendPart {
    Press { chord: Chord, times: u32 },
    Down(Key),
    Up(Key),
}

/// Parses the keys of a "Send keys" step: "Ctrl+A, Ctrl+C, Tab*3, Enter",
/// "Shift down, Right*5, Shift up".
pub fn parse_send(text: &str) -> Result<Vec<SendPart>, String> {
    let mut out = Vec::new();
    for part in split_sequence(text) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let lower = p.to_lowercase();
        // "Page Down" and "Volume Up" are keys, not "hold Page".
        let whole = parse_chord(p).ok().filter(|c| c.prefix.is_none());
        if let Some(chord) = whole {
            out.push(SendPart::Press { chord, times: 1 });
            continue;
        }
        if let Some(k) = lower.strip_suffix(" down") {
            let key = parse_key(k).ok_or_else(|| format!("\"{}\" is not a key.", k.trim()))?;
            out.push(SendPart::Down(key));
            continue;
        }
        if let Some(k) = lower.strip_suffix(" up") {
            let key = parse_key(k).ok_or_else(|| format!("\"{}\" is not a key.", k.trim()))?;
            out.push(SendPart::Up(key));
            continue;
        }
        let (chord_text, times) = match p.rsplit_once('*') {
            Some((c, n)) if n.trim().parse::<u32>().is_ok() && !c.trim().is_empty() => {
                (c, n.trim().parse::<u32>().unwrap_or(1))
            }
            _ => (p, 1),
        };
        if times == 0 || times > 500 {
            return Err("Repeat a key between 1 and 500 times.".into());
        }
        let chord = parse_chord(chord_text)?;
        if chord.prefix.is_some() {
            return Err("\"&\" is for hotkeys; to send two keys, list them with commas.".into());
        }
        out.push(SendPart::Press { chord, times });
    }
    if out.is_empty() {
        return Err("Add the keys to send, for example Ctrl+C.".into());
    }
    Ok(out)
}

/// Shortcuts Windows itself (or the shell) uses. Assigning one of these
/// takes it over while MacroForge runs.
pub const WINDOWS_SHORTCUTS: &[(&str, &str)] = &[
    ("Win+D", "Show the desktop"),
    ("Win+E", "Open File Explorer"),
    ("Win+R", "Run dialog"),
    ("Win+L", "Lock the PC (cannot be taken over)"),
    ("Win+I", "Settings"),
    ("Win+A", "Quick settings"),
    ("Win+N", "Notifications"),
    ("Win+S", "Search"),
    ("Win+V", "Clipboard history"),
    ("Win+X", "Quick link menu"),
    ("Win+Tab", "Task view"),
    ("Win+Period", "Emoji panel"),
    ("Win+Shift+S", "Screen snip"),
    ("Win+PrintScreen", "Save a screenshot"),
    ("Win+Up", "Maximise window"),
    ("Win+Down", "Restore / minimise window"),
    ("Win+Left", "Snap window left"),
    ("Win+Right", "Snap window right"),
    ("Win+M", "Minimise all windows"),
    ("Win+H", "Voice typing"),
    ("Win+K", "Cast"),
    ("Win+P", "Project to a second screen"),
    ("Win+G", "Game Bar"),
    ("Win+Ctrl+D", "New virtual desktop"),
    ("Win+Ctrl+Left", "Previous virtual desktop"),
    ("Win+Ctrl+Right", "Next virtual desktop"),
    ("Alt+Tab", "Switch windows"),
    ("Alt+F4", "Close window"),
    ("Alt+Escape", "Cycle windows"),
    ("Ctrl+Escape", "Start menu"),
    ("Ctrl+Shift+Escape", "Task Manager"),
    ("Ctrl+Alt+Delete", "Security screen (cannot be taken over)"),
    ("Alt+Space", "Window menu"),
    ("PrintScreen", "Screenshot"),
    ("Ctrl+C", "Copy (most apps)"),
    ("Ctrl+V", "Paste (most apps)"),
    ("Ctrl+X", "Cut (most apps)"),
    ("Ctrl+Z", "Undo (most apps)"),
    ("Ctrl+Y", "Redo (most apps)"),
    ("Ctrl+A", "Select all (most apps)"),
    ("Ctrl+S", "Save (most apps)"),
    ("Ctrl+F", "Find (most apps)"),
    ("Ctrl+P", "Print (most apps)"),
    ("Ctrl+W", "Close tab (most apps)"),
    ("Ctrl+T", "New tab (browsers)"),
    ("Ctrl+N", "New window or document (most apps)"),
    ("Ctrl+Tab", "Next tab (most apps)"),
    ("F1", "Help (most apps)"),
    ("F5", "Refresh (browsers, Explorer)"),
    ("F11", "Full screen (browsers)"),
];

/// Whether a chord equals one of [`WINDOWS_SHORTCUTS`]; returns its meaning.
pub fn windows_shortcut(chord: &Chord) -> Option<&'static str> {
    let want = normalized_for_compare(chord);
    WINDOWS_SHORTCUTS.iter().find_map(|(keys, what)| {
        let c = parse_chord(keys).ok()?;
        (normalized_for_compare(&c) == want).then_some(*what)
    })
}

/// A chord with left / right keys folded (LWin -> Win modifier etc.), for comparing.
pub fn normalized_for_compare(c: &Chord) -> Chord {
    let fold = |k: Key| match k {
        Key::Vk(0xA2 | 0xA3) => Key::Vk(0x11),
        Key::Vk(0xA4 | 0xA5) => Key::Vk(0x12),
        Key::Vk(0xA0 | 0xA1) => Key::Vk(0x10),
        Key::Vk(0x5C) => Key::Vk(0x5B),
        other => other,
    };
    Chord {
        mods: c.mods,
        prefix: c.prefix.map(fold),
        key: fold(c.key),
    }
}

/// Keys that are poor hotkeys on their own because they are typed all the time.
pub fn is_typing_key(key: Key) -> bool {
    match key {
        Key::Vk(v) => matches!(v, 0x08 | 0x09 | 0x0D | 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0xBA..=0xC0 | 0xDB..=0xDE),
        Key::MouseLeft | Key::MouseRight => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keys_in_many_spellings() {
        assert_eq!(parse_key("a"), Some(Key::Vk(0x41)));
        assert_eq!(parse_key("F5"), Some(Key::Vk(0x74)));
        assert_eq!(parse_key("f24"), Some(Key::Vk(0x87)));
        assert_eq!(parse_key("Num7"), Some(Key::Vk(0x67)));
        assert_eq!(parse_key("numpad0"), Some(Key::Vk(0x60)));
        assert_eq!(parse_key("esc"), Some(Key::Vk(0x1B)));
        assert_eq!(parse_key("Caps Lock"), Some(Key::Vk(0x14)));
        assert_eq!(parse_key("xbutton1"), Some(Key::MouseX1));
        assert_eq!(parse_key("WheelDown"), Some(Key::WheelDown));
        assert_eq!(parse_key("VK3A"), Some(Key::Vk(0x3A)));
        assert_eq!(parse_key(";"), Some(Key::Vk(0xBA)));
        assert_eq!(parse_key("F0"), None);
        assert_eq!(parse_key("F25"), None);
        assert_eq!(parse_key("nonsense"), None);
        assert_eq!(parse_key(""), None);
    }

    #[test]
    fn every_named_key_round_trips() {
        for k in all_named_keys() {
            let name = key_name(k);
            assert_eq!(parse_key(&name), Some(k), "{name}");
        }
        assert_eq!(key_name(Key::Vk(0x3A)), "VK3A");
        assert_eq!(parse_key(&key_name(Key::Vk(0x3A))), Some(Key::Vk(0x3A)));
    }

    #[test]
    fn chords() {
        let c = parse_chord("ctrl + alt + k").unwrap();
        assert_eq!(c, Chord::new(MOD_CTRL | MOD_ALT, Key::Vk(0x4B)));
        assert_eq!(format_chord(&c), "Ctrl+Alt+K");
        assert_eq!(parse_chord("Ctrl++").unwrap().key, Key::Vk(0xBB));
        assert_eq!(parse_chord("Shift").unwrap(), Chord::new(0, Key::Vk(0x10)));
        assert_eq!(parse_chord("MouseX1").unwrap().key, Key::MouseX1);
        assert_eq!(
            parse_chord("Ctrl+WheelUp").unwrap(),
            Chord::new(MOD_CTRL, Key::WheelUp)
        );
        let p = parse_chord("CapsLock & J").unwrap();
        assert_eq!(p.prefix, Some(Key::Vk(0x14)));
        assert_eq!(p.key, Key::Vk(0x4A));
        assert_eq!(format_chord(&p), "CapsLock & J");
        assert!(parse_chord("Ctrl & J").is_err());
        assert!(parse_chord("Ctrl+A+B").is_err());
        assert!(parse_chord("Ctrl+Ctrl+A").is_err());
        assert!(parse_chord("Ctrl+Alt").is_err());
        assert!(parse_chord("Ctrl+Foo").unwrap_err().contains("foo"));
        assert!(parse_chord("J & J").is_err());
        assert!(parse_chord("").is_err());
    }

    #[test]
    fn sequences_and_commas() {
        let s = parse_sequence("Ctrl+K, Ctrl+C").unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(normalize_sequence("ctrl+k,ctrl+c").unwrap(), "Ctrl+K, Ctrl+C");
        // The comma key itself.
        let c = parse_sequence("Ctrl+,").unwrap();
        assert_eq!(c, vec![Chord::new(MOD_CTRL, Key::Vk(0xBC))]);
        assert!(parse_sequence("A, B, C, D, E").is_err());
        assert!(parse_sequence(" ").is_err());
    }

    #[test]
    fn send_keys_text() {
        let parts = parse_send("Ctrl+A, Ctrl+C, Tab*3, Enter").unwrap();
        assert_eq!(parts.len(), 4);
        assert_eq!(
            parts[2],
            SendPart::Press {
                chord: Chord::new(0, Key::Vk(0x09)),
                times: 3
            }
        );
        let held = parse_send("Shift down, Right*2, Shift up").unwrap();
        assert_eq!(held[0], SendPart::Down(Key::Vk(0x10)));
        assert_eq!(held[2], SendPart::Up(Key::Vk(0x10)));
        assert!(parse_send("Tab*0").is_err());
        assert!(parse_send("").is_err());
        assert!(parse_send("Foo").is_err());
    }

    #[test]
    fn windows_shortcuts_are_known() {
        assert!(windows_shortcut(&parse_chord("Win+E").unwrap()).is_some());
        assert!(windows_shortcut(&parse_chord("Ctrl+Alt+K").unwrap()).is_none());
        for (k, _) in WINDOWS_SHORTCUTS {
            assert!(parse_chord(k).is_ok(), "{k}");
        }
    }

    #[test]
    fn hotkey_describe_and_serde() {
        let mut h = Hotkey::new("ctrl+k,ctrl+c");
        assert_eq!(h.describe(), "Ctrl+K, Ctrl+C");
        h.press = PressKind::Hold { ms: 500 };
        assert_eq!(h.describe(), "Hold Ctrl+K, Ctrl+C (0.5 s)");
        let json = serde_json::to_string(&h).unwrap();
        let back: Hotkey = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h);
        let k: Key = serde_json::from_str("\"MouseX2\"").unwrap();
        assert_eq!(k, Key::MouseX2);
        assert!(serde_json::from_str::<Key>("\"Nope\"").is_err());
    }

    #[test]
    fn keys_whose_names_end_in_up_or_down() {
        let press = |t: &str| SendPart::Press { chord: parse_chord(t).unwrap(), times: 1 };
        assert_eq!(parse_send("Page Down").unwrap(), vec![press("PageDown")]);
        assert_eq!(parse_send("Ctrl+Page Up, Volume Down").unwrap(), vec![press("Ctrl+PageUp"), press("VolumeDown")]);
        assert_eq!(parse_send("Shift down, Shift up").unwrap(), vec![SendPart::Down(parse_key("Shift").unwrap()), SendPart::Up(parse_key("Shift").unwrap())]);
    }
}
