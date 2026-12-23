//! Settings and the library on disk (`%LOCALAPPDATA%\MacroForge\macroforge.json`),
//! and import / export of macros, snippets and remaps as JSON.

use crate::keys::Hotkey;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The master switch (tray: "Pause MacroForge").
    pub enabled: bool,
    pub hotkeys_on: bool,
    pub snippets_on: bool,
    pub remaps_on: bool,
    pub triggers_on: bool,
    pub theme: ThemeChoice,
    pub start_with_windows: bool,
    /// Stops every running macro and the recorder. Always active.
    pub panic_key: String,
    /// The Pause key stops macros too.
    pub pause_stops: bool,
    /// Opens the snippet picker.
    pub picker_hotkey: String,
    /// Switches MacroForge on and off.
    pub toggle_hotkey: String,
    pub close_to_tray: bool,
    /// Show a notification when a macro fails.
    pub notify_errors: bool,
    /// Keep a list of runs (names and results only, never typed text).
    pub log_runs: bool,
    /// Also log remap use (the remap's own keys and how often, never other keys).
    pub log_remaps: bool,
    pub record_mouse_moves: bool,
    pub record_timing: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            hotkeys_on: true,
            snippets_on: true,
            remaps_on: true,
            triggers_on: true,
            theme: ThemeChoice::System,
            start_with_windows: false,
            panic_key: "Ctrl+Alt+Escape".into(),
            pause_stops: true,
            picker_hotkey: "Ctrl+Alt+Space".into(),
            toggle_hotkey: String::new(),
            close_to_tray: true,
            notify_errors: true,
            log_runs: true,
            log_remaps: true,
            record_mouse_moves: false,
            record_timing: true,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Data {
    #[serde(default = "version")]
    pub version: u32,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub library: Library,
}

fn version() -> u32 {
    1
}

impl Default for Data {
    fn default() -> Self {
        Data {
            version: 1,
            settings: Settings::default(),
            library: starter_library(),
        }
    }
}

pub const FILE: &str = "macroforge.json";

pub fn default_data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MACROFORGE_DATA") {
        return PathBuf::from(d);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("MacroForge")
}

/// A few small, harmless examples for the first start.
pub fn starter_library() -> Library {
    let mut lib = Library::default();
    let id = lib.new_id();
    let mut s = Snippet::new(id, ";date", "{date}");
    s.label = "Today's date".into();
    s.folder = "Examples".into();
    lib.snippets.push(s);
    let id = lib.new_id();
    let mut s = Snippet::new(id, ";shrug", "¯\\_(ツ)_/¯");
    s.label = "Shrug".into();
    s.folder = "Examples".into();
    lib.snippets.push(s);
    let id = lib.new_id();
    let mut m = Macro::new(id, "Paste as plain text");
    m.folder = "Examples".into();
    m.notes = "Removes formatting from the clipboard, then pastes.".into();
    m.triggers.push(Trigger::Hotkey {
        hotkey: Hotkey::new("Ctrl+Alt+Shift+V"),
    });
    m.steps = vec![
        Step::Clipboard {
            op: ClipOp::Get { var: "text".into() },
        },
        Step::Clipboard {
            op: ClipOp::Set { text: "{text}".into() },
        },
        Step::SendKeys {
            keys: "Ctrl+V".into(),
        },
    ];
    lib.macros.push(m);
    lib
}

const BACKUP: &str = "macroforge.backup.json";

/// Reads the data text; editors may have put a byte order mark before it.
fn parse_data(bytes: &[u8]) -> Option<Data> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    serde_json::from_slice(bytes).ok()
}

impl Data {
    /// Reads the data file; a missing file gives the starter content, an
    /// unreadable one is kept aside and replaced with defaults.
    pub fn load(dir: &Path) -> Data {
        Data::load_checked(dir).0
    }

    /// The saved data, and what to tell the user when it could not be used.
    /// A file that cannot be read is moved aside, never written over, and the
    /// backup of the previous save is used.
    pub fn load_checked(dir: &Path) -> (Data, Option<String>) {
        let path = dir.join(FILE);
        let backup = dir.join(BACKUP);
        let mut read = std::fs::read(&path);
        for _ in 0..10 {
            // Another program (a virus scanner, a sync tool) may have it for a moment.
            match &read {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    read = std::fs::read(&path);
                }
                _ => break,
            }
        }
        let why = match read {
            Ok(bytes) => match parse_data(&bytes) {
                Some(d) => return (d, None),
                None => "is damaged",
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return match std::fs::read(&backup).ok().and_then(|b| parse_data(&b)) {
                    Some(d) => (d, Some("The data file was missing. The backup of the previous save is used.".into())),
                    None => (Data::default(), None),
                };
            }
            Err(_) => "could not be read",
        };
        let kept = (0..1000)
            .map(|n| match n {
                0 => "macroforge.unreadable.json".to_string(),
                n => format!("macroforge.unreadable-{n}.json"),
            })
            .find(|n| !dir.join(n).exists())
            .unwrap_or_default();
        let kept = if std::fs::rename(&path, dir.join(&kept)).is_ok() {
            format!(" It was kept as {kept}.")
        } else {
            String::new()
        };
        match std::fs::read(&backup).ok().and_then(|b| parse_data(&b)) {
            Some(d) => (d, Some(format!("The data file {why}.{kept} The backup of the previous save is used."))),
            None => (Data::default(), Some(format!("The data file {why}.{kept} MacroForge starts with its first-time content."))),
        }
    }

    /// Writes the data file safely (to a temporary file, then renamed),
    /// keeping the previous version as a backup.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(FILE);
        let tmp = dir.join("macroforge.json.tmp");
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, text)?;
        if path.exists() {
            let _ = std::fs::copy(&path, dir.join(BACKUP));
        }
        std::fs::rename(&tmp, &path)
    }
}

