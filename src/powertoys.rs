//! Import from PowerToys Keyboard Manager: reads its active configuration
//! (read only) and turns its remaps into MacroForge remaps and macros.
//!
//! PowerToys keeps its remaps in
//! `%LOCALAPPDATA%\Microsoft\PowerToys\Keyboard Manager\<name>.json`, where
//! `<name>` is `activeConfiguration` in `settings.json` next to it
//! ("default"). Keys are written as virtual-key codes separated by `;`, the
//! modifiers first: `91;160;134` is LWin+LShift+F23, the Copilot key.

use crate::keys::{format_chord, Chord, Hotkey, Key, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use crate::model::{Library, Macro, Remap, RemapFrom, RemapTo, Scope, Step, Trigger, TypeMethod};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// PowerToys' code for "Disable" as a target.
const VK_DISABLED: u64 = 0x100;
/// PowerToys' code for "Win" (either side).
const VK_WIN_BOTH: u64 = 0x104;

/// The folder imported macros go to.
pub const MACRO_FOLDER: &str = "PowerToys";

/// What an item becomes in MacroForge.
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Remap(Remap),
    Macro(Macro),
}

/// One PowerToys remap, as shown in the preview.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    /// "Key", "Shortcut", "Key to text", "Shortcut to text".
    pub section: &'static str,
    pub from: String,
    pub to: String,
    /// "Everywhere" or "Only in msedge.exe".
    pub scope: String,
    /// `Err(reason)`: cannot be imported.
    pub action: Result<Action, String>,
    /// Small differences worth knowing.
    pub notes: Vec<String>,
}

impl Item {
    pub fn supported(&self) -> bool {
        self.action.is_ok()
    }

    /// "Remap" or "Macro" (or "Not supported").
    pub fn kind(&self) -> &'static str {
        match &self.action {
            Ok(Action::Remap(_)) => "Remap",
            Ok(Action::Macro(_)) => "Macro",
            Err(_) => "Not supported",
        }
    }
}

/// Keys written as PowerToys codes.
#[derive(Clone, Debug, PartialEq)]
struct Keys {
    mods: u8,
    /// Ordinary keys, in order (one for a shortcut, two for a PowerToys chord).
    keys: Vec<Key>,
    /// A left- or right-only modifier was given.
    sided: bool,
    disabled: bool,
}

fn parse_codes(text: &str) -> Result<Keys, String> {
    let mut k = Keys {
        mods: 0,
        keys: Vec::new(),
        sided: false,
        disabled: false,
    };
    let mut any = false;
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        any = true;
        let code: u64 = part.parse().map_err(|_| format!("\"{part}\" is not a key code"))?;
        match code {
            VK_DISABLED => k.disabled = true,
            VK_WIN_BOTH => k.mods |= MOD_WIN,
            0x10 => k.mods |= MOD_SHIFT,
            0x11 => k.mods |= MOD_CTRL,
            0x12 => k.mods |= MOD_ALT,
            0x5B | 0x5C => {
                k.mods |= MOD_WIN;
                k.sided = true;
            }
            0xA0 | 0xA1 => {
                k.mods |= MOD_SHIFT;
                k.sided = true;
            }
            0xA2 | 0xA3 => {
                k.mods |= MOD_CTRL;
                k.sided = true;
            }
            0xA4 | 0xA5 => {
                k.mods |= MOD_ALT;
                k.sided = true;
            }
            1..=0xFE => k.keys.push(Key::Vk(code as u16)),
            _ => return Err(format!("key code {code} is not known")),
        }
    }
    if !any {
        return Err("no keys".into());
    }
    Ok(k)
}

/// A single PowerToys key code as a MacroForge key (modifiers keep their side).
fn single_key(text: &str) -> Result<Option<Key>, String> {
    let codes: Vec<&str> = text.split(';').map(str::trim).filter(|p| !p.is_empty()).collect();
    if codes.len() != 1 {
        return Err("not a single key".into());
    }
    let code: u64 = codes[0].parse().map_err(|_| format!("\"{}\" is not a key code", codes[0]))?;
    match code {
        VK_DISABLED => Ok(None),
        VK_WIN_BOTH => Ok(Some(Key::Vk(0x5B))),
        1..=0xFE => Ok(Some(Key::Vk(code as u16))),
        _ => Err(format!("key code {code} is not known")),
    }
}

