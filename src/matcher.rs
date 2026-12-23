//! Turns the stream of key and mouse events seen by the low-level hook into
//! hotkey hits. Pure logic: the hook feeds it events and the time, and does
//! what the returned [`Decision`] says (swallow the event, fire macros,
//! replay keys that were held back).
//!
//! Supported: modifier chords (`Ctrl+Alt+K`), a held ordinary key as a
//! prefix (`CapsLock & J`), sequences (`Ctrl+K, Ctrl+C`), mouse buttons and
//! the wheel, double-tap, press-and-hold (a shorter tap types the key as
//! usual), lone modifiers (`RCtrl` fires when tapped on its own), and per-app
//! scopes (the most specific scope wins).

use crate::keys::{modifier_of_vk, Chord, Key, PressKind, MOD_ALT, MOD_WIN};
use crate::model::{AppInfo, Scope};
use std::collections::{BTreeSet, HashMap};

/// Ids above this are MacroForge's own hotkeys, not macros.
pub const SYSTEM_IDS: u64 = u64::MAX - 16;
pub const ID_PANIC: u64 = u64::MAX;
pub const ID_PICKER: u64 = u64::MAX - 1;
pub const ID_TOGGLE: u64 = u64::MAX - 2;
pub const ID_STOP_RECORDING: u64 = u64::MAX - 3;

/// Two taps closer than this are a double tap.
pub const DOUBLE_TAP_MS: u64 = 400;
/// Time allowed between the steps of a sequence.
pub const SEQUENCE_MS: u64 = 1500;
/// A lone modifier held longer than this is not a tap.
pub const MOD_TAP_MS: u64 = 800;

#[derive(Clone, Debug)]
pub struct Binding {
    pub id: u64,
    pub chords: Vec<Chord>,
    pub press: PressKind,
    pub pass_through: bool,
    pub scope: Scope,
}

impl Binding {
    pub fn new(id: u64, chords: Vec<Chord>, press: PressKind, pass_through: bool, scope: Scope) -> Binding {
        Binding {
            id,
            chords,
            press,
            pass_through,
            scope,
        }
    }

    /// From a hotkey text; `None` when it does not parse.
    pub fn parse(id: u64, hotkey: &crate::keys::Hotkey, scope: &Scope) -> Option<Binding> {
        let chords = hotkey.chords().ok()?;
        Some(Binding::new(
            id,
            chords,
            hotkey.press,
            hotkey.pass_through,
            scope.clone(),
        ))
    }