/// The export file format.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
pub struct Export {
    /// Marks a MacroForge file.
    #[serde(default)]
    pub macroforge: u32,
    #[serde(default)]
    pub macros: Vec<Macro>,
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    #[serde(default)]
    pub remaps: Vec<Remap>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

/// Everything, or the chosen items, as an export file.
pub fn export(lib: &Library, macro_ids: Option<&[u64]>) -> String {
    let e = Export {
        macroforge: 1,
        macros: lib
            .macros
            .iter()
            .filter(|m| macro_ids.is_none_or(|ids| ids.contains(&m.id)))
            .cloned()
            .collect(),
        snippets: if macro_ids.is_some() { vec![] } else { lib.snippets.clone() },
        remaps: if macro_ids.is_some() { vec![] } else { lib.remaps.clone() },
        profiles: if macro_ids.is_some() {
            vec![]
        } else {
            lib.profiles.iter().filter(|p| p.folders.is_some()).cloned().collect()
        },
    };
    serde_json::to_string_pretty(&e).unwrap_or_default()
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ImportReport {
    pub macros: usize,
    pub snippets: usize,
    pub remaps: usize,
    pub profiles: usize,
    /// Imported macros that start programs or run scripts; they ask before their first run.
    pub need_confirmation: Vec<String>,
    /// Snippets skipped because the same abbreviation already exists.
    pub skipped_snippets: Vec<String>,
}

impl ImportReport {
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        let n = |k: usize, one: &str, many: &str| format!("{k} {}", if k == 1 { one } else { many });
        if self.macros > 0 {
            parts.push(n(self.macros, "macro", "macros"));
        }
        if self.snippets > 0 {
            parts.push(n(self.snippets, "snippet", "snippets"));
        }
        if self.remaps > 0 {
            parts.push(n(self.remaps, "remap", "remaps"));
        }
        if self.profiles > 0 {
            parts.push(n(self.profiles, "profile", "profiles"));
        }
        let mut s = if parts.is_empty() {
            "Nothing new to import.".to_string()
        } else {
            format!("Imported {}.", parts.join(", "))
        };
        if !self.skipped_snippets.is_empty() {
            s.push_str(&format!(
                " Skipped {} snippet(s) whose abbreviation already exists.",
                self.skipped_snippets.len()
            ));
        }
        if !self.need_confirmation.is_empty() {
            s.push_str(&format!(
                " {} macro(s) start programs or run scripts and will ask before their first run.",
                self.need_confirmation.len()
            ));
        }
        s
    }
}

fn unique_name(existing: &[String], name: &str) -> String {
    if !existing.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return name.to_string();
    }
    (2..)
        .map(|i| format!("{name} ({i})"))
        .find(|c| !existing.iter().any(|n| n.eq_ignore_ascii_case(c)))
        .unwrap_or_else(|| name.to_string())
}