fn key_label(k: Key) -> String {
    match k.vk() {
        Some(0xA2) => "Left Ctrl".into(),
        Some(0xA3) => "Right Ctrl".into(),
        Some(0xA0) => "Left Shift".into(),
        Some(0xA1) => "Right Shift".into(),
        Some(0xA4) => "Left Alt".into(),
        Some(0xA5) => "Right Alt".into(),
        Some(0x5B) => "Left Win".into(),
        Some(0x5C) => "Right Win".into(),
        _ => k.to_string(),
    }
}

/// The text for a list of chords: "Ctrl+K, C".
fn chords_text(k: &Keys) -> String {
    k.keys
        .iter()
        .enumerate()
        .map(|(i, key)| format_chord(&Chord::new(if i == 0 { k.mods } else { 0 }, *key)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How a source reads in the preview.
fn source_label(k: &Keys, raw: &str) -> String {
    if k.keys.len() == 1 && (RemapFrom { mods: k.mods, key: k.keys[0] }).is_copilot() {
        return "Copilot key (Win+Shift+F23)".into();
    }
    if k.keys.is_empty() && k.mods != 0 {
        return format!("modifiers only ({raw})");
    }
    chords_text(k)
}

fn str_field<'a>(v: &'a Value, name: &str) -> &'a str {
    v.get(name).and_then(Value::as_str).unwrap_or("")
}

fn num_field(v: &Value, name: &str) -> u64 {
    v.get(name)
        .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)).or_else(|| x.as_str().and_then(|s| s.parse().ok())))
        .unwrap_or(0)
}

fn app_scope(target_app: &str) -> Scope {
    let t = target_app.trim();
    if t.is_empty() {
        return Scope::default();
    }
    let t = t.to_lowercase();
    let exe = if t.ends_with(".exe") {
        t
    } else {
        format!("{t}.exe")
    };
    Scope::only(&[exe.as_str()])
}

fn shorten(s: &str, n: usize) -> String {
    let one = s.replace("\r\n", " · ").replace(['\r', '\n'], " · ");
    if one.chars().count() > n {
        format!("{}…", one.chars().take(n).collect::<String>())
    } else {
        one
    }
}

fn hotkey_macro(name: &str, hotkey: &str, scope: Scope, step: Step) -> Macro {
    let mut m = Macro::new(0, name);
    m.folder = MACRO_FOLDER.into();
    m.triggers.push(Trigger::Hotkey { hotkey: Hotkey::new(hotkey) });
    m.scope = scope;
    if step.is_sensitive() {
        // Like any imported macro that starts something: asks once first.
        m.trusted = false;
    }
    m.steps.push(step);
    m
}

fn remap(from: RemapFrom, to: RemapTo, scope: Scope) -> Action {
    Action::Remap(Remap {
        id: 0,
        from,
        to,
        enabled: true,
        scope,
        note: "From PowerToys".into(),
    })
}

/// A key or shortcut target as a MacroForge remap target, and its label.
fn remap_target(text: &str) -> Result<(RemapTo, String), String> {
    let t = parse_codes(text).map_err(|e| format!("The new keys cannot be read: {e}."))?;
    if t.disabled {
        return Ok((RemapTo::Disabled, "Disabled".into()));
    }
    match (t.mods, t.keys.len()) {
        (_, 0) | (0, 1) => {
            // One key (possibly a modifier on its own).
            let k = single_key(text).map_err(|e| format!("The new key cannot be read: {e}."))?;
            match k {
                Some(k) => Ok((RemapTo::Key(k), key_label(k))),
                None => Ok((RemapTo::Disabled, "Disabled".into())),
            }
        }
        _ => {
            let s = chords_text(&t);
            Ok((RemapTo::Shortcut(s.clone()), s))
        }
    }
}

