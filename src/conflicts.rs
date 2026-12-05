//! Hotkey conflicts: two of your own hotkeys on the same keys, hotkeys that
//! take over a Windows shortcut, and hotkeys another running program has
//! already registered (found by briefly trying to register them).

use crate::keys::{normalized_for_compare, parse_chord, windows_shortcut, Chord, Hotkey, PressKind};
use crate::model::{Library, Scope, ScopeMode};
use crate::store::Settings;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Two or more of your hotkeys share keys where both apply.
    Duplicate,
    /// A Windows or common app shortcut (the meaning is given).
    Windows(String),
    /// Another program has registered this shortcut.
    OtherProgram,
    /// The panic key or another MacroForge key.
    Reserved(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Conflict {
    pub keys: String,
    pub kind: Kind,
    /// The macros (or settings) involved.
    pub items: Vec<String>,
}

impl Conflict {
    pub fn describe(&self) -> String {
        match &self.kind {
            Kind::Duplicate => format!("{} is used by {}", self.keys, self.items.join(" and ")),
            Kind::Windows(what) => format!(
                "{} is a Windows shortcut ({what}); {} takes it over",
                self.keys,
                self.items.join(", ")
            ),
            Kind::OtherProgram => format!(
                "{} is registered by another running program; {} takes it over while MacroForge runs",
                self.keys,
                self.items.join(", ")
            ),
            Kind::Reserved(what) => format!("{} is MacroForge's {what}; {} cannot use it", self.keys, self.items.join(", ")),
        }
    }
}

/// Whether two scopes can both apply to the same app.
pub fn scopes_overlap(a: &Scope, b: &Scope) -> bool {
    use ScopeMode::*;
    match (a.mode, b.mode) {
        // A per-app hotkey deliberately overrides an everywhere one.
        (OnlyIn, Everywhere) | (Everywhere, OnlyIn) | (OnlyIn, NotIn) | (NotIn, OnlyIn) => false,
        (OnlyIn, OnlyIn) => a
            .apps
            .iter()
            .any(|x| b.apps.iter().any(|y| x.trim().eq_ignore_ascii_case(y.trim()))),
        _ => true,
    }
}

fn first_chord(h: &Hotkey) -> Option<Chord> {
    h.chords().ok().and_then(|c| c.first().copied()).map(|c| normalized_for_compare(&c))
}

/// Finds conflicts. `taken_elsewhere` says whether another program holds a
/// chord (the real check tries to register it for a moment).
pub fn find(lib: &Library, settings: &Settings, taken_elsewhere: &dyn Fn(&Chord) -> bool) -> Vec<Conflict> {
    struct Item<'a> {
        name: &'a str,
        hotkey: &'a Hotkey,
        scope: &'a Scope,
        chords: Vec<Chord>,
    }
    let mut items: Vec<Item> = Vec::new();
    for m in lib.active_macros() {
        for h in m.hotkeys() {
            if let Ok(chords) = h.chords() {
                items.push(Item {
                    name: &m.name,
                    hotkey: h,
                    scope: &m.scope,
                    chords: chords.iter().map(normalized_for_compare).collect(),
                });
            }
        }
    }
    let mut out: Vec<Conflict> = Vec::new();

    // Your own hotkeys against each other.
    for i in 0..items.len() {
        for j in i + 1..items.len() {
            let (a, b) = (&items[i], &items[j]);
            let same_keys = a.chords == b.chords
                || (a.chords.len() != b.chords.len() && a.chords[0] == b.chords[0] && {
                    // A single chord that is also the start of a sequence: the
                    // single one always wins, so the sequence can never fire.
                    a.chords.len() == 1 || b.chords.len() == 1
                });
            let kinds_clash = a.hotkey.press == b.hotkey.press
                || matches!((a.hotkey.press, b.hotkey.press), (PressKind::DoubleTap, _) | (_, PressKind::DoubleTap));
            if same_keys && kinds_clash && scopes_overlap(a.scope, b.scope) {
                let keys = a.hotkey.describe();
                if let Some(c) = out.iter_mut().find(|c| c.kind == Kind::Duplicate && c.keys == keys) {
                    for n in [a.name, b.name] {
                        if !c.items.iter().any(|x| x == n) {
                            c.items.push(n.to_string());
                        }
                    }
                } else {
                    out.push(Conflict {
                        keys,
                        kind: Kind::Duplicate,
                        items: vec![a.name.to_string(), b.name.to_string()],
                    });
                }
            }
        }
    }

    // MacroForge's own keys.
    let reserved: Vec<(Option<Chord>, &str)> = vec![
        (parse_chord(&settings.panic_key).ok().map(|c| normalized_for_compare(&c)), "stop key"),
        (parse_chord(&settings.picker_hotkey).ok().map(|c| normalized_for_compare(&c)), "snippet picker key"),
        (parse_chord(&settings.toggle_hotkey).ok().map(|c| normalized_for_compare(&c)), "on / off key"),
    ];
    for it in &items {
        for (chord, what) in &reserved {
            if chord.is_some() && Some(it.chords[0]) == *chord {
                out.push(Conflict {
                    keys: it.hotkey.describe(),
                    kind: Kind::Reserved(what.to_string()),
                    items: vec![it.name.to_string()],
                });
            }
        }
    }

    // Windows shortcuts and other programs.
    for it in &items {
        let Some(first) = first_chord(it.hotkey) else { continue };
        if it.hotkey.pass_through {
            continue;
        }
        if let Some(what) = windows_shortcut(&first) {
            out.push(Conflict {
                keys: it.hotkey.describe(),
                kind: Kind::Windows(what.to_string()),
                items: vec![it.name.to_string()],
            });
        } else if !first.key.is_mouse() && first.prefix.is_none() && first.mods != 0 && taken_elsewhere(&first) {
            out.push(Conflict {
                keys: it.hotkey.describe(),
                kind: Kind::OtherProgram,
                items: vec![it.name.to_string()],
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Macro, Trigger};

    fn mac(id: u64, name: &str, keys: &str, scope: Scope) -> Macro {
        let mut m = Macro::new(id, name);
        m.triggers.push(Trigger::Hotkey { hotkey: Hotkey::new(keys) });
        m.scope = scope;
        m
    }

    #[test]
    fn finds_each_kind() {
        let mut lib = Library::default();
        lib.macros.push(mac(1, "A", "Ctrl+Alt+K", Scope::default()));
        lib.macros.push(mac(2, "B", "ctrl+alt+k", Scope::default()));
        lib.macros.push(mac(3, "C", "Ctrl+Alt+K", Scope::only(&["word.exe"])));
        lib.macros.push(mac(4, "D", "Win+E", Scope::default()));
        lib.macros.push(mac(5, "E", "Ctrl+Alt+Escape", Scope::default()));
        lib.macros.push(mac(6, "F", "Ctrl+Shift+F12", Scope::default()));
        lib.macros.push(mac(7, "G", "Ctrl+Alt+K, Ctrl+Alt+L", Scope::default()));
        let busy = parse_chord("Ctrl+Shift+F12").unwrap();
        let found = find(&lib, &Settings::default(), &|c| *c == busy);
        let dup = found.iter().find(|c| c.kind == Kind::Duplicate).unwrap();
        assert_eq!(dup.items, vec!["A", "B", "G"]);
        assert!(found.iter().any(|c| matches!(&c.kind, Kind::Windows(w) if w.contains("Explorer"))));
        assert!(found.iter().any(|c| matches!(&c.kind, Kind::Reserved(w) if w == "stop key")));
        assert!(found.iter().any(|c| c.kind == Kind::OtherProgram && c.items == vec!["F"]));
        assert!(!found.iter().any(|c| c.items.contains(&"C".to_string())));
        for c in &found {
            assert!(!c.describe().is_empty());
        }
    }

    #[test]
    fn scope_overlap_rules() {
        let every = Scope::default();
        let word = Scope::only(&["word.exe"]);
        let word2 = Scope::only(&["WORD.EXE", "x.exe"]);
        let pad = Scope::only(&["notepad.exe"]);
        assert!(scopes_overlap(&every, &every));
        assert!(!scopes_overlap(&every, &word));
        assert!(scopes_overlap(&word, &word2));
        assert!(!scopes_overlap(&word, &pad));
    }
}
