//! Turns what the recorder saw (keys, clicks, pointer moves and the wheel,
//! with their times) into ordinary macro steps that can be edited.
//!
//! Recorded input is kept in memory only while recording, and becomes a
//! macro only when you save it.

use crate::keys::Key;
use crate::model::{KeyDir, MouseAction, MouseButton, MousePos, Step};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecEvent {
    Key { key: Key, down: bool },
    Move { x: i32, y: i32 },
    Button { key: Key, down: bool, x: i32, y: i32 },
    Wheel { key: Key, x: i32, y: i32 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Recorded {
    /// Milliseconds since recording started.
    pub t: u64,
    pub ev: RecEvent,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RecordOptions {
    /// Keep pointer movements (otherwise only where clicks happened).
    pub mouse_moves: bool,
    /// Keep the pauses between actions.
    pub timing: bool,
}

impl Default for RecordOptions {
    fn default() -> Self {
        RecordOptions {
            mouse_moves: false,
            timing: true,
        }
    }
}

/// Pauses shorter than this are left out.
const MIN_WAIT: u64 = 20;
/// A press and release this close together (and in one place) is a click.
const CLICK_MS: u64 = 600;
const DOUBLE_CLICK_MS: u64 = 450;

fn wait_step(out: &mut Vec<Step>, gap: u64, opt: &RecordOptions) {
    if opt.timing && gap >= MIN_WAIT {
        // Merge with a previous wait.
        if let Some(Step::Wait { ms }) = out.last_mut() {
            *ms += gap;
            return;
        }
        out.push(Step::Wait { ms: gap });
    }
}

/// Converts recorded input into steps.
pub fn to_steps(events: &[Recorded], opt: &RecordOptions) -> Vec<Step> {
    // Mouse moves that are not wanted must not come between a press and its release.
    let kept: Vec<Recorded>;
    let events = if opt.mouse_moves {
        events
    } else {
        kept = events.iter().filter(|e| !matches!(e.ev, RecEvent::Move { .. })).copied().collect();
        &kept[..]
    };
    let mut out: Vec<Step> = Vec::new();
    // When the last single click ended, for double clicks.
    let mut last_click: Option<u64> = None;
    let mut last_t: Option<u64> = None;
    let mut i = 0;
    while i < events.len() {
        let e = events[i];
        if let Some(lt) = last_t {
            wait_step(&mut out, e.t.saturating_sub(lt), opt);
        }
        last_t = Some(e.t);
        match e.ev {
            RecEvent::Key { key, down } => {
                // Down followed directly by its own up: one press.
                let next = events.get(i + 1).copied();
                if down {
                    if let Some(Recorded {
                        t,
                        ev: RecEvent::Key { key: k2, down: false },
                    }) = next
                    {
                        if k2 == key && (!opt.timing || t - e.t < 300) {
                            out.push(Step::Key { key, dir: KeyDir::Press });
                            last_t = Some(t);
                            i += 2;
                            continue;
                        }
                    }
                }
                out.push(Step::Key {
                    key,
                    dir: if down { KeyDir::Down } else { KeyDir::Up },
                });
            }
            RecEvent::Move { x, y } => {
                // Several moves in a row without pauses become the last one.
                if let Some(Step::Mouse {
                    action: MouseAction::Move,
                    pos: MousePos::Screen { x: px, y: py },
                }) = out.last_mut()
                {
                    *px = x;
                    *py = y;
                } else {
                    out.push(Step::Mouse {
                        action: MouseAction::Move,
                        pos: MousePos::Screen { x, y },
                    });
                }
            }
            RecEvent::Button { key, down, x, y } => {
                let button = MouseButton::from_key(key).unwrap_or_default();
                if down {
                    // Look ahead for the release (skipping moves that stay close).
                    let mut j = i + 1;
                    let mut far = false;
                    while j < events.len() {
                        match events[j].ev {
                            RecEvent::Move { x: mx, y: my } => {
                                if (mx - x).abs() > 4 || (my - y).abs() > 4 {
                                    far = true;
                                }
                                j += 1;
                            }
                            _ => break,
                        }
                    }
                    if let Some(Recorded {
                        t,
                        ev: RecEvent::Button { key: k2, down: false, x: ux, y: uy },
                    }) = events.get(j).copied()
                    {
                        let far = far || (ux - x).abs() > 4 || (uy - y).abs() > 4;
                        if k2 == key && !far && t - e.t <= CLICK_MS {
                            // A second click right after the first: a double click.
                            let soon = last_click.is_some_and(|c| e.t.saturating_sub(c) <= DOUBLE_CLICK_MS);
                            last_click = Some(t);
                            let merged = match out.last_mut() {
                                Some(Step::Mouse {
                                    action: MouseAction::Click { button: b, count },
                                    pos: MousePos::Screen { x: px, y: py },
                                }) if soon
                                    && *b == button
                                    && (*px - x).abs() <= 4
                                    && (*py - y).abs() <= 4
                                    && *count == 1 =>
                                {
                                    *count = 2;
                                    true
                                }
                                Some(Step::Wait { ms }) if *ms <= DOUBLE_CLICK_MS => {
                                    let w = *ms;
                                    let n = out.len();
                                    if n >= 2 {
                                        if let Step::Mouse {
                                            action: MouseAction::Click { button: b, count },
                                            pos: MousePos::Screen { x: px, y: py },
                                        } = &mut out[n - 2]
                                        {
                                            if *b == button && (*px - x).abs() <= 4 && (*py - y).abs() <= 4 && *count == 1 && w <= DOUBLE_CLICK_MS {
                                                *count = 2;
                                                out.pop();
                                                last_t = Some(t);
                                                i = j + 1;
                                                continue;
                                            }
                                        }
                                    }
                                    false
                                }
                                _ => false,
                            };
                            if !merged {
                                out.push(Step::Mouse {
                                    action: MouseAction::Click { button, count: 1 },
                                    pos: MousePos::Screen { x, y },
                                });
                            }
                            last_t = Some(t);
                            i = j + 1;
                            continue;
                        }
                    }
                    out.push(Step::Mouse {
                        action: MouseAction::Down { button },
                        pos: MousePos::Screen { x, y },
                    });
                } else {
                    out.push(Step::Mouse {
                        action: MouseAction::Up { button },
                        pos: MousePos::Screen { x, y },
                    });
                }
            }
            RecEvent::Wheel { key, x, y } => {
                let (horizontal, sign) = match key {
                    Key::WheelUp => (false, 1),
                    Key::WheelDown => (false, -1),
                    Key::WheelRight => (true, 1),
                    _ => (true, -1),
                };
                if let Some(Step::Mouse {
                    action: MouseAction::Wheel { amount, horizontal: h },
                    ..
                }) = out.last_mut()
                {
                    if *h == horizontal && amount.signum() == sign {
                        *amount += sign;
                        i += 1;
                        continue;
                    }
                }
                out.push(Step::Mouse {
                    action: MouseAction::Wheel { amount: sign, horizontal },
                    pos: MousePos::Screen { x, y },
                });
            }
        }
        i += 1;
    }
    out
}

/// Releases left held at the start (the hotkey that started recording) and
/// presses never released at the end are dropped, so playback does not
/// leave keys stuck.
pub fn tidy(steps: Vec<Step>) -> Vec<Step> {
    let mut steps = steps;
    // Leading releases and waits.
    while matches!(
        steps.first(),
        Some(Step::Key { dir: KeyDir::Up, .. }) | Some(Step::Wait { .. })
    ) {
        steps.remove(0);
    }
    // Keys pressed and not released: add the release at the end.
    // Releases of keys never pressed in the recording are dropped.
    let mut held: Vec<Key> = Vec::new();
    let mut buttons: Vec<MouseButton> = Vec::new();
    steps.retain(|s| match s {
        Step::Key { key, dir: KeyDir::Down } => {
            if !held.contains(key) {
                held.push(*key);
            }
            true
        }
        Step::Key { key, dir: KeyDir::Up } => {
            let was = held.contains(key);
            held.retain(|k| k != key);
            was
        }
        Step::Mouse { action: MouseAction::Down { button }, .. } => {
            if !buttons.contains(button) {
                buttons.push(*button);
            }
            true
        }
        Step::Mouse { action: MouseAction::Up { button }, .. } => {
            let was = buttons.contains(button);
            buttons.retain(|b| b != button);
            was
        }
        _ => true,
    });
    while matches!(steps.last(), Some(Step::Wait { .. })) {
        steps.pop();
    }
    for button in buttons {
        steps.push(Step::Mouse {
            action: MouseAction::Up { button },
            pos: MousePos::Current,
        });
    }
    for k in held.into_iter().rev() {
        steps.push(Step::Key { key: k, dir: KeyDir::Up });
    }
    group_typing(steps)
}

/// Keys whose names can go in a "Press keys" list.
fn groupable(key: &Key) -> bool {
    match key {
        Key::Vk(v) => matches!(v, 0x30..=0x39 | 0x41..=0x5A | 0x20 | 0x08 | 0x09 | 0x60..=0x69),
        _ => false,
    }
}

/// Typing (three or more key presses with short pauses) becomes one
/// "Press keys" step instead of a press and a wait per key.
pub fn group_typing(steps: Vec<Step>) -> Vec<Step> {
    const GAP: u64 = 400;
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    let mut i = 0;
    while i < steps.len() {
        // Collect a run: press (wait<=GAP press)*
        let mut keys: Vec<Key> = Vec::new();
        let mut j = i;
        while let Some(Step::Key { key, dir: KeyDir::Press }) = steps.get(j) {
            if !groupable(key) {
                break;
            }
            keys.push(*key);
            j += 1;
            match (steps.get(j), steps.get(j + 1)) {
                (Some(Step::Wait { ms }), Some(Step::Key { key: k, dir: KeyDir::Press })) if *ms <= GAP && groupable(k) => j += 1,
                _ => break,
            }
        }
        if keys.len() >= 3 {
            let text: Vec<String> = keys.iter().map(|k| crate::keys::key_name(*k)).collect();
            out.push(Step::SendKeys { keys: text.join(", ") });
            i = j;
        } else {
            out.push(steps[i].clone());
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_is_grouped() {
        let k = |v: u16| Step::Key { key: Key::Vk(v), dir: KeyDir::Press };
        let w = |ms: u64| Step::Wait { ms };
        let out = group_typing(vec![k(0x48), w(120), k(0x49), w(90), k(0x21), w(100), k(0x41), w(100), k(0x42), w(100), k(0x43), w(900), k(0x44)]);
        assert_eq!(out[0], k(0x48));
        assert_eq!(out[6], Step::SendKeys { keys: "A, B, C".into() });
        assert_eq!(out.last(), Some(&k(0x44)));
        let keys = match &out[6] { Step::SendKeys { keys } => keys.clone(), _ => unreachable!() };
        assert!(crate::keys::parse_send(&keys).is_ok());
    }

    fn r(t: u64, ev: RecEvent) -> Recorded {
        Recorded { t, ev }
    }

    const A: Key = Key::Vk(0x41);
    const SHIFT: Key = Key::Vk(0xA0);

    #[test]
    fn keys_become_presses_with_waits() {
        let ev = vec![
            r(0, RecEvent::Key { key: A, down: true }),
            r(80, RecEvent::Key { key: A, down: false }),
            r(500, RecEvent::Key { key: SHIFT, down: true }),
            r(600, RecEvent::Key { key: A, down: true }),
            r(650, RecEvent::Key { key: A, down: false }),
            r(700, RecEvent::Key { key: SHIFT, down: false }),
        ];
        let s = to_steps(&ev, &RecordOptions::default());
        assert_eq!(
            s,
            vec![
                Step::Key { key: A, dir: KeyDir::Press },
                Step::Wait { ms: 420 },
                Step::Key { key: SHIFT, dir: KeyDir::Down },
                Step::Wait { ms: 100 },
                Step::Key { key: A, dir: KeyDir::Press },
                Step::Wait { ms: 50 },
                Step::Key { key: SHIFT, dir: KeyDir::Up },
            ]
        );
        let untimed = to_steps(&ev, &RecordOptions { timing: false, mouse_moves: false });
        assert_eq!(untimed.len(), 4);
    }

    #[test]
    fn clicks_double_clicks_drags_and_wheel() {
        let ev = vec![
            r(0, RecEvent::Button { key: Key::MouseLeft, down: true, x: 10, y: 10 }),
            r(60, RecEvent::Button { key: Key::MouseLeft, down: false, x: 10, y: 10 }),
            r(200, RecEvent::Button { key: Key::MouseLeft, down: true, x: 11, y: 10 }),
            r(250, RecEvent::Button { key: Key::MouseLeft, down: false, x: 11, y: 10 }),
            r(1000, RecEvent::Button { key: Key::MouseRight, down: true, x: 50, y: 50 }),
            r(1010, RecEvent::Move { x: 150, y: 90 }),
            r(1100, RecEvent::Button { key: Key::MouseRight, down: false, x: 150, y: 90 }),
            r(1500, RecEvent::Wheel { key: Key::WheelDown, x: 5, y: 5 }),
            r(1510, RecEvent::Wheel { key: Key::WheelDown, x: 5, y: 5 }),
        ];
        let s = to_steps(&ev, &RecordOptions { mouse_moves: true, timing: false });
        assert_eq!(
            s[0],
            Step::Mouse {
                action: MouseAction::Click { button: MouseButton::Left, count: 2 },
                pos: MousePos::Screen { x: 10, y: 10 }
            }
        );
        assert!(matches!(s[1], Step::Mouse { action: MouseAction::Down { button: MouseButton::Right }, .. }));
        assert!(matches!(s[2], Step::Mouse { action: MouseAction::Move, pos: MousePos::Screen { x: 150, y: 90 } }));
        assert!(matches!(s[3], Step::Mouse { action: MouseAction::Up { .. }, .. }));
        assert!(matches!(s[4], Step::Mouse { action: MouseAction::Wheel { amount: -2, horizontal: false }, .. }));
        assert_eq!(s.len(), 5);
        // With timing, the double click still merges across the short pause.
        let timed = to_steps(&ev[..4], &RecordOptions { mouse_moves: false, timing: true });
        assert_eq!(timed.len(), 1, "{timed:?}");
    }

    #[test]
    fn tidy_drops_stray_releases_and_closes_held_keys() {
        let s = tidy(vec![
            Step::Key { key: Key::Vk(0xA2), dir: KeyDir::Up },
            Step::Wait { ms: 50 },
            Step::Key { key: SHIFT, dir: KeyDir::Down },
            Step::Key { key: A, dir: KeyDir::Press },
            Step::Wait { ms: 50 },
        ]);
        assert_eq!(
            s,
            vec![
                Step::Key { key: SHIFT, dir: KeyDir::Down },
                Step::Key { key: A, dir: KeyDir::Press },
                Step::Key { key: SHIFT, dir: KeyDir::Up },
            ]
        );
    }

    #[test]
    fn clicks_without_moves_and_timing() {
        let b = |t, down, x| r(t, RecEvent::Button { key: Key::MouseLeft, down, x, y: 10 });
        let opt = RecordOptions { mouse_moves: false, timing: false };
        // Two clicks on the same place, seconds apart: two clicks.
        let s = to_steps(&[b(0, true, 10), b(50, false, 10), b(4000, true, 10), b(4050, false, 10)], &opt);
        assert_eq!(s.len(), 2, "{s:?}");
        let s = to_steps(&[b(0, true, 10), b(50, false, 10), b(200, true, 10), b(250, false, 10)], &opt);
        assert_eq!(s.len(), 1);
        // A drag stays a press and a release, though its moves are left out.
        let s = to_steps(&[b(0, true, 10), r(20, RecEvent::Move { x: 90, y: 10 }), b(200, false, 90)], &opt);
        assert!(matches!(s[0], Step::Mouse { action: MouseAction::Down { .. }, .. }));
        assert!(matches!(s[1], Step::Mouse { action: MouseAction::Up { .. }, .. }));
        // A move while a key is down does not split the key press.
        let k = |t, down| r(t, RecEvent::Key { key: A, down });
        let s = to_steps(&[k(0, true), r(10, RecEvent::Move { x: 1, y: 1 }), k(50, false)], &opt);
        assert_eq!(s, vec![Step::Key { key: A, dir: KeyDir::Press }]);
    }

    #[test]
    fn stray_releases_in_the_middle_and_open_buttons() {
        let s = tidy(vec![
            Step::Key { key: SHIFT, dir: KeyDir::Press },
            Step::Key { key: A, dir: KeyDir::Up },
            Step::Mouse { action: MouseAction::Down { button: MouseButton::Left }, pos: MousePos::Current },
        ]);
        assert_eq!(s.len(), 3);
        assert!(matches!(s[2], Step::Mouse { action: MouseAction::Up { button: MouseButton::Left }, .. }));
    }
}