/// Reads a PowerToys Keyboard Manager configuration file.
pub fn parse(json: &str) -> Result<Vec<Item>, String> {
    let json = json.trim_start_matches('\u{feff}');
    let v: Value = serde_json::from_str(json).map_err(|e| format!("This is not a PowerToys Keyboard Manager file: {e}"))?;
    if !v.is_object() {
        return Err("This is not a PowerToys Keyboard Manager file.".into());
    }
    let mut items = Vec::new();
    let list = |section: &str, sub: &str| -> Vec<Value> {
        v.get(section).and_then(|s| s.get(sub)).and_then(Value::as_array).cloned().unwrap_or_default()
    };

    for e in list("remapKeys", "inProcess") {
        items.push(key_item(&e));
    }
    for e in list("remapKeysToText", "inProcess") {
        items.push(key_text_item(&e));
    }
    for section in ["remapShortcuts", "remapShortcutsToText"] {
        for sub in ["global", "appSpecific"] {
            for e in list(section, sub) {
                items.push(shortcut_item(&e, section == "remapShortcutsToText"));
            }
        }
    }
    Ok(items)
}

fn key_item(e: &Value) -> Item {
    let orig = str_field(e, "originalKeys");
    let new = str_field(e, "newRemapKeys");
    let mut item = Item {
        section: "Key",
        from: orig.to_string(),
        to: new.to_string(),
        scope: "Everywhere".into(),
        action: Err(String::new()),
        notes: Vec::new(),
    };
    let from = match single_key(orig) {
        Ok(Some(k)) => k,
        Ok(None) | Err(_) => {
            item.action = Err("The original key cannot be read.".into());
            return item;
        }
    };
    item.from = key_label(from);
    let target = remap_target(new);
    if let Ok((_, label)) = &target {
        item.to = label.clone();
    }
    if str_field(e, "condition").eq_ignore_ascii_case("alone") {
        item.action = Err("\"Only when pressed alone\" is not something MacroForge remaps can do.".into());
        return item;
    }
    item.action = target.map(|(to, _)| remap(from.into(), to, Scope::default()));
    item
}

fn key_text_item(e: &Value) -> Item {
    let orig = str_field(e, "originalKeys");
    let text = str_field(e, "unicodeText");
    let mut item = Item {
        section: "Key to text",
        from: orig.to_string(),
        to: format!("Types “{}”", shorten(text, 40)),
        scope: "Everywhere".into(),
        action: Err(String::new()),
        notes: Vec::new(),
    };
    match single_key(orig) {
        Ok(Some(k)) => {
            item.from = key_label(k);
            if text.is_empty() || text == "*Unsupported*" {
                item.action = Err("There is no text to type.".into());
            } else {
                item.notes.push("Becomes a macro in the PowerToys folder: the key types the text.".into());
                item.action = Ok(Action::Macro(hotkey_macro(
                    &format!("{} types text", key_label(k)),
                    &k.to_string(),
                    Scope::default(),
                    Step::TypeText {
                        text: text.to_string(),
                        method: TypeMethod::Type,
                    },
                )));
            }
        }
        _ => item.action = Err("The original key cannot be read.".into()),
    }
    item
}

