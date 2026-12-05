//! Key remapping in the low-level hook: one key becomes another key, a
//! shortcut, or nothing. Pure logic; the hook sends what it returns.

use crate::keys::{parse_send, Key, SendPart, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use crate::matcher::Event;
use crate::model::{AppInfo, Remap, RemapTo, Scope};
use std::collections::HashMap;

#[derive(Clone, Debug)]
enum Target {
    Key(Key),
    Shortcut(Vec<SendPart>),
    Off,
}

#[derive(Clone, Debug)]
struct Entry {
    from: Key,
    to: Target,
    scope: Scope,
}

#[derive(Default)]
pub struct Remapper {
    entries: Vec<Entry>,
    /// Keys being held that were remapped, and to what (so that the release
    /// goes to the same target even if another app came to the front).
    active: HashMap<Key, Target>,
}

/// The events that press a shortcut once: modifiers down, keys, modifiers up.
pub fn shortcut_events(parts: &[SendPart]) -> Vec<Event> {
    let mut out = Vec::new();
    for part in parts {
        match *part {
            SendPart::Press { chord, times } => {
                let mods: Vec<Key> = [
                    (MOD_CTRL, Key::Vk(0xA2)),
                    (MOD_ALT, Key::Vk(0xA4)),
                    (MOD_SHIFT, Key::Vk(0xA0)),
                    (MOD_WIN, Key::Vk(0x5B)),
                ]
                .iter()
                .filter(|(f, _)| chord.mods & f != 0)
                .map(|(_, k)| *k)
                .collect();
                for _ in 0..times.max(1) {
                    for m in &mods {
                        out.push(Event::down(*m));
                    }
                    out.push(Event::down(chord.key));
                    if !chord.key.is_wheel() {
                        out.push(Event::up(chord.key));
                    }
                    for m in mods.iter().rev() {
                        out.push(Event::up(*m));
                    }
                }
            }
            SendPart::Down(k) => out.push(Event::down(k)),
            SendPart::Up(k) => out.push(Event::up(k)),
        }
    }
    out
}

impl Remapper {
    pub fn new(remaps: &[Remap]) -> Remapper {
        let mut r = Remapper::default();
        r.set(remaps);
        r
    }

    /// Replaces the remaps. Remaps whose shortcut does not parse are left out.
    pub fn set(&mut self, remaps: &[Remap]) {
        self.entries = remaps
            .iter()
            .filter(|r| r.enabled && !r.from.is_wheel())
            .filter_map(|r| {
                let to = match &r.to {
                    RemapTo::Key(k) => Target::Key(*k),
                    RemapTo::Shortcut(s) => Target::Shortcut(parse_send(s).ok()?),
                    RemapTo::Disabled => Target::Off,
                };
                Some(Entry {
                    from: r.from,
                    to,
                    scope: r.scope.clone(),
                })
            })
            .collect();
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether any remap starts from a mouse button (the mouse hook needs to look).
    pub fn uses_mouse(&self) -> bool {
        self.entries.iter().any(|e| e.from.is_mouse())
    }

    /// `None`: not remapped, let it through. `Some(events)`: swallow the
    /// original and send these instead.
    pub fn on_event(&mut self, ev: Event, app: &AppInfo) -> Option<Vec<Event>> {
        if ev.down {
            if let Some(target) = self.active.get(&ev.key) {
                // Auto-repeat of a remapped key.
                return Some(match target {
                    Target::Key(k) => vec![Event::down(*k)],
                    Target::Shortcut(parts) => shortcut_events(parts),
                    Target::Off => vec![],
                });
            }
            // The most specific scope wins.
            let entry = self
                .entries
                .iter()
                .filter(|e| e.from == ev.key && e.scope.allows(app))
                .max_by_key(|e| e.scope.specificity())?;
            let target = entry.to.clone();
            let out = match &target {
                Target::Key(k) => vec![Event::down(*k)],
                Target::Shortcut(parts) => shortcut_events(parts),
                Target::Off => vec![],
            };
            self.active.insert(ev.key, target);
            Some(out)
        } else {
            let target = self.active.remove(&ev.key)?;
            Some(match target {
                Target::Key(k) => vec![Event::up(k)],
                _ => vec![],
            })
        }
    }

    /// Whether this key was pressed through a remap and not released yet:
    /// its release must still go to the target, even if remaps were switched
    /// off or MacroForge was paused in between.
    pub fn is_held(&self, key: Key) -> bool {
        self.active.contains_key(&key)
    }

    /// Whether a mouse button is held through a remap (the mouse hook must
    /// stay to see its release).
    pub fn holds_mouse(&self) -> bool {
        self.active.keys().any(|k| k.is_mouse())
    }

    /// The keys currently held down through a remap (released on panic).
    pub fn held_targets(&self) -> Vec<Key> {
        self.active
            .values()
            .filter_map(|t| match t {
                Target::Key(k) => Some(*k),
                _ => None,
            })
            .collect()
    }

    pub fn reset(&mut self) {
        self.active.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPS: Key = Key::Vk(0x14);
    const LCTRL: Key = Key::Vk(0xA2);
    const INS: Key = Key::Vk(0x2D);

    fn remap(id: u64, from: Key, to: RemapTo) -> Remap {
        Remap {
            id,
            from,
            to,
            enabled: true,
            scope: Scope::default(),
            note: String::new(),
        }
    }

    fn app(exe: &str) -> AppInfo {
        AppInfo::new(exe, "")
    }

    #[test]
    fn key_to_key_held_and_released() {
        let mut r = Remapper::new(&[remap(1, CAPS, RemapTo::Key(LCTRL))]);
        let a = app("x.exe");
        assert_eq!(r.on_event(Event::down(CAPS), &a), Some(vec![Event::down(LCTRL)]));
        assert_eq!(r.held_targets(), vec![LCTRL]);
        assert_eq!(r.on_event(Event::down(CAPS), &a), Some(vec![Event::down(LCTRL)]));
        assert_eq!(r.on_event(Event::up(CAPS), &a), Some(vec![Event::up(LCTRL)]));
        assert_eq!(r.on_event(Event::down(Key::Vk(0x41)), &a), None);
        assert_eq!(r.on_event(Event::up(Key::Vk(0x41)), &a), None);
    }

    #[test]
    fn disabled_and_shortcut() {
        let mut r = Remapper::new(&[
            remap(1, INS, RemapTo::Disabled),
            remap(2, Key::MouseX1, RemapTo::Shortcut("Ctrl+Shift+T".into())),
        ]);
        let a = app("x.exe");
        assert_eq!(r.on_event(Event::down(INS), &a), Some(vec![]));
        assert_eq!(r.on_event(Event::up(INS), &a), Some(vec![]));
        let evs = r.on_event(Event::down(Key::MouseX1), &a).unwrap();
        assert_eq!(evs.len(), 6);
        assert_eq!(evs[0], Event::down(LCTRL));
        assert_eq!(evs[2], Event::down(Key::Vk(0x54)));
        assert_eq!(evs[5], Event::up(LCTRL));
        assert_eq!(r.on_event(Event::up(Key::MouseX1), &a), Some(vec![]));
        assert!(r.uses_mouse());
    }

    #[test]
    fn per_app_remaps_and_release_after_focus_change() {
        let mut only = remap(1, CAPS, RemapTo::Key(Key::Vk(0x1B)));
        only.scope = Scope::only(&["game.exe"]);
        let mut r = Remapper::new(&[only, remap(2, CAPS, RemapTo::Disabled)]);
        assert_eq!(
            r.on_event(Event::down(CAPS), &app("game.exe")),
            Some(vec![Event::down(Key::Vk(0x1B))])
        );
        // Released in another app: still goes to Escape.
        assert_eq!(
            r.on_event(Event::up(CAPS), &app("notepad.exe")),
            Some(vec![Event::up(Key::Vk(0x1B))])
        );
        assert_eq!(r.on_event(Event::down(CAPS), &app("notepad.exe")), Some(vec![]));
    }

    #[test]
    fn bad_shortcuts_and_disabled_entries_are_ignored() {
        let mut bad = remap(1, CAPS, RemapTo::Shortcut("Ctrl+Nope".into()));
        bad.enabled = true;
        let mut off = remap(2, INS, RemapTo::Disabled);
        off.enabled = false;
        let r = Remapper::new(&[bad, off]);
        assert!(r.is_empty());
    }

    #[test]
    fn shortcut_repeat_count() {
        let parts = parse_send("Tab*2").unwrap();
        assert_eq!(shortcut_events(&parts).len(), 4);
    }
}
