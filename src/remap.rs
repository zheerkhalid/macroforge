//! Key remapping in the low-level hook: one key, or a shortcut such as the
//! Copilot key (Win+Shift+F23), becomes another key, a shortcut, or nothing.
//! Pure logic; the hook sends what it returns.
//!
//! A shortcut used as the source works like this: the modifiers of the
//! shortcut have already reached the apps when its key goes down, so they
//! are released for the apps (with a harmless key first, so that letting go
//! of Win or Alt does not open the Start menu or a menu bar), the target is
//! pressed, and the real release of those modifiers is later kept from the
//! apps. Other modifiers held at the same time stay down, so Copilot key
//! mapped to Ctrl with Shift held gives Ctrl+Shift.

use crate::keys::{modifier_of_vk, parse_send, Key, SendPart, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use crate::matcher::Event;
use crate::model::{AppInfo, Remap, RemapFrom, RemapTo, Scope};
use std::collections::HashMap;

/// An unassigned key code, pressed before Win or Alt is released for the
/// apps so that the Start menu or a menu bar does not open.
pub const MASK_VK: u16 = 0xE8;

#[derive(Clone, Debug)]
enum Target {
    Key(Key),
    Shortcut(Vec<SendPart>),
    Off,
}

impl Target {
    fn press(&self) -> Vec<Event> {
        match self {
            Target::Key(k) => vec![Event::down(*k)],
            Target::Shortcut(parts) => shortcut_events(parts),
            Target::Off => vec![],
        }
    }

    fn release(&self) -> Vec<Event> {
        match self {
            Target::Key(k) => vec![Event::up(*k)],
            _ => vec![],
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    id: u64,
    from: RemapFrom,
    to: Target,
    scope: Scope,
}

#[derive(Clone, Debug)]
struct Active {
    target: Target,
    /// Started from a shortcut (its modifiers are hidden from the apps).
    shortcut: bool,
}

#[derive(Default)]
pub struct Remapper {
    entries: Vec<Entry>,
    /// Keys being held that were remapped, and to what (so that the release
    /// goes to the same target even if another app came to the front).
    active: HashMap<Key, Active>,
    /// Modifier keys physically held now, in the order they went down.
    physical: Vec<u16>,
    /// Modifier keys physically held that the apps see as released: a
    /// shortcut remap let go of them for its target. Their real release is
    /// kept from the apps.
    hidden: Vec<u16>,
    /// The remap whose source was just pressed (a new press, not an
    /// auto-repeat), for the log. Taken by the hook after each event.
    fired: Option<u64>,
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

    /// Replaces the remaps. Remaps whose shortcut does not parse, and
    /// shortcut sources whose key is itself a modifier, are left out.
    pub fn set(&mut self, remaps: &[Remap]) {
        self.entries = remaps
            .iter()
            .filter(|r| r.enabled && !r.from.key.is_wheel())
            .filter(|r| r.from.mods == 0 || r.from.key.modifier() == 0)
            .filter_map(|r| {
                let to = match &r.to {
                    RemapTo::Key(k) => Target::Key(*k),
                    RemapTo::Shortcut(s) => Target::Shortcut(parse_send(s).ok()?),
                    RemapTo::Disabled => Target::Off,
                };
                Some(Entry {
                    id: r.id,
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
        self.entries.iter().any(|e| e.from.key.is_mouse())
    }

    /// Follows the physical modifier keys. The hook calls this for every
    /// keyboard event that MacroForge did not send itself, before
    /// [`Remapper::on_event`], whatever else happens to the event.
    pub fn observe(&mut self, ev: Event) {
        let Key::Vk(vk) = ev.key else { return };
        if modifier_of_vk(vk) == 0 {
            return;
        }
        if ev.down {
            if !self.physical.contains(&vk) {
                self.physical.push(vk);
            }
        } else {
            self.physical.retain(|v| *v != vk);
        }
    }

    /// The modifiers physically held now (other than `key` itself).
    fn physical_mods(&self, key: Key) -> u8 {
        self.physical
            .iter()
            .filter(|vk| Key::Vk(**vk) != key)
            .fold(0, |m, vk| m | modifier_of_vk(*vk))
    }

    /// `None`: not remapped, let it through. `Some(events)`: swallow the
    /// original and send these instead.
    pub fn on_event(&mut self, ev: Event, app: &AppInfo) -> Option<Vec<Event>> {
        if let Key::Vk(vk) = ev.key {
            if let Some(i) = self.hidden.iter().position(|h| *h == vk) {
                self.hidden.remove(i);
                if !ev.down {
                    // The apps saw this modifier go up already.
                    return Some(vec![]);
                }
                // Pressed again although its release was not seen: treat it
                // as a new press.
            }
        }
        if !ev.down {
            let a = self.active.remove(&ev.key)?;
            return Some(a.target.release());
        }
        if let Some(a) = self.active.get(&ev.key) {
            // Auto-repeat of a remapped key.
            return Some(a.target.press());
        }
        let held = self.physical_mods(ev.key);
        // A shortcut beats a lone key, then the most specific scope wins.
        let Some(entry) = self
            .entries
            .iter()
            .filter(|e| e.from.key == ev.key && e.from.mods & !held == 0 && e.scope.allows(app))
            .max_by_key(|e| (e.from.mods.count_ones(), e.scope.specificity()))
        else {
            return self.restore_before(ev);
        };
        let target = entry.to.clone();
        let mods = entry.from.mods;
        self.fired = Some(entry.id);
        let mut out = Vec::new();
        if mods != 0 {
            out.extend(self.hide_modifiers(mods));
        }
        out.extend(target.press());
        self.active.insert(ev.key, Active { target, shortcut: mods != 0 });
        Some(out)
    }

    /// Releases, for the apps, the modifier keys that make up a shortcut
    /// source: for each modifier the key of that kind pressed last (so that
    /// a second Shift held by hand stays down). A harmless key goes first
    /// when Win or Alt is released, so that the Start menu or a menu bar does
    /// not open.
    fn hide_modifiers(&mut self, mods: u8) -> Vec<Event> {
        let mut release: Vec<u16> = Vec::new();
        for flag in [MOD_CTRL, MOD_ALT, MOD_SHIFT, MOD_WIN] {
            if mods & flag == 0 || self.hidden.iter().any(|h| modifier_of_vk(*h) == flag) {
                continue;
            }
            if let Some(vk) = self.physical.iter().rev().find(|vk| modifier_of_vk(**vk) == flag) {
                release.push(*vk);
            }
        }
        // Let go in the reverse order of pressing (Shift, then Win).
        release.sort_by_key(|vk| std::cmp::Reverse(self.physical.iter().position(|p| p == vk)));
        let mut out = Vec::new();
        if release.iter().any(|vk| modifier_of_vk(*vk) & (MOD_WIN | MOD_ALT) != 0) {
            out.push(Event::down(Key::Vk(MASK_VK)));
            out.push(Event::up(Key::Vk(MASK_VK)));
        }
        for vk in release {
            out.push(Event::up(Key::Vk(vk)));
            self.hidden.push(vk);
        }
        out
    }

    /// An ordinary key pressed while modifiers of a finished shortcut remap
    /// are still held by hand: give those modifiers back to the apps first,
    /// so that Ctrl+Alt+K still works after Ctrl+Alt+J was remapped.
    fn restore_before(&mut self, ev: Event) -> Option<Vec<Event>> {
        if self.hidden.is_empty() || ev.key.is_mouse() || ev.key.modifier() != 0 || self.active.values().any(|a| a.shortcut) {
            return None;
        }
        // Pressed again in the order they were pressed by hand.
        let mut back = std::mem::take(&mut self.hidden);
        back.sort_by_key(|vk| self.physical.iter().position(|p| p == vk));
        let mut out: Vec<Event> = back.into_iter().map(|vk| Event::down(Key::Vk(vk))).collect();
        out.push(ev);
        Some(out)
    }

    /// Whether this key was pressed through a remap and not released yet
    /// (or is a modifier hidden by a shortcut remap): its release must still
    /// go through the remapper, even if remaps were switched off or
    /// MacroForge was paused in between.
    pub fn is_held(&self, key: Key) -> bool {
        self.active.contains_key(&key) || key.vk().is_some_and(|vk| self.hidden.contains(&vk))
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
            .filter_map(|a| match a.target {
                Target::Key(k) => Some(k),
                _ => None,
            })
            .collect()
    }

    /// The remap that a new press (not an auto-repeat) just went through, once.
    pub fn take_fired(&mut self) -> Option<u64> {
        self.fired.take()
    }

    /// Forgets everything held (after the stop key, or when the PC is
    /// unlocked: keys let go of on the lock screen are never seen).
    pub fn reset(&mut self) {
        self.active.clear();
        self.hidden.clear();
        self.physical.clear();
        self.fired = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::MOD_CTRL;

    const CAPS: Key = Key::Vk(0x14);
    const LCTRL: Key = Key::Vk(0xA2);
    const INS: Key = Key::Vk(0x2D);

    fn remap(id: u64, from: Key, to: RemapTo) -> Remap {
        Remap {
            id,
            from: from.into(),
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
    fn only_a_new_press_counts_as_a_use() {
        let mut r = Remapper::new(&[remap(4, CAPS, RemapTo::Key(LCTRL))]);
        let a = app("x.exe");
        r.on_event(Event::down(CAPS), &a);
        assert_eq!(r.take_fired(), Some(4));
        assert_eq!(r.take_fired(), None, "taken once");
        // Auto-repeat and release are not new uses.
        r.on_event(Event::down(CAPS), &a);
        r.on_event(Event::down(CAPS), &a);
        r.on_event(Event::up(CAPS), &a);
        assert_eq!(r.take_fired(), None);
        // Other keys are never reported.
        r.on_event(Event::down(Key::Vk(0x41)), &a);
        assert_eq!(r.take_fired(), None);
        r.on_event(Event::down(CAPS), &a);
        assert_eq!(r.take_fired(), Some(4));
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

    // ---- Shortcut sources: the Copilot key (Win+Shift+F23) ----

    const LWIN: Key = Key::Vk(0x5B);
    const LSHIFT: Key = Key::Vk(0xA0);
    const RSHIFT: Key = Key::Vk(0xA1);
    const F23: Key = Key::Vk(0x86);
    const C: Key = Key::Vk(0x43);
    const MASK: Key = Key::Vk(MASK_VK);

    /// What the hook does: observe every physical event, then ask.
    fn feed(r: &mut Remapper, ev: Event) -> Option<Vec<Event>> {
        r.observe(ev);
        r.on_event(ev, &app("x.exe"))
    }

    fn copilot_to(to: RemapTo) -> Remapper {
        let mut rm = remap(1, CAPS, to);
        rm.from = RemapFrom::COPILOT;
        Remapper::new(&[rm])
    }

    fn press_copilot(r: &mut Remapper) -> Option<Vec<Event>> {
        assert_eq!(feed(r, Event::down(LWIN)), None, "Win reaches the apps until F23 shows it is the Copilot key");
        assert_eq!(feed(r, Event::down(LSHIFT)), None);
        feed(r, Event::down(F23))
    }

    #[test]
    fn copilot_key_becomes_left_ctrl_without_leaking_win_or_shift() {
        let mut r = copilot_to(RemapTo::Key(LCTRL));
        // Down: a harmless key, Shift and Win released for the apps, Ctrl down.
        assert_eq!(
            press_copilot(&mut r),
            Some(vec![Event::down(MASK), Event::up(MASK), Event::up(LSHIFT), Event::up(LWIN), Event::down(LCTRL)])
        );
        assert_eq!(r.held_targets(), vec![LCTRL]);
        // Key repeat: Ctrl repeats, nothing else.
        assert_eq!(feed(&mut r, Event::down(F23)), Some(vec![Event::down(LCTRL)]));
        assert_eq!(feed(&mut r, Event::down(F23)), Some(vec![Event::down(LCTRL)]));
        // C pressed while the Copilot key is held: goes through as is, so the
        // apps see Ctrl+C (Win and Shift are not given back).
        assert_eq!(feed(&mut r, Event::down(C)), None);
        assert_eq!(feed(&mut r, Event::up(C)), None);
        // A mouse click with Ctrl held is not touched either.
        assert_eq!(feed(&mut r, Event::down(Key::MouseLeft)), None);
        assert_eq!(feed(&mut r, Event::up(Key::MouseLeft)), None);
        // Release in the order the keyboard sends it: F23, Shift, Win.
        assert_eq!(feed(&mut r, Event::up(F23)), Some(vec![Event::up(LCTRL)]));
        assert!(r.is_held(LSHIFT) && r.is_held(LWIN));
        // The real Shift and Win releases are kept from the apps: they saw
        // them go up already, and Win up must not open the Start menu.
        assert_eq!(feed(&mut r, Event::up(LSHIFT)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LWIN)), Some(vec![]));
        assert!(!r.is_held(LWIN));
        assert!(r.held_targets().is_empty());
        // Win on its own works normally afterwards (Start menu, Win+E …).
        assert_eq!(feed(&mut r, Event::down(LWIN)), None);
        assert_eq!(feed(&mut r, Event::up(LWIN)), None);
        // F23 alone is not the Copilot key.
        assert_eq!(feed(&mut r, Event::down(F23)), None);
        assert_eq!(feed(&mut r, Event::up(F23)), None);
    }

    #[test]
    fn copilot_key_released_in_another_order() {
        let mut r = copilot_to(RemapTo::Key(LCTRL));
        press_copilot(&mut r).unwrap();
        // Win first, then Shift, then F23: Ctrl stays down until F23 goes up.
        assert_eq!(feed(&mut r, Event::up(LWIN)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LSHIFT)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::down(F23)), Some(vec![Event::down(LCTRL)]), "repeat after the modifiers are gone");
        assert_eq!(feed(&mut r, Event::up(F23)), Some(vec![Event::up(LCTRL)]));
        assert!(r.held_targets().is_empty());
        assert!(!r.is_held(LWIN) && !r.is_held(LSHIFT));
    }

    #[test]
    fn copilot_key_with_shift_held_by_hand_gives_ctrl_shift() {
        let mut r = copilot_to(RemapTo::Key(LCTRL));
        // Right Shift held by hand first (exact match is not required).
        assert_eq!(feed(&mut r, Event::down(RSHIFT)), None);
        let out = press_copilot(&mut r).unwrap();
        // Only the Copilot key's own Shift (pressed last) is released.
        assert_eq!(out, vec![Event::down(MASK), Event::up(MASK), Event::up(LSHIFT), Event::up(LWIN), Event::down(LCTRL)]);
        assert!(!out.contains(&Event::up(RSHIFT)));
        assert_eq!(feed(&mut r, Event::up(F23)), Some(vec![Event::up(LCTRL)]));
        assert_eq!(feed(&mut r, Event::up(LSHIFT)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LWIN)), Some(vec![]));
        // The hand-held Shift goes up normally.
        assert_eq!(feed(&mut r, Event::up(RSHIFT)), None);
    }

    #[test]
    fn copilot_key_with_ctrl_held_still_matches() {
        let mut r = copilot_to(RemapTo::Key(Key::Vk(0xA3)));
        assert_eq!(feed(&mut r, Event::down(LCTRL)), None);
        let out = press_copilot(&mut r).unwrap();
        assert_eq!(out.last(), Some(&Event::down(Key::Vk(0xA3))));
        assert!(!out.contains(&Event::up(LCTRL)));
    }

    #[test]
    fn copilot_key_to_shortcut_and_switched_off() {
        let mut r = copilot_to(RemapTo::Shortcut("Ctrl+Space".into()));
        let out = press_copilot(&mut r).unwrap();
        assert_eq!(&out[..4], &[Event::down(MASK), Event::up(MASK), Event::up(LSHIFT), Event::up(LWIN)]);
        assert_eq!(&out[4..], &[Event::down(LCTRL), Event::down(Key::Vk(0x20)), Event::up(Key::Vk(0x20)), Event::up(LCTRL)]);
        assert_eq!(feed(&mut r, Event::up(F23)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LSHIFT)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LWIN)), Some(vec![]));

        // Switched off: Win and Shift are still released behind the mask,
        // so that nothing (not the Start menu either) happens.
        let mut r = copilot_to(RemapTo::Disabled);
        assert_eq!(press_copilot(&mut r), Some(vec![Event::down(MASK), Event::up(MASK), Event::up(LSHIFT), Event::up(LWIN)]));
        assert_eq!(feed(&mut r, Event::down(F23)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(F23)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LSHIFT)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LWIN)), Some(vec![]));
    }

    #[test]
    fn shortcut_source_beats_the_lone_key_and_needs_its_modifiers() {
        let mut copilot = remap(1, CAPS, RemapTo::Key(LCTRL));
        copilot.from = RemapFrom::COPILOT;
        let lone = remap(2, F23, RemapTo::Key(Key::Vk(0x1B)));
        let mut r = Remapper::new(&[lone, copilot]);
        assert_eq!(press_copilot(&mut r).unwrap().last(), Some(&Event::down(LCTRL)));
        feed(&mut r, Event::up(F23));
        feed(&mut r, Event::up(LSHIFT));
        feed(&mut r, Event::up(LWIN));
        // F23 alone (or with only Shift) takes the lone-key remap.
        assert_eq!(feed(&mut r, Event::down(F23)), Some(vec![Event::down(Key::Vk(0x1B))]));
        assert_eq!(feed(&mut r, Event::up(F23)), Some(vec![Event::up(Key::Vk(0x1B))]));
    }

    #[test]
    fn modifiers_are_given_back_for_the_next_ordinary_key() {
        // Ctrl+Alt+J -> Home; then, still holding Ctrl+Alt, K must be Ctrl+Alt+K.
        let lctrl = LCTRL;
        let lalt = Key::Vk(0xA4);
        let j = Key::Vk(0x4A);
        let k = Key::Vk(0x4B);
        let mut rm = remap(1, CAPS, RemapTo::Key(Key::Vk(0x24)));
        rm.from = RemapFrom { mods: MOD_CTRL | MOD_ALT, key: j };
        let mut r = Remapper::new(&[rm]);
        feed(&mut r, Event::down(lctrl));
        feed(&mut r, Event::down(lalt));
        assert_eq!(
            feed(&mut r, Event::down(j)),
            Some(vec![Event::down(MASK), Event::up(MASK), Event::up(lalt), Event::up(lctrl), Event::down(Key::Vk(0x24))])
        );
        feed(&mut r, Event::up(j));
        // J again while Ctrl+Alt are still held: matches again, nothing to release.
        assert_eq!(feed(&mut r, Event::down(j)), Some(vec![Event::down(Key::Vk(0x24))]));
        feed(&mut r, Event::up(j));
        // K: Ctrl and Alt come back first.
        assert_eq!(feed(&mut r, Event::down(k)), Some(vec![Event::down(lctrl), Event::down(lalt), Event::down(k)]));
        assert_eq!(feed(&mut r, Event::up(k)), None);
        assert_eq!(feed(&mut r, Event::up(lalt)), None);
        assert_eq!(feed(&mut r, Event::up(lctrl)), None);
    }

    #[test]
    fn hidden_modifiers_survive_switching_remaps_off_and_reset() {
        let mut r = copilot_to(RemapTo::Key(LCTRL));
        press_copilot(&mut r).unwrap();
        // Remaps switched off while held: releases still go the right way.
        r.set(&[]);
        assert!(r.is_held(F23));
        assert_eq!(feed(&mut r, Event::up(F23)), Some(vec![Event::up(LCTRL)]));
        assert_eq!(feed(&mut r, Event::up(LSHIFT)), Some(vec![]));
        assert_eq!(feed(&mut r, Event::up(LWIN)), Some(vec![]));
        // After a reset (stop key, PC unlocked) nothing is remembered.
        let mut r = copilot_to(RemapTo::Key(LCTRL));
        press_copilot(&mut r).unwrap();
        r.reset();
        assert!(!r.is_held(LWIN));
        assert_eq!(feed(&mut r, Event::up(LWIN)), None);
        // A lost release (lock screen) does not keep Win "held" forever.
        let mut r = copilot_to(RemapTo::Key(LCTRL));
        feed(&mut r, Event::down(LWIN));
        r.reset();
        feed(&mut r, Event::down(LSHIFT));
        assert_eq!(feed(&mut r, Event::down(F23)), None);
    }

    #[test]
    fn a_modifier_cannot_be_the_key_of_a_shortcut_source() {
        let mut rm = remap(1, CAPS, RemapTo::Disabled);
        rm.from = RemapFrom { mods: MOD_CTRL, key: LSHIFT };
        assert!(Remapper::new(&[rm]).is_empty());
    }
}