fn shortcut_item(e: &Value, to_text: bool) -> Item {
    let orig = str_field(e, "originalKeys");
    let target_app = str_field(e, "targetApp");
    let scope = app_scope(target_app);
    let text = str_field(e, "unicodeText");
    let op = num_field(e, "operationType");
    let mut item = Item {
        section: if to_text || !text.is_empty() { "Shortcut to text" } else { "Shortcut" },
        from: orig.to_string(),
        to: str_field(e, "newRemapKeys").to_string(),
        scope: scope.describe(),
        action: Err(String::new()),
        notes: Vec::new(),
    };
    let mut k = match parse_codes(orig) {
        Ok(k) => k,
        Err(err) => {
            item.action = Err(format!("The original shortcut cannot be read: {err}."));
            return item;
        }
    };
    let second = num_field(e, "secondKeyOfChord");
    if second > 0 && second <= 0xFE {
        k.keys.push(Key::Vk(second as u16));
    }
    item.from = source_label(&k, orig);
    if k.keys.is_empty() || k.disabled {
        item.action = Err("The original shortcut has no key besides the modifiers.".into());
        return item;
    }
    if k.keys.len() > 2 {
        item.action = Err("The original shortcut has more than two keys.".into());
        return item;
    }
    let chord = k.keys.len() == 2;
    let is_copilot = !chord && (RemapFrom { mods: k.mods, key: k.keys[0] }).is_copilot();
    if k.sided && !is_copilot {
        item.notes.push("PowerToys asked for the left or right modifier; in MacroForge either side works.".into());
    }
    if e.get("exactMatch").and_then(Value::as_bool) == Some(true) {
        item.notes.push("Exact match: in MacroForge it also works with other modifiers held.".into());
    }
    let hotkey = chords_text(&k);
    let name_from = if is_copilot { "Copilot key".to_string() } else { hotkey.clone() };

    // Text.
    if to_text || !text.is_empty() {
        item.to = format!("Types “{}”", shorten(text, 40));
        if text.is_empty() || text == "*Unsupported*" {
            item.action = Err("There is no text to type.".into());
            return item;
        }
        item.notes.push("Becomes a macro in the PowerToys folder: the shortcut types the text.".into());
        item.action = Ok(Action::Macro(hotkey_macro(
            &format!("{name_from} types text"),
            &hotkey,
            scope,
            Step::TypeText {
                text: text.to_string(),
                method: TypeMethod::Type,
            },
        )));
        return item;
    }
    match op {
        1 => {
            let path = str_field(e, "runProgramFilePath");
            let args = str_field(e, "runProgramArgs");
            item.to = format!("Starts {}", shorten(path, 40));
            if path.trim().is_empty() {
                item.action = Err("No program is given.".into());
                return item;
            }
            if !str_field(e, "runProgramStartInDir").trim().is_empty() {
                item.notes.push("The \"start in\" folder is not imported.".into());
            }
            if num_field(e, "runProgramElevationLevel") != 0 {
                item.notes.push("It starts normally, not as administrator.".into());
            }
            if num_field(e, "runProgramAlreadyRunningAction") != 0 || num_field(e, "runProgramStartWindowType") != 0 {
                item.notes.push("The \"if already running\" and window choices are not imported.".into());
            }
            item.notes.push("Becomes a macro; it asks once before its first run.".into());
            item.action = Ok(Action::Macro(hotkey_macro(
                &format!("{name_from} starts a program"),
                &hotkey,
                scope,
                Step::Open {
                    target: path.to_string(),
                    args: args.to_string(),
                },
            )));
        }
        2 => {
            let uri = str_field(e, "openUri");
            item.to = format!("Opens {}", shorten(uri, 40));
            if uri.trim().is_empty() {
                item.action = Err("No address is given.".into());
                return item;
            }
            item.notes.push("Becomes a macro; it asks once before its first run.".into());
            item.action = Ok(Action::Macro(hotkey_macro(
                &format!("{name_from} opens an address"),
                &hotkey,
                scope,
                Step::Open {
                    target: uri.to_string(),
                    args: String::new(),
                },
            )));
        }
        0 => {
            let new = str_field(e, "newRemapKeys");
            let (to, label) = match remap_target(new) {
                Ok(x) => x,
                Err(err) => {
                    item.action = Err(err);
                    return item;
                }
            };
            item.to = label;
            if chord {
                // Two keys in a row: a macro hotkey can wait for both.
                let keys = match &to {
                    RemapTo::Key(k) => k.to_string(),
                    RemapTo::Shortcut(s) => s.clone(),
                    RemapTo::Disabled => {
                        item.action = Err("Switching off a two-key chord is not something MacroForge can do.".into());
                        return item;
                    }
                };
                if matches!(to, RemapTo::Key(_)) {
                    item.notes.push("The new key is pressed once, not held.".into());
                }
                item.notes.push("Becomes a macro in the PowerToys folder (a two-key hotkey).".into());
                item.action = Ok(Action::Macro(hotkey_macro(&format!("{name_from} presses {keys}"), &hotkey, scope, Step::SendKeys { keys })));
                return item;
            }
            let from = RemapFrom { mods: k.mods, key: k.keys[0] };
            if from.mods != 0 && from.key.modifier() != 0 {
                item.action = Err("The original shortcut is made only of modifiers.".into());
                return item;
            }
            item.action = Ok(remap(from, to, scope));
        }
        other => item.action = Err(format!("PowerToys action type {other} is not known to MacroForge.")),
    }
    item
}

/// Whether a remap that does the same already exists.
fn same_remap(a: &Remap, b: &Remap) -> bool {
    a.from == b.from && a.to == b.to && a.scope == b.scope
}

/// What an import did.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Report {
    pub remaps: usize,
    pub macros: usize,
    /// Items left out because the same remap is already there.
    pub already: usize,
}

