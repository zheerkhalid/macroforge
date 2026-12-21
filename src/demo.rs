//! Invented content for `--demo` (screenshots and trying things out).
//! Nothing here touches the PC: the demo runs on the pretend backend.

use crate::keys::{Hotkey, Key, PressKind};
use crate::model::*;
use crate::recorder::{RecEvent, Recorded};
use crate::runlog::{Entry, Kind, Outcome, RunLog, COALESCE};
use jiff::civil::{date, DateTime as NaiveDateTime};
use jiff::SignedDuration;

fn hotkey(keys: &str) -> Trigger {
    Trigger::Hotkey {
        hotkey: Hotkey::new(keys),
    }
}

fn type_text(t: &str) -> Step {
    Step::TypeText {
        text: t.into(),
        method: TypeMethod::Type,
    }
}

fn keys(k: &str) -> Step {
    Step::SendKeys { keys: k.into() }
}

pub fn library() -> Library {
    let mut lib = Library::default();
    lib.profiles.push(Profile {
        name: "Work".into(),
        folders: Some(vec!["".into(), "Work".into(), "Writing".into()]),
    });
    lib.profiles.push(Profile {
        name: "Gaming".into(),
        folders: Some(vec!["Games".into()]),
    });

    // Macros.
    let id = lib.new_id();
    let mut m = Macro::new(id, "Morning setup");
    m.folder = "Work".into();
    m.notes = "Opens the day's tools and lays them out side by side.".into();
    m.triggers = vec![
        hotkey("Ctrl+Alt+M"),
        Trigger::Schedule {
            time: "08:45".into(),
            days: WEEKDAYS,
        },
    ];
    m.steps = vec![
        Step::Comment {
            text: "Mail on the left, notes on the right".into(),
        },
        Step::Open {
            target: "outlook.exe".into(),
            args: String::new(),
        },
        Step::WaitWindow {
            window: WindowMatch::Program("outlook.exe".into()),
            state: WindowState::Exists,
            timeout_ms: 15_000,
        },
        Step::Window {
            window: WindowMatch::Program("outlook.exe".into()),
            op: WindowOp::Snap { to: Snap::Left },
        },
        Step::Open {
            target: "%USERPROFILE%\\Documents\\Notes\\today.md".into(),
            args: String::new(),
        },
        Step::Wait { ms: 1500 },
        Step::Window {
            window: WindowMatch::Active,
            op: WindowOp::Snap { to: Snap::Right },
        },
        Step::Open {
            target: "https://calendar.example.com".into(),
            args: String::new(),
        },
        Step::Notify {
            title: "Good morning".into(),
            text: "Your desk is ready. It is {time}.".into(),
        },
    ];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Clean up copied text");
    m.folder = "Writing".into();
    m.notes = "Trims the clipboard, joins broken lines and pastes it.".into();
    m.triggers = vec![hotkey("Ctrl+Shift+V")];
    m.steps = vec![
        Step::Clipboard {
            op: ClipOp::Transform {
                transform: TextTransform::Trim,
            },
        },
        Step::Clipboard {
            op: ClipOp::Transform {
                transform: TextTransform::Replace("\\s*\\r?\\n\\s*".into(), " ".into()),
            },
        },
        Step::If {
            cond: Condition::Clipboard {
                compare: Compare::IsEmpty,
                value: String::new(),
            },
            not: false,
        },
        Step::Notify {
            title: "Nothing to paste".into(),
            text: "The clipboard has no text.".into(),
        },
        Step::Else,
        keys("Ctrl+V"),
        Step::End,
    ];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Window: always on top");
    m.triggers = vec![hotkey("Ctrl+Alt+T")];
    m.steps = vec![Step::Window {
        window: WindowMatch::Active,
        op: WindowOp::AlwaysOnTop { set: Toggle::Toggle },
    }];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Fill the timesheet row");
    m.folder = "Work".into();
    m.scope = Scope {
        mode: ScopeMode::OnlyIn,
        apps: vec!["excel.exe".into(), "title:Timesheet".into()],
    };
    m.triggers = vec![hotkey("CapsLock & T")];
    m.steps = vec![
        Step::Prompt {
            var: "project".into(),
            message: "Which project?".into(),
            default: "Northwind redesign".into(),
        },
        type_text("{date:%d/%m/%Y}"),
        keys("Tab"),
        type_text("{project}"),
        keys("Tab"),
        type_text("7.5"),
        keys("Enter"),
    ];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Mute while away");
    m.triggers = vec![Trigger::Idle { seconds: 600 }];
    m.steps = vec![
        Step::Media { key: MediaKey::Mute },
        Step::System {
            action: SystemAction::DisplayOff,
        },
    ];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Back up the photos card");
    m.notes = "When a memory card is plugged in, copy new photos to the archive.".into();
    m.triggers = vec![Trigger::UsbDrive];
    m.steps = vec![
        Step::If {
            cond: Condition::FileExists {
                path: "{drive}\\DCIM".into(),
            },
            not: false,
        },
        Step::RunCommand {
            command: "robocopy \"{drive}\\DCIM\" \"D:\\Photos\\Inbox\" /E /XO".into(),
            visible: false,
            wait: true,
            output_var: "copied".into(),
        },
        Step::Notify {
            title: "Photos copied".into(),
            text: "The card in {drive} is backed up.".into(),
        },
        Step::End,
    ];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Rename downloads");
    m.triggers = vec![Trigger::FileCreated {
        folder: "%USERPROFILE%\\Downloads".into(),
        pattern: "invoice*.pdf".into(),
    }];
    m.steps = vec![Step::Script {
        code: "let name = get_var(\"filename\");\nlet day = now(\"%Y-%m-%d\");\nlog(`New invoice: ${name} on ${day}`);\nnotify(\"Invoice saved\", name);".into(),
    }];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Quick save loop");
    m.folder = "Games".into();
    m.scope = Scope {
        mode: ScopeMode::OnlyIn,
        apps: vec!["skyforge.exe".into()],
    };
    m.triggers = vec![Trigger::Hotkey {
        hotkey: Hotkey {
            keys: "F5".into(),
            press: PressKind::Hold { ms: 600 },
            pass_through: false,
        },
    }];
    m.repeat = 0;
    m.steps = vec![keys("F5"), Step::Wait { ms: 120_000 }];
    lib.macros.push(m);

    let id = lib.new_id();
    let mut m = Macro::new(id, "Open project folder");
    m.folder = "Work".into();
    m.triggers = vec![hotkey("Ctrl+K, Ctrl+P")];
    m.steps = vec![Step::Open {
        target: "D:\\Projects".into(),
        args: String::new(),
    }];
    lib.macros.push(m);

    // Snippets.
    let snippets: [(&str, &str, &str, &str); 9] = [
        (";addr", "14 Garden Row\nErbil 44001", "Home address", "Personal"),
        (
            ";sig",
            "Best regards,\nAlex Rivera\nNorthwind Studio · +964 750 000 0000",
            "Email signature",
            "Writing",
        ),
        (";date", "{date:%A, %d %B %Y}", "Today's date", ""),
        (";mtg", "Meeting on {date+1d:%A %d %B} at {choice:Time=10:00|14:00|16:30}, room {field:Room=2B}.", "Meeting note", "Work"),
        ("سڵو", "سڵاو، چۆنی؟ هیوادارم باش بیت.", "Kurdish greeting", "Personal"),
        ("شكر", "شكراً جزيلاً لك على وقتك.", "Arabic thanks", "Personal"),
        (";br", "<br>{cursor}</br>", "HTML line", "Writing"),
        (";ty", "Thank you for your message. I will get back to you by {date+2d:%A}.", "Quick reply", "Writing"),
        (";shrug", "¯\\_(ツ)_/¯", "Shrug", ""),
    ];
    for (abbr, text, label, folder) in snippets {
        let id = lib.new_id();
        let mut s = Snippet::new(id, abbr, text);
        s.label = label.into();
        s.folder = folder.into();
        if abbr == ";sig" {
            s.method = TypeMethod::Paste;
        }
        lib.snippets.push(s);
    }

    // Remaps.
    let remaps: [(RemapFrom, RemapTo, &str); 5] = [
        (RemapFrom::COPILOT, RemapTo::Key(Key::Vk(0xA2)), "Copilot key works as Left Ctrl"),
        (Key::Vk(0x14).into(), RemapTo::Key(Key::Vk(0x1B)), "CapsLock is Esc (and a prefix key)"),
        (Key::Vk(0x5D).into(), RemapTo::Key(Key::Vk(0xA3)), "Menu key is a second right Ctrl"),
        (Key::MouseX1.into(), RemapTo::Shortcut("Ctrl+C".into()), "Back button copies"),
        (Key::Vk(0x2D).into(), RemapTo::Disabled, "No accidental Insert"),
    ];
    for (from, to, note) in remaps {
        let id = lib.new_id();
        lib.remaps.push(Remap {
            id,
            from,
            to,
            enabled: true,
            scope: Scope::default(),
            note: note.into(),
        });
    }
    if let Some(r) = lib.remaps.get_mut(3) {
        r.scope = Scope {
            mode: ScopeMode::NotIn,
            apps: vec!["chrome.exe".into(), "msedge.exe".into()],
        };
    }
    lib
}