    /// `RCtrl` on its own, not as part of a combination.
    pub fn is_lone_modifier(&self) -> bool {
        self.chords.len() == 1
            && self.chords[0].mods == 0
            && self.chords[0].prefix.is_none()
            && self.chords[0].key.modifier() != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Event {
    pub key: Key,
    pub down: bool,
}

impl Event {
    pub fn down(key: Key) -> Event {
        Event { key, down: true }
    }
    pub fn up(key: Key) -> Event {
        Event { key, down: false }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Decision {
    /// Keep the event from the app.
    pub suppress: bool,
    /// Hotkeys that fired (binding ids).
    pub fire: Vec<u64>,
    /// Events to send now (keys that were held back and turned out not to be a hotkey).
    pub replay: Vec<Event>,
    /// Send a harmless key so that releasing Win or Alt does not open the
    /// Start menu or the menu bar.
    pub mask: bool,
}

impl Decision {
    fn pass() -> Decision {
        Decision::default()
    }
    fn swallow() -> Decision {
        Decision {
            suppress: true,
            ..Default::default()
        }
    }
}

struct Hold {
    key: Key,
    start: u64,
    ms: u64,
    fired: bool,
    ids: Vec<u64>,
    /// A press binding on the same keys, fired by a short tap instead of replaying it.
    tap: Option<u64>,
    mask: bool,
}

struct Sequence {
    candidates: Vec<usize>,
    step: usize,
    deadline: u64,
}

struct Prefix {
    key: Key,
    used: bool,
}

struct ModTap {
    key: Key,
    start: u64,
}

/// A lone modifier with a press-and-hold hotkey. The key itself still reaches
/// the app, so that it keeps working as a modifier.
struct ModHold {
    start: u64,
    ms: u64,
    ids: Vec<u64>,
    mask: bool,
}

/// Whether a key in a binding matches the key of an event. A generic
/// modifier (Ctrl) matches either side (LCtrl / RCtrl).
pub fn key_matches(bound: Key, actual: Key) -> bool {
    if bound == actual {
        return true;
    }
    match (bound, actual) {
        (Key::Vk(b @ (0x10..=0x12)), Key::Vk(a)) => modifier_of_vk(b) == modifier_of_vk(a),
        _ => false,
    }
}

fn chord_matches(c: &Chord, mods: u8, prefix: Option<Key>, key: Key) -> bool {
    if c.mods != mods || !key_matches(c.key, key) {
        return false;
    }
    match (c.prefix, prefix) {
        (Some(p), Some(q)) => key_matches(p, q),
        (None, None) => true,
        _ => false,
    }
}

#[derive(Default)]
pub struct Matcher {
    bindings: Vec<Binding>,
    down: BTreeSet<Key>,
    swallowed: BTreeSet<Key>,
    hold: Option<Hold>,
    seq: Option<Sequence>,
    prefix: Option<Prefix>,
    mod_tap: Option<ModTap>,
    mod_hold: Option<ModHold>,
    last_tap: HashMap<(u64, Key), u64>,
}

impl Matcher {
    pub fn new(bindings: Vec<Binding>) -> Matcher {
        Matcher {
            bindings,
            ..Default::default()
        }
    }

    /// Replaces the hotkeys; what is being held stays tracked.
    pub fn set_bindings(&mut self, bindings: Vec<Binding>) {
        self.bindings = bindings;
        self.seq = None;
        self.hold = None;
        self.mod_hold = None;
        self.last_tap.clear();
    }

    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Ctrl / Alt / Shift / Win currently held (by our own tracking).
    pub fn mods(&self) -> u8 {
        self.down
            .iter()
            .filter_map(|k| k.vk())
            .fold(0, |m, vk| m | modifier_of_vk(vk))
    }

    pub fn is_down(&self, key: Key) -> bool {
        self.down.contains(&key)
    }

    /// Forgets keys that are no longer down (for example after the PC was
    /// locked with keys held, when the hook never saw them go up).
    pub fn retain_down(&mut self, still_down: impl Fn(Key) -> bool) {
        let before = self.down.len();
        self.down.retain(|k| still_down(*k));
        if self.down.len() != before {
            self.mod_tap = None;
            self.mod_hold = None;
        }
        let down = self.down.clone();
        self.swallowed.retain(|k| down.contains(k));
        if let Some(p) = &self.prefix {
            if !down.contains(&p.key) {
                self.prefix = None;
            }
        }
        if let Some(h) = &self.hold {
            if !down.contains(&h.key) {
                self.hold = None;
            }
        }
    }

    /// A key went up while MacroForge was not looking for hotkeys (paused,
    /// recording, or the press was handled elsewhere).
    pub fn released(&mut self, key: Key) {
        if self.down.contains(&key) {
            self.retain_down(|k| k != key);
        }
    }

    /// Whether the press of this key was kept from the apps, so that Windows
    /// itself does not know it is held.
    pub fn holds_back(&self, key: Key) -> bool {
        self.swallowed.contains(&key)
            || self.hold.as_ref().is_some_and(|h| h.key == key)
            || self.prefix.as_ref().is_some_and(|p| p.key == key)
    }

    /// Drops everything in progress (panic key, MacroForge switched off).
    pub fn reset(&mut self) {
        self.swallowed.clear();
        self.hold = None;
        self.seq = None;
        self.prefix = None;
        self.mod_tap = None;
        self.mod_hold = None;
        self.last_tap.clear();
    }

    fn is_prefix_key(&self, key: Key, app: &AppInfo) -> bool {
        self.bindings.iter().any(|b| {
            b.chords
                .first()
                .and_then(|c| c.prefix)
                .is_some_and(|p| key_matches(p, key))
                && b.scope.allows(app)
        })
    }

    /// Handles one event at time `t` (milliseconds).
    pub fn on_event(&mut self, ev: Event, t: u64, app: &AppInfo) -> Decision {
        let key = ev.key;
        let wheel = key.is_wheel();
        let repeat = ev.down && !wheel && self.down.contains(&key);
        if ev.down && !wheel {
            self.down.insert(key);
        } else if !ev.down {
            self.down.remove(&key);
        }
        if let Some(s) = &self.seq {
            if t > s.deadline {
                self.seq = None;
            }
        }

        if !ev.down {
            return self.on_up(key, t, app);
        }
        if repeat {
            return if self.holds_back(key) {
                Decision::swallow()
            } else {
                Decision::pass()
            };
        }

        // Another key between two taps: not a double tap. (Modifiers may be
        // pressed again for the second tap of "Ctrl+C".)
        self.last_tap
            .retain(|(_, k), _| *k == key || (key.modifier() != 0 && k.modifier() == 0));
        self.mod_hold = None;

        // Any other key while a prefix key is held means the prefix was used
        // as a modifier, so it is not replayed as a tap of its own.
        if let Some(p) = &mut self.prefix {
            if p.key != key {
                p.used = true;
            }
        }
        // A lone modifier tap is only a tap if nothing else is pressed meanwhile.
        if key.modifier() != 0 && self.down.len() == 1 {
            self.mod_tap = Some(ModTap { key, start: t });
        } else {
            self.mod_tap = None;
        }

        // A held prefix key ("CapsLock & J"): hold it back until we know.
        if self.prefix.is_none()
            && key.modifier() == 0
            && self.mods() == 0
            && self.is_prefix_key(key, app)
        {
            self.prefix = Some(Prefix { key, used: false });
            return Decision::swallow();
        }

        let own_mod = key.vk().map(modifier_of_vk).unwrap_or(0);
        let mods = self.mods() & !own_mod;
        let prefix = self.prefix.as_ref().map(|p| p.key);

        // A sequence in progress.
        if let Some(seq) = self.seq.take() {
            let next: Vec<usize> = seq
                .candidates
                .iter()
                .copied()
                .filter(|&i| {
                    self.bindings[i]
                        .chords
                        .get(seq.step)
                        .is_some_and(|c| chord_matches(c, mods, prefix, key))
                })
                .collect();
            if !next.is_empty() {
                if let Some(p) = &mut self.prefix {
                    p.used = true;
                }
                if !wheel {
                    self.swallowed.insert(key);
                }
                let done: Vec<usize> = next
                    .iter()
                    .copied()
                    .filter(|&i| self.bindings[i].chords.len() == seq.step + 1)
                    .collect();
                if let Some(&i) = done.first() {
                    return Decision {
                        suppress: true,
                        fire: vec![self.bindings[i].id],
                        mask: mods & (MOD_WIN | MOD_ALT) != 0,
                        ..Default::default()
                    };
                }
                self.seq = Some(Sequence {
                    candidates: next,
                    step: seq.step + 1,
                    deadline: t + SEQUENCE_MS,
                });
                return Decision::swallow();
            }
            // A modifier may belong to the next step ("Ctrl+K, Shift+S"): keep waiting.
            // Any other key abandons the sequence and is handled normally.
            if key.modifier() != 0 {
                self.seq = Some(seq);
            }
        }

        let matching: Vec<usize> = (0..self.bindings.len())
            .filter(|&i| {
                let b = &self.bindings[i];
                !b.is_lone_modifier()
                    && b.chords
                        .first()
                        .is_some_and(|c| chord_matches(c, mods, prefix, key))
                    && b.scope.allows(app)
            })
            .collect();
        // Lone modifiers that double-tap or hold are handled here; plain taps on key up.
        let lone: Vec<usize> = (0..self.bindings.len())
            .filter(|&i| {
                let b = &self.bindings[i];
                b.is_lone_modifier()
                    && mods == 0
                    && prefix.is_none()
                    && key_matches(b.chords[0].key, key)
                    && b.scope.allows(app)
            })
            .collect();
        if self.down.len() == 1 {
            let holds: Vec<(u64, u64)> = lone
                .iter()
                .filter_map(|&i| match self.bindings[i].press {
                    PressKind::Hold { ms } => Some((self.bindings[i].id, ms as u64)),
                    _ => None,
                })
                .collect();
            if let Some(ms) = holds.iter().map(|h| h.1).min() {
                self.mod_hold = Some(ModHold {
                    start: t,
                    ms,
                    ids: holds.into_iter().map(|h| h.0).collect(),
                    mask: key.modifier() & (MOD_WIN | MOD_ALT) != 0,
                });
            }
        }
        for &i in &lone {
            let b = &self.bindings[i];
            if b.press == PressKind::DoubleTap {
                let tap_key = (b.id, key);
                match self.last_tap.get(&tap_key) {
                    Some(&prev) if t.saturating_sub(prev) <= DOUBLE_TAP_MS => {
                        self.last_tap.remove(&tap_key);
                        self.mod_tap = None;
                        return Decision {
                            fire: vec![b.id],
                            ..Default::default()
                        };
                    }
                    _ => {
                        self.last_tap.insert(tap_key, t);
                    }
                }
            }
        }
        if matching.is_empty() {
            return Decision::pass();
        }
        if let Some(p) = &mut self.prefix {
            p.used = true;
        }
        let best = matching
            .iter()
            .map(|&i| self.bindings[i].scope.specificity())
            .max()
            .unwrap_or(0);
        let matching: Vec<usize> = matching
            .into_iter()
            .filter(|&i| self.bindings[i].scope.specificity() == best)
            .collect();
        let mask = mods & (MOD_WIN | MOD_ALT) != 0;

        let singles: Vec<usize> = matching
            .iter()
            .copied()
            .filter(|&i| self.bindings[i].chords.len() == 1)
            .collect();
        let press = singles
            .iter()
            .copied()
            .find(|&i| self.bindings[i].press == PressKind::Press);
        let holds: Vec<usize> = singles
            .iter()
            .copied()
            .filter(|&i| matches!(self.bindings[i].press, PressKind::Hold { .. }))
            .collect();
        let doubles: Vec<usize> = singles
            .iter()
            .copied()
            .filter(|&i| self.bindings[i].press == PressKind::DoubleTap)
            .collect();

        // Double tap: the first tap goes through (or fires a press binding).
        for &i in &doubles {
            let id = self.bindings[i].id;
            let tap_key = (id, key);
            match self.last_tap.get(&tap_key) {
                Some(&prev) if t.saturating_sub(prev) <= DOUBLE_TAP_MS => {
                    self.last_tap.remove(&tap_key);
                    let pass = self.bindings[i].pass_through;
                    if !pass && !wheel {
                        self.swallowed.insert(key);
                    }
                    return Decision {
                        suppress: !pass,
                        fire: vec![id],
                        mask,
                        ..Default::default()
                    };
                }
                _ => {
                    self.last_tap.insert(tap_key, t);
                }
            }
        }

        if !holds.is_empty() && !wheel {
            let ms = holds
                .iter()
                .map(|&i| match self.bindings[i].press {
                    PressKind::Hold { ms } => ms as u64,
                    _ => 0,
                })
                .min()
                .unwrap_or(500);
            self.hold = Some(Hold {
                key,
                start: t,
                ms,
                fired: false,
                ids: holds.iter().map(|&i| self.bindings[i].id).collect(),
                tap: press.map(|i| self.bindings[i].id),
                mask,
            });
            return Decision::swallow();
        }

        if let Some(i) = press {
            let b = &self.bindings[i];
            if !b.pass_through && !wheel {
                self.swallowed.insert(key);
            }
            return Decision {
                suppress: !b.pass_through,
                fire: vec![b.id],
                mask: mask && !b.pass_through,
                ..Default::default()
            };
        }

        // Sequences: hold the first step back and wait for the next.
        let multi: Vec<usize> = matching
            .iter()
            .copied()
            .filter(|&i| self.bindings[i].chords.len() > 1)
            .collect();
        if !multi.is_empty() {
            if !wheel {
                self.swallowed.insert(key);
            }
            self.seq = Some(Sequence {
                candidates: multi,
                step: 1,
                deadline: t + SEQUENCE_MS,
            });
            return Decision {
                suppress: true,
                mask,
                ..Default::default()
            };
        }
        if doubles.is_empty() {
            Decision::pass()
        } else {
            // First tap of a double tap.
            Decision::pass()
        }
    }

    fn on_up(&mut self, key: Key, t: u64, app: &AppInfo) -> Decision {
        let mut d = Decision::default();
        self.mod_hold = None;
        // A lone modifier tapped on its own.
        if let Some(tap) = self.mod_tap.take() {
            if tap.key == key && t.saturating_sub(tap.start) <= MOD_TAP_MS {
                let ids: Vec<u64> = self
                    .bindings
                    .iter()
                    .filter(|b| {
                        b.is_lone_modifier()
                            && b.press == PressKind::Press
                            && key_matches(b.chords[0].key, key)
                            && b.scope.allows(app)
                    })
                    .map(|b| b.id)
                    .collect();
                if !ids.is_empty() {
                    d.fire = ids;
                    // Releasing Alt or Win alone would open the menu bar / Start.
                    d.mask = key.modifier() & (MOD_WIN | MOD_ALT) != 0;
                }
            }
        }
        if self.swallowed.remove(&key) {
            d.suppress = true;
        }
        if let Some(h) = &self.hold {
            if h.key == key {
                let h = self.hold.take().expect("hold");
                d.suppress = true;
                if !h.fired {
                    match h.tap {
                        Some(id) => {
                            d.fire.push(id);
                            d.mask |= h.mask;
                        }
                        None => d.replay = vec![Event::down(key), Event::up(key)],
                    }
                }
            }
        }
        if let Some(p) = &self.prefix {
            if p.key == key {
                let p = self.prefix.take().expect("prefix");
                d.suppress = true;
                if !p.used {
                    d.replay = vec![Event::down(key), Event::up(key)];
                }
            }
        }
        d
    }

    /// Called every few tens of milliseconds while something is pending.
    pub fn poll(&mut self, t: u64) -> Decision {
        let mut d = Decision::default();
        if let Some(h) = &mut self.hold {
            if !h.fired && t.saturating_sub(h.start) >= h.ms {
                h.fired = true;
                d.fire = h.ids.clone();
                d.mask = h.mask;
            }
        }
        if self.mod_hold.as_ref().is_some_and(|h| t.saturating_sub(h.start) >= h.ms) {
            let h = self.mod_hold.take().expect("hold");
            d.fire.extend(h.ids);
            d.mask |= h.mask;
            // Held, so its release is not a tap.
            self.mod_tap = None;
        }
        if let Some(s) = &self.seq {
            if t > s.deadline {
                self.seq = None;
            }
        }
        d
    }

    /// Whether `poll` has anything to wait for.
    pub fn pending(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| !h.fired) || self.mod_hold.is_some() || self.seq.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{parse_sequence, Hotkey, MOD_CTRL};

    const CTRL: Key = Key::Vk(0xA2);
    const ALT: Key = Key::Vk(0xA4);
    const SHIFT: Key = Key::Vk(0xA0);
    const RCTRL: Key = Key::Vk(0xA3);
    const LWIN: Key = Key::Vk(0x5B);
    const CAPS: Key = Key::Vk(0x14);

    fn k(c: char) -> Key {
        Key::Vk(c as u16)
    }

    fn bind(id: u64, keys: &str, press: PressKind) -> Binding {
        Binding::new(id, parse_sequence(keys).unwrap(), press, false, Scope::default())
    }

    fn app() -> AppInfo {
        AppInfo::new("notepad.exe", "Untitled - Notepad")
    }

    struct Run {
        m: Matcher,
        t: u64,
        fired: Vec<u64>,
        passed: Vec<Event>,
        replayed: Vec<Event>,
        masks: usize,
    }

    impl Run {
        fn new(b: Vec<Binding>) -> Run {
            Run {
                m: Matcher::new(b),
                t: 1000,
                fired: vec![],
                passed: vec![],
                replayed: vec![],
                masks: 0,
            }
        }
        fn apply(&mut self, d: Decision, ev: Option<Event>) {
            self.fired.extend(d.fire);
            self.replayed.extend(d.replay);
            if d.mask {
                self.masks += 1;
            }
            if let Some(ev) = ev {
                if !d.suppress {
                    self.passed.push(ev);
                }
            }
        }
        fn ev(&mut self, ev: Event, dt: u64) {
            self.t += dt;
            let d = self.m.on_event(ev, self.t, &app());
            self.apply(d, Some(ev));
        }
        fn down(&mut self, key: Key) {
            self.ev(Event::down(key), 10)
        }
        fn up(&mut self, key: Key) {
            self.ev(Event::up(key), 10)
        }
        fn tap(&mut self, key: Key) {
            self.down(key);
            self.up(key);
        }
        fn wait(&mut self, ms: u64) {
            self.t += ms;
            let d = self.m.poll(self.t);
            self.apply(d, None);
        }
    }

    #[test]
    fn plain_chord_fires_and_is_swallowed() {
        let mut r = Run::new(vec![bind(1, "Ctrl+Alt+K", PressKind::Press)]);
        r.down(CTRL);
        r.down(ALT);
        r.down(k('K'));
        r.down(k('K')); // auto-repeat
        r.up(k('K'));
        r.up(ALT);
        r.up(CTRL);
        assert_eq!(r.fired, vec![1]);
        assert_eq!(r.passed, vec![Event::down(CTRL), Event::down(ALT), Event::up(ALT), Event::up(CTRL)]);
        assert_eq!(r.masks, 1, "Alt was held: mask the menu bar");
        // Wrong modifiers do nothing.
        r.fired.clear();
        r.down(CTRL);
        r.tap(k('K'));
        r.up(CTRL);
        assert!(r.fired.is_empty());
    }

    #[test]
    fn generic_ctrl_matches_both_sides_and_pass_through() {
        let mut b = bind(1, "Ctrl+J", PressKind::Press);
        b.pass_through = true;
        let mut r = Run::new(vec![b]);
        r.down(RCTRL);
        r.tap(k('J'));
        r.up(RCTRL);
        assert_eq!(r.fired, vec![1]);
        assert!(r.passed.contains(&Event::down(k('J'))));
    }

    #[test]
    fn sequences() {
        let mut r = Run::new(vec![
            bind(1, "Ctrl+K, Ctrl+C", PressKind::Press),
            bind(2, "Ctrl+K, Ctrl+U", PressKind::Press),
        ]);
        r.down(CTRL);
        r.tap(k('K'));
        r.tap(k('U'));
        r.up(CTRL);
        assert_eq!(r.fired, vec![2]);
        assert!(!r.passed.iter().any(|e| e.key == k('K') || e.key == k('U')));
        // Too slow: the sequence is dropped and the second key passes.
        r.fired.clear();
        r.down(CTRL);
        r.tap(k('K'));
        r.wait(SEQUENCE_MS + 100);
        r.tap(k('C'));
        r.up(CTRL);
        assert!(r.fired.is_empty());
        assert!(r.passed.contains(&Event::down(k('C'))));
    }

    #[test]
    fn double_tap() {
        let mut r = Run::new(vec![bind(5, "F9", PressKind::DoubleTap)]);
        let f9 = Key::Vk(0x78);
        r.tap(f9);
        assert!(r.fired.is_empty());
        assert_eq!(r.passed.len(), 2, "first tap goes through");
        r.tap(f9);
        assert_eq!(r.fired, vec![5]);
        // Slow taps never fire.
        r.fired.clear();
        r.tap(f9);
        r.wait(DOUBLE_TAP_MS + 50);
        r.tap(f9);
        assert!(r.fired.is_empty());
    }

    #[test]
    fn double_tap_lone_modifier() {
        let mut r = Run::new(vec![bind(6, "Shift", PressKind::DoubleTap)]);
        r.tap(SHIFT);
        r.tap(SHIFT);
        assert_eq!(r.fired, vec![6]);
        assert_eq!(r.passed.len(), 4, "modifiers are never held back");
    }

    #[test]
    fn hold_versus_tap() {
        let f1 = Key::Vk(0x70);
        let mut r = Run::new(vec![bind(7, "F1", PressKind::Hold { ms: 500 })]);
        // Short tap: replayed as a normal key press.
        r.down(f1);
        r.wait(100);
        r.up(f1);
        assert!(r.fired.is_empty());
        assert_eq!(r.replayed, vec![Event::down(f1), Event::up(f1)]);
        assert!(r.passed.is_empty());
        // Long hold fires once, even with auto-repeat.
        r.replayed.clear();
        r.down(f1);
        r.wait(300);
        r.down(f1);
        r.wait(300);
        r.down(f1);
        r.wait(300);
        r.up(f1);
        assert_eq!(r.fired, vec![7]);
        assert!(r.replayed.is_empty());
        assert!(r.passed.is_empty());
        assert!(!r.m.pending());
    }

    #[test]
    fn tap_and_hold_on_the_same_key() {
        let f2 = Key::Vk(0x71);
        let mut r = Run::new(vec![
            bind(1, "F2", PressKind::Press),
            bind(2, "F2", PressKind::Hold { ms: 400 }),
        ]);
        r.down(f2);
        r.up(f2);
        assert_eq!(r.fired, vec![1]);
        r.down(f2);
        r.wait(500);
        r.up(f2);
        assert_eq!(r.fired, vec![1, 2]);
        assert!(r.replayed.is_empty());
    }

    #[test]
    fn prefix_keys() {
        let mut r = Run::new(vec![bind(3, "CapsLock & J", PressKind::Press)]);
        r.down(CAPS);
        r.tap(k('J'));
        r.up(CAPS);
        assert_eq!(r.fired, vec![3]);
        assert!(r.passed.is_empty(), "{:?}", r.passed);
        assert!(r.replayed.is_empty());
        // CapsLock alone still toggles caps lock (replayed on release).
        r.tap(CAPS);
        assert_eq!(r.replayed, vec![Event::down(CAPS), Event::up(CAPS)]);
        // Another key while CapsLock is held passes through.
        r.replayed.clear();
        r.down(CAPS);
        r.tap(k('X'));
        r.up(CAPS);
        assert!(r.passed.contains(&Event::down(k('X'))));
    }

    #[test]
    fn lone_modifier_tap() {
        let mut r = Run::new(vec![bind(4, "RCtrl", PressKind::Press)]);
        r.tap(RCTRL);
        assert_eq!(r.fired, vec![4]);
        // Used as a modifier: no tap.
        r.fired.clear();
        r.down(RCTRL);
        r.tap(k('C'));
        r.up(RCTRL);
        assert!(r.fired.is_empty());
        // Held too long: no tap.
        r.down(RCTRL);
        r.wait(MOD_TAP_MS + 100);
        r.up(RCTRL);
        assert!(r.fired.is_empty());
    }

    #[test]
    fn win_key_combo_masks_start_menu() {
        let mut r = Run::new(vec![bind(8, "Win+J", PressKind::Press)]);
        r.down(LWIN);
        r.tap(k('J'));
        r.up(LWIN);
        assert_eq!(r.fired, vec![8]);
        assert_eq!(r.masks, 1);
    }

    #[test]
    fn mouse_buttons_and_wheel() {
        let mut r = Run::new(vec![
            bind(1, "MouseX1", PressKind::Press),
            bind(2, "Ctrl+WheelUp", PressKind::Press),
        ]);
        r.tap(Key::MouseX1);
        assert_eq!(r.fired, vec![1]);
        assert!(r.passed.is_empty());
        r.down(CTRL);
        r.ev(Event::down(Key::WheelUp), 5);
        r.ev(Event::down(Key::WheelUp), 5);
        r.ev(Event::down(Key::WheelDown), 5);
        r.up(CTRL);
        assert_eq!(r.fired, vec![1, 2, 2]);
        assert!(r.passed.contains(&Event::down(Key::WheelDown)));
    }

    #[test]
    fn per_app_scope_wins_and_filters() {
        let mut word = bind(1, "Ctrl+Alt+P", PressKind::Press);
        word.scope = Scope::only(&["winword.exe"]);
        let mut pad = bind(2, "Ctrl+Alt+P", PressKind::Press);
        pad.scope = Scope::only(&["notepad.exe"]);
        let global = bind(3, "Ctrl+Alt+P", PressKind::Press);
        let mut r = Run::new(vec![word, global, pad]);
        r.down(CTRL);
        r.down(ALT);
        r.tap(k('P'));
        assert_eq!(r.fired, vec![2], "the notepad-only binding wins over the global one");
    }

    #[test]
    fn stale_keys_are_forgotten() {
        let mut r = Run::new(vec![bind(1, "Ctrl+K", PressKind::Press)]);
        r.down(LWIN); // its key-up happened on the lock screen
        r.m.retain_down(|_| false);
        r.down(CTRL);
        r.tap(k('K'));
        assert_eq!(r.fired, vec![1]);
        assert_eq!(r.m.mods(), MOD_CTRL);
    }

    #[test]
    fn bindings_from_hotkeys() {
        let h = Hotkey::new("Ctrl+Shift+F1");
        assert!(Binding::parse(1, &h, &Scope::default()).is_some());
        assert!(Binding::parse(1, &Hotkey::new("Ctrl+Nope"), &Scope::default()).is_none());
    }

    #[test]
    fn a_modifier_for_the_second_step_keeps_the_sequence() {
        let mut r = Run::new(vec![bind(1, "Ctrl+K, Shift+S", PressKind::Press)]);
        r.down(CTRL);
        r.tap(k('K'));
        r.up(CTRL);
        r.down(SHIFT);
        r.down(k('S'));
        assert_eq!(r.fired, vec![1]);
    }

    #[test]
    fn another_key_between_two_taps_is_not_a_double_tap() {
        let mut r = Run::new(vec![bind(1, "F8", PressKind::DoubleTap), bind(2, "Ctrl", PressKind::DoubleTap)]);
        r.tap(Key::Vk(0x77));
        r.tap(k('A'));
        r.tap(Key::Vk(0x77));
        assert!(r.fired.is_empty());
        r.tap(Key::Vk(0x77));
        assert_eq!(r.fired, vec![1]);
        // Ctrl+C, Ctrl+V quickly is not "Ctrl twice".
        r.fired.clear();
        for c in ['C', 'V'] {
            r.down(CTRL);
            r.tap(k(c));
            r.up(CTRL);
        }
        assert!(r.fired.is_empty());
        r.wait(1000);
        r.tap(CTRL);
        r.tap(CTRL);
        assert_eq!(r.fired, vec![2]);
        // The chord may be typed twice with its modifier released in between.
        let mut r = Run::new(vec![bind(3, "Ctrl+J", PressKind::DoubleTap)]);
        for _ in 0..2 {
            r.down(CTRL);
            r.tap(k('J'));
            r.up(CTRL);
        }
        assert_eq!(r.fired, vec![3]);
    }

    #[test]
    fn a_lone_modifier_can_be_pressed_and_held() {
        let mut r = Run::new(vec![bind(1, "RCtrl", PressKind::Hold { ms: 500 }), bind(2, "RCtrl", PressKind::Press)]);
        r.down(RCTRL);
        assert!(r.m.pending());
        r.wait(300);
        assert!(r.fired.is_empty());
        r.wait(300);
        r.wait(300);
        r.up(RCTRL);
        assert_eq!(r.fired, vec![1], "once, and the release is not a tap");
        r.fired.clear();
        r.tap(RCTRL);
        assert_eq!(r.fired, vec![2]);
        // Used as a modifier: neither.
        r.fired.clear();
        r.down(RCTRL);
        r.tap(k('A'));
        r.wait(900);
        r.up(RCTRL);
        assert!(r.fired.is_empty());
    }

    #[test]
    fn a_release_seen_elsewhere_is_not_remembered() {
        let mut r = Run::new(vec![bind(1, "K", PressKind::Press)]);
        r.down(CTRL);
        r.m.released(CTRL);
        assert_eq!(r.m.mods(), 0);
        r.tap(k('K'));
        assert_eq!(r.fired, vec![1]);
    }
}