impl Report {
    pub fn summary(&self) -> String {
        let n = |k: usize, one: &str, many: &str| format!("{k} {}", if k == 1 { one } else { many });
        let mut parts = Vec::new();
        if self.remaps > 0 {
            parts.push(n(self.remaps, "remap", "remaps"));
        }
        if self.macros > 0 {
            parts.push(n(self.macros, "macro", "macros"));
        }
        let mut s = if parts.is_empty() {
            "Nothing new to import.".to_string()
        } else {
            format!("Imported {} from PowerToys.", parts.join(" and "))
        };
        if self.already > 0 {
            s.push_str(&format!(" {} already in MacroForge.", n(self.already, "remap was", "remaps were")));
        }
        s
    }
}

/// Whether the same remap already exists in the library.
pub fn already_there(item: &Item, lib: &Library) -> bool {
    match &item.action {
        Ok(Action::Remap(r)) => lib.remaps.iter().any(|x| same_remap(x, r)),
        _ => false,
    }
}

/// Adds the chosen items (`chosen[i]` for `items[i]`) to the library.
pub fn apply(items: &[Item], chosen: &[bool], lib: &mut Library) -> Report {
    let mut report = Report::default();
    for (i, item) in items.iter().enumerate() {
        if !chosen.get(i).copied().unwrap_or(false) {
            continue;
        }
        match &item.action {
            Ok(Action::Remap(r)) => {
                if lib.remaps.iter().any(|x| same_remap(x, r)) {
                    report.already += 1;
                    continue;
                }
                let mut r = r.clone();
                r.id = lib.new_id();
                lib.remaps.push(r);
                report.remaps += 1;
            }
            Ok(Action::Macro(m)) => {
                let mut m = m.clone();
                let names: Vec<String> = lib.macros.iter().map(|m| m.name.to_lowercase()).collect();
                let base = m.name.clone();
                let mut n = 2;
                while names.contains(&m.name.to_lowercase()) {
                    m.name = format!("{base} ({n})");
                    n += 1;
                }
                m.id = lib.new_id();
                lib.macros.push(m);
                report.macros += 1;
            }
            Err(_) => {}
        }
    }
    report
}

/// PowerToys' Keyboard Manager folder for this user.
pub fn config_folder() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Microsoft").join("PowerToys").join("Keyboard Manager"))
}

/// The name of the active configuration in Keyboard Manager's
/// `settings.json` ("default" when it is missing or odd).
pub fn active_configuration(settings_json: &str) -> String {
    let v: Value = serde_json::from_str(settings_json.trim_start_matches('\u{feff}')).unwrap_or(Value::Null);
    let name = v
        .pointer("/properties/activeConfiguration/value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let ok = !name.is_empty() && !name.contains(['/', '\\', ':', '.']) && name.len() <= 100;
    if ok {
        name.to_string()
    } else {
        "default".into()
    }
}

/// Reads the active configuration file in `folder`. Only reads.
pub fn read_active(folder: &Path) -> Result<(PathBuf, String), String> {
    if !folder.is_dir() {
        return Err("PowerToys Keyboard Manager has no settings on this PC (is PowerToys installed and has Keyboard Manager been used?).".into());
    }
    let settings = std::fs::read_to_string(folder.join("settings.json")).unwrap_or_default();
    let name = active_configuration(&settings);
    let file = folder.join(format!("{name}.json"));
    let text = std::fs::read_to_string(&file).map_err(|e| format!("Could not read the Keyboard Manager configuration \"{name}.json\": {e}"))?;
    Ok((file, text))
}

/// Whether PowerToys (or its keyboard remapping engine) is running, from the
/// names of the running programs.
pub fn is_running<'a>(processes: impl IntoIterator<Item = &'a String>) -> bool {
    processes.into_iter().any(|p| {
        let p = p.to_ascii_lowercase();
        p == "powertoys.exe" || p.starts_with("powertoys.keyboardmanager")
    })
}