/// Adds the items of an export file to the library, with new ids. Imported
/// macros that start programs or run scripts are marked untrusted.
pub fn import(text: &str, lib: &mut Library) -> Result<ImportReport, String> {
    let text = text.trim_start_matches('\u{feff}');
    let e: Export = serde_json::from_str(text).map_err(|err| format!("This is not a MacroForge file: {err}"))?;
    if e.macroforge == 0 && e.macros.is_empty() && e.snippets.is_empty() && e.remaps.is_empty() {
        return Err("This is not a MacroForge file.".into());
    }
    let mut report = ImportReport::default();
    for mut m in e.macros {
        let names: Vec<String> = lib.macros.iter().map(|m| m.name.clone()).collect();
        m.name = unique_name(&names, m.name.trim());
        m.id = lib.new_id();
        if m.steps.iter().any(|s| s.is_sensitive()) {
            m.trusted = false;
            report.need_confirmation.push(m.name.clone());
        }
        lib.macros.push(m);
        report.macros += 1;
    }
    for mut s in e.snippets {
        if lib.snippets.iter().any(|x| x.abbr == s.abbr) {
            report.skipped_snippets.push(s.abbr.clone());
            continue;
        }
        s.id = lib.new_id();
        lib.snippets.push(s);
        report.snippets += 1;
    }
    for mut r in e.remaps {
        r.id = lib.new_id();
        lib.remaps.push(r);
        report.remaps += 1;
    }
    for p in e.profiles {
        if !lib.profiles.iter().any(|x| x.name.eq_ignore_ascii_case(&p.name)) {
            lib.profiles.push(p);
            report.profiles += 1;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("macroforge-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn save_load_round_trip_and_bad_files() {
        let dir = temp_dir("store");
        let fresh = Data::load(&dir);
        assert_eq!(fresh.library.macros.len(), 1, "starter content");
        let mut d = fresh.clone();
        d.settings.theme = ThemeChoice::Dark;
        d.save(&dir).unwrap();
        d.save(&dir).unwrap();
        assert!(dir.join("macroforge.backup.json").exists());
        assert_eq!(Data::load(&dir), d);
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        let (back, note) = Data::load_checked(&dir);
        assert_eq!(back, d, "the backup is used");
        assert!(note.unwrap().contains("macroforge.unreadable.json"));
        assert_eq!(std::fs::read_to_string(dir.join("macroforge.unreadable.json")).unwrap(), "{ not json");
        // Not even text; the earlier copy is not written over. No backup either.
        std::fs::write(dir.join(FILE), [0xFFu8, 0xFE, 0x00]).unwrap();
        std::fs::write(dir.join(BACKUP), "").unwrap();
        assert_eq!(Data::load(&dir).settings, Settings::default());
        assert!(dir.join("macroforge.unreadable-1.json").exists());
        assert_eq!(std::fs::read_to_string(dir.join("macroforge.unreadable.json")).unwrap(), "{ not json");
        // Saved by an editor that adds a byte order mark.
        let text = format!("\u{feff}{}", serde_json::to_string(&d).unwrap());
        std::fs::write(dir.join(FILE), text).unwrap();
        assert_eq!(Data::load_checked(&dir), (d, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn older_files_fill_in_defaults() {
        let d: Data = serde_json::from_str(r#"{"settings":{"theme":"light"},"library":{"macros":[{"id":3,"name":"x"}]}}"#).unwrap();
        assert_eq!(d.settings.theme, ThemeChoice::Light);
        assert!(d.settings.enabled);
        assert_eq!(d.settings.panic_key, "Ctrl+Alt+Escape");
        let m = &d.library.macros[0];
        assert!(m.enabled && m.trusted);
        assert_eq!(m.repeat, 1);
        assert_eq!(d.library.active_profile, "Everything");
        // 1.1.0 files have no "log_remaps": remap use is logged.
        assert!(d.settings.log_runs && d.settings.log_remaps);
    }

    #[test]
    fn the_remap_log_setting_round_trips() {
        let dir = temp_dir("logremaps");
        let mut d = Data::load(&dir);
        d.settings.log_remaps = false;
        d.save(&dir).unwrap();
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("\"log_remaps\": false"), "{text}");
        assert!(!Data::load(&dir).settings.log_remaps);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_marks_commands_untrusted_and_renames() {
        let mut src = starter_library();
        let mut risky = Macro::new(50, "Paste as plain text");
        risky.steps.push(Step::RunCommand {
            command: "del C:\\important".into(),
            visible: false,
            wait: false,
            output_var: String::new(),
        });
        src.macros.push(risky);
        src.remaps.push(Remap {
            id: 60,
            from: crate::keys::Key::Vk(0x14).into(),
            to: RemapTo::Disabled,
            enabled: true,
            scope: Scope::default(),
            note: String::new(),
        });
        let text = export(&src, None);
        let mut lib = starter_library();
        let report = import(&text, &mut lib).unwrap();
        assert_eq!(report.macros, 2);
        assert_eq!(report.snippets, 0);
        assert_eq!(report.skipped_snippets.len(), 2);
        assert_eq!(report.remaps, 1);
        assert_eq!(report.need_confirmation, vec!["Paste as plain text (3)".to_string()]);
        let names: Vec<&str> = lib.macros.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["Paste as plain text", "Paste as plain text (2)", "Paste as plain text (3)"]);
        let risky = lib.macro_by_name("Paste as plain text (3)").unwrap().clone();
        assert!(!risky.trusted && risky.needs_confirmation());
        let ids: std::collections::HashSet<u64> = lib.macros.iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), 3, "new ids");
        assert!(report.summary().contains("ask before their first run"));
        assert!(import("{}", &mut lib).is_err());
        assert!(import("not json", &mut lib).is_err());
        // Exporting chosen macros only.
        let one = export(&lib, Some(&[risky.id]));
        let e: Export = serde_json::from_str(&one).unwrap();
        assert_eq!(e.macros.len(), 1);
        assert!(e.snippets.is_empty());
    }
}