pub fn now() -> NaiveDateTime {
    date(2026, 12, 5).at(9, 30, 0, 0)
}

pub fn log() -> RunLog {
    let mut log = RunLog::default();
    let base = now() - SignedDuration::from_mins(90);
    let rows: [(&str, &str, Outcome, u64, i64); 8] = [
        ("Morning setup", "At 08:45 on weekdays", Outcome::Done, 6420, 0),
        ("Clean up copied text", "Ctrl+Shift+V", Outcome::Done, 180, 12),
        ("Fill the timesheet row", "CapsLock & T", Outcome::Done, 2310, 25),
        ("Back up the photos card", "USB drive plugged in", Outcome::Done, 48_200, 33),
        ("Clean up copied text", "Ctrl+Shift+V", Outcome::Skipped("it is still running".into()), 0, 40),
        ("Rename downloads", "New file in Downloads", Outcome::Done, 35, 52),
        ("Quick save loop", "Hold F5", Outcome::Stopped, 361_000, 61),
        (
            "Morning setup",
            "Ctrl+Alt+M",
            Outcome::Failed("Step 3 (Wait for window): outlook.exe did not appear within 15 s".into()),
            15_100,
            80,
        ),
    ];
    // Macro runs, snippet expansions and remap use, oldest first.
    let lib = library();
    let remap = |i: usize| lib.remaps.get(i).map(|r| (r.id, r.log_name())).unwrap_or_default();
    let snippet = |abbr: &str| {
        lib.snippets
            .iter()
            .find(|s| s.abbr == abbr)
            .map(|s| (s.id, s.log_name(), format!("Typed {}", s.abbr)))
            .unwrap_or_default()
    };
    enum Ev {
        Run(&'static str, &'static str, Outcome, u64),
        Remap(usize),
        Snippet(&'static str),
        Switch(bool, &'static str),
    }
    let mut events: Vec<(i64, Ev)> = rows
        .into_iter()
        .map(|(name, trigger, outcome, ms, min)| (min * 60, Ev::Run(name, trigger, outcome, ms)))
        .collect();
    events.push((20 * 60, Ev::Switch(false, "MacroForge paused")));
    events.push((23 * 60, Ev::Switch(true, "MacroForge switched on")));
    events.push((45 * 60 + 12, Ev::Snippet(";addr")));
    for sec in [0, 40, 75] {
        events.push((70 * 60 + sec, Ev::Remap(1)));
    }
    events.push((58 * 60 + 3, Ev::Snippet(";sig")));
    events.push((58 * 60 + 41, Ev::Snippet(";sig")));
    // The Copilot key held as Ctrl for a burst of shortcuts.
    for i in 0..14 {
        events.push((84 * 60 + 5 * i, Ev::Remap(0)));
    }
    events.push((86 * 60 + 30, Ev::Snippet(";ty")));
    events.sort_by_key(|(t, _)| *t);
    for (sec, ev) in events {
        let time = base + SignedDuration::from_secs(sec);
        match ev {
            Ev::Run(name, trigger, outcome, ms) => {
                let mut e = Entry::new(time, name, trigger, outcome);
                e.ms = ms;
                if name == "Rename downloads" {
                    e.output = vec!["New invoice: invoice-2026-117.pdf on 2026-12-05".into()];
                }
                log.push(e);
            }
            Ev::Remap(i) => {
                let (id, name) = remap(i);
                log.note_use(Kind::Remap, id, &name, "Remap", Outcome::Done, time, COALESCE);
            }
            Ev::Snippet(abbr) => {
                let (id, name, trigger) = snippet(abbr);
                log.note_use(Kind::Snippet, id, &name, &trigger, Outcome::Done, time, COALESCE);
            }
            Ev::Switch(on, by) => {
                let name = if on { "Remaps turned on" } else { "Remaps turned off" };
                log.push(Entry::new(time, name, by, Outcome::Done).with_kind(Kind::Remap));
            }
        }
    }
    log
}

/// An invented recording: a click into a form, typing a name, Tab, Enter.
pub fn recording() -> Vec<Recorded> {
    let mut v = Vec::new();
    let mut t = 0u64;
    let mut push = |dt: u64, ev: RecEvent| {
        t += dt;
        v.push(Recorded { t, ev });
    };
    push(0, RecEvent::Button { key: Key::MouseLeft, down: true, x: 640, y: 312 });
    push(90, RecEvent::Button { key: Key::MouseLeft, down: false, x: 640, y: 312 });
    for c in ['R', 'I', 'V', 'E', 'R', 'A'] {
        push(140, RecEvent::Key { key: Key::Vk(c as u16), down: true });
        push(60, RecEvent::Key { key: Key::Vk(c as u16), down: false });
    }
    push(400, RecEvent::Key { key: Key::Vk(0x09), down: true });
    push(70, RecEvent::Key { key: Key::Vk(0x09), down: false });
    push(900, RecEvent::Wheel { key: Key::WheelDown, x: 640, y: 400 });
    push(600, RecEvent::Button { key: Key::MouseLeft, down: true, x: 702, y: 540 });
    push(80, RecEvent::Button { key: Key::MouseLeft, down: false, x: 702, y: 540 });
    push(500, RecEvent::Key { key: Key::Vk(0x0D), down: true });
    push(60, RecEvent::Key { key: Key::Vk(0x0D), down: false });
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_content_is_valid() {
        let lib = library();
        for m in &lib.macros {
            assert!(crate::runner::check_macro(m).is_empty(), "{}: {:?}", m.name, crate::runner::check_macro(m));
        }
        assert!(lib.snippets.len() >= 8);
        let log = log();
        assert_eq!(log.entries.iter().filter(|e| e.kind == Kind::Macro).count(), 8);
        let copilot = &log.entries[1];
        assert_eq!(copilot.title(), "Copilot key → LCtrl · used 14 times");
        assert!(log.entries.iter().any(|e| e.kind == Kind::Snippet && e.count == 2));
        assert!(log.entries.iter().any(|e| e.name == "Remaps turned off"));
        let steps = crate::recorder::tidy(crate::recorder::to_steps(&recording(), &Default::default()));
        assert!(steps.len() >= 4);
    }
}