/// A sample configuration for `--demo` and the screenshots (nothing real is read).
pub const DEMO_CONFIG: &str = include_str!("../tests/fixtures/powertoys/varied.json");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::parse_send;
    use crate::model::AppInfo;

    const COPILOT: &str = include_str!("../tests/fixtures/powertoys/copilot.json");

    fn remap_of(item: &Item) -> &Remap {
        match &item.action {
            Ok(Action::Remap(r)) => r,
            other => panic!("not a remap: {other:?}"),
        }
    }

    fn macro_of(item: &Item) -> &Macro {
        match &item.action {
            Ok(Action::Macro(m)) => m,
            other => panic!("not a macro: {other:?}"),
        }
    }

    #[test]
    fn the_copilot_sample_becomes_copilot_key_to_left_ctrl() {
        let items = parse(COPILOT).unwrap();
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert_eq!(it.section, "Shortcut");
        assert_eq!(it.from, "Copilot key (Win+Shift+F23)");
        assert_eq!(it.to, "Left Ctrl");
        assert_eq!(it.scope, "Everywhere");
        assert!(it.notes.is_empty(), "{:?}", it.notes);
        let r = remap_of(it);
        assert!(r.from.is_copilot());
        assert_eq!(r.to, RemapTo::Key(Key::Vk(0xA2)));
        assert_eq!(r.scope, Scope::default());

        let mut lib = Library::default();
        let rep = apply(&items, &[true], &mut lib);
        assert_eq!(rep.remaps, 1);
        assert_eq!(lib.remaps.len(), 1);
        assert!(lib.remaps[0].id > 0);
        // A second import finds it already there.
        assert!(already_there(&items[0], &lib));
        let rep = apply(&items, &[true], &mut lib);
        assert_eq!((rep.remaps, rep.already), (0, 1));
        assert_eq!(lib.remaps.len(), 1);
        assert!(rep.summary().contains("already"));
    }

    #[test]
    fn varied_configuration() {
        let items = parse(DEMO_CONFIG).unwrap();
        let by_from = |from: &str| items.iter().find(|i| i.from == from).unwrap_or_else(|| panic!("no item {from}: {items:#?}"));

        // remapKeys
        let caps = by_from("CapsLock");
        assert_eq!(remap_of(caps).to, RemapTo::Key(Key::Vk(0x1B)));
        let ins = by_from("Insert");
        assert_eq!(remap_of(ins).to, RemapTo::Disabled);
        assert_eq!(ins.to, "Disabled");
        let f13 = by_from("F13");
        assert_eq!(remap_of(f13).to, RemapTo::Shortcut("Ctrl+Shift+Escape".into()));
        assert!(parse_send("Ctrl+Shift+Escape").is_ok());
        let alone = by_from("Right Alt");
        assert!(!alone.supported());

        // remapKeysToText
        let pause = by_from("Pause");
        let m = macro_of(pause);
        assert_eq!(m.folder, MACRO_FOLDER);
        assert_eq!(m.steps, vec![Step::TypeText { text: "Best regards,\nZed".into(), method: TypeMethod::Type }]);
        assert!(matches!(&m.triggers[0], Trigger::Hotkey { hotkey } if hotkey.keys == "Pause"));

        // remapShortcuts global: Ctrl+Alt+T -> Win+R (shortcut)
        let cat = by_from("Ctrl+Alt+T");
        let r = remap_of(cat);
        assert_eq!(r.from, RemapFrom { mods: MOD_CTRL | MOD_ALT, key: Key::Vk(0x54) });
        assert_eq!(r.to, RemapTo::Shortcut("Win+R".into()));

        // Left-only modifier: note, still imported.
        let lctrl_j = by_from("Ctrl+J");
        assert!(lctrl_j.supported());
        assert!(lctrl_j.notes.iter().any(|n| n.contains("either side")));
        assert!(lctrl_j.notes.iter().any(|n| n.contains("Exact match")));

        // appSpecific: Ctrl+Shift+N only in msedge -> Ctrl+Shift+P
        let edge = items.iter().find(|i| i.from == "Ctrl+Shift+N").unwrap();
        let r = remap_of(edge);
        assert_eq!(r.scope, Scope::only(&["msedge.exe"]));
        assert!(r.scope.allows(&AppInfo::new("MSEDGE.EXE", "")));
        assert!(!r.scope.allows(&AppInfo::new("notepad.exe", "")));
        assert_eq!(edge.scope, r.scope.describe());

        // Run program and open URI become untrusted macros.
        let run = by_from("Alt+Win+N");
        let m = macro_of(run);
        assert!(!m.trusted);
        assert!(matches!(&m.steps[0], Step::Open { target, args } if target.ends_with("notepad.exe") && args == "todo.txt"));
        assert!(run.notes.iter().any(|n| n.contains("administrator")));
        let uri = by_from("Alt+Win+G");
        assert!(matches!(&macro_of(uri).steps[0], Step::Open { target, .. } if target == "https://example.org/"));

        // Two-key chord -> macro with a two-chord hotkey.
        let chord = by_from("Ctrl+K, C");
        let m = macro_of(chord);
        assert!(matches!(&m.triggers[0], Trigger::Hotkey { hotkey } if hotkey.chords().map(|c| c.len()) == Ok(2)));
        assert!(matches!(&m.steps[0], Step::SendKeys { keys } if keys == "Ctrl+Slash" && parse_send(keys).is_ok()));

        // remapShortcutsToText (app-specific)
        let sig = by_from("Ctrl+Alt+S");
        assert_eq!(sig.section, "Shortcut to text");
        let m = macro_of(sig);
        assert_eq!(m.scope, Scope::only(&["outlook.exe"]));

        // Unknown things are marked, not dropped.
        assert!(items.iter().any(|i| !i.supported() && i.action.as_ref().unwrap_err().contains("action type")));
        assert!(items.iter().any(|i| !i.supported() && i.action.as_ref().unwrap_err().contains("cannot be read")));

        // Importing everything adds only the supported items.
        let chosen: Vec<bool> = items.iter().map(Item::supported).collect();
        let mut lib = Library::default();
        let rep = apply(&items, &chosen, &mut lib);
        let supported = items.iter().filter(|i| i.supported()).count();
        assert_eq!(rep.remaps + rep.macros, supported);
        assert_eq!(lib.remaps.len(), rep.remaps);
        assert!(lib.macros.iter().all(|m| m.folder == MACRO_FOLDER));
        // Every imported remap survives a save and load.
        let text = serde_json::to_string(&lib).unwrap();
        let back: Library = serde_json::from_str(&text).unwrap();
        assert_eq!(back, lib);
        // And works in the remapper.
        let r = crate::remap::Remapper::new(&lib.remaps);
        assert!(!r.is_empty());
    }

    #[test]
    fn empty_and_broken_files() {
        assert_eq!(parse("{}").unwrap(), vec![]);
        let empty = r#"{"remapKeys":{"inProcess":[]},"remapKeysToText":{"inProcess":[]},"remapShortcuts":{"global":[],"appSpecific":[]},"remapShortcutsToText":{"global":[],"appSpecific":[]}}"#;
        assert_eq!(parse(empty).unwrap(), vec![]);
        assert!(parse("not json").is_err());
        assert!(parse("[1,2]").is_err());
        // A byte order mark is fine.
        assert_eq!(parse(&format!("\u{feff}{COPILOT}")).unwrap().len(), 1);
    }

    #[test]
    fn active_configuration_name() {
        let s = r#"{"properties":{"activeConfiguration":{"value":"Work"},"keyboardConfigurations":{"value":["default","Work"]}},"name":"Keyboard Manager","version":"1"}"#;
        assert_eq!(active_configuration(s), "Work");
        assert_eq!(active_configuration(""), "default");
        assert_eq!(active_configuration(r#"{"properties":{}}"#), "default");
        assert_eq!(active_configuration(r#"{"properties":{"activeConfiguration":{"value":"..\\evil"}}}"#), "default");
    }

    #[test]
    fn reads_the_active_file_from_a_folder() {
        let d = std::env::temp_dir().join(format!("macroforge-test-pt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert!(read_active(&d).is_err());
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.json"), r#"{"properties":{"activeConfiguration":{"value":"Work"}}}"#).unwrap();
        std::fs::write(d.join("Work.json"), COPILOT).unwrap();
        std::fs::write(d.join("default.json"), "{}").unwrap();
        let (file, text) = read_active(&d).unwrap();
        assert!(file.ends_with("Work.json"));
        assert_eq!(parse(&text).unwrap().len(), 1);
        std::fs::remove_file(d.join("settings.json")).unwrap();
        let (file, _) = read_active(&d).unwrap();
        assert!(file.ends_with("default.json"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn powertoys_running() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(is_running(&names(&["explorer.exe", "PowerToys.exe"])));
        assert!(is_running(&names(&["PowerToys.KeyboardManagerEngine.exe"])));
        assert!(!is_running(&names(&["explorer.exe", "PowerToysSetup.exe"])));
    }
}
