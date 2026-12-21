//! `--selftest`: runs the engine against the pretend PC and checks the
//! results. Nothing is typed, clicked or changed on the real PC.

use crate::backend::Backend;
use crate::expand::{Entry, Expander};
use crate::fake::FakeBackend;
use crate::keys::{parse_sequence, Hotkey, Key, PressKind};
use crate::matcher::{Binding, Event, Matcher};
use crate::model::*;
use crate::remap::Remapper;
use crate::runner::{perform_expansion, Runner};
use crate::startup::{DryRun, Startup};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

type R = Result<(), String>;

fn check(cond: bool, what: &str) -> R {
    if cond {
        Ok(())
    } else {
        Err(format!("FAILED: {what}"))
    }
}

fn run(lib: &Library, name: &str, fake: &Arc<FakeBackend>) -> Result<Runner, String> {
    let m = lib.macro_by_name(name).ok_or("no such macro")?.clone();
    let mut r = Runner::new(fake.clone(), Arc::new(lib.clone()), Arc::new(AtomicBool::new(false)));
    r.run_macro(&m).map_err(|e| e.describe())?;
    Ok(r)
}

fn hotkeys(log: &mut Vec<String>) -> R {
    let mut m = Matcher::new(vec![
        Binding::new(1, parse_sequence("Ctrl+Alt+M")?, PressKind::Press, false, Scope::default()),
        Binding::new(2, parse_sequence("Ctrl+K, Ctrl+P")?, PressKind::Press, false, Scope::default()),
        Binding::new(3, parse_sequence("CapsLock & T")?, PressKind::Press, false, Scope::only(&["excel.exe"])),
    ]);
    let app = AppInfo::new("excel.exe", "Book1");
    let mut fired = Vec::new();
    let mut t = 0;
    let mut feed = |m: &mut Matcher, k: u16, down: bool, fired: &mut Vec<u64>| {
        t += 30;
        fired.extend(m.on_event(Event { key: Key::Vk(k), down }, t, &app).fire);
    };
    for (k, d) in [(0xA2, true), (0xA4, true), (0x4D, true), (0x4D, false), (0xA4, false), (0xA2, false)] {
        feed(&mut m, k, d, &mut fired);
    }
    for (k, d) in [(0xA2, true), (0x4B, true), (0x4B, false), (0x50, true), (0x50, false), (0xA2, false)] {
        feed(&mut m, k, d, &mut fired);
    }
    for (k, d) in [(0x14, true), (0x54, true), (0x54, false), (0x14, false)] {
        feed(&mut m, k, d, &mut fired);
    }
    check(fired == vec![1, 2, 3], &format!("chord, sequence and prefix hotkeys fire (got {fired:?})"))?;
    log.push("hotkeys: chord, two-step sequence and CapsLock prefix fire".into());
    Ok(())
}

fn snippets(log: &mut Vec<String>) -> R {
    let mut lib = Library::default();
    lib.snippets.push(Snippet::new(1, "سڵو", "سڵاو، چۆنی؟"));
    let mut s = Snippet::new(2, ";sig", "Best regards,\nAlex");
    s.match_case = true;
    lib.snippets.push(s);
    let mut x = Expander::new(lib.snippets.iter().map(Entry::from_snippet).collect());
    let fake = Arc::new(FakeBackend::new());
    let app = AppInfo::new("notepad.exe", "Notes");
    let mut typed = String::new();
    for c in "Hi سڵو".chars() {
        typed.push(c);
        fake.type_text(&c.to_string())?;
        if let Some(e) = x.on_char(c, &app) {
            let sn = lib.snippets.iter().find(|s| s.id == e.id).unwrap().clone();
            perform_expansion(fake.as_ref(), &lib, &sn, &e)?;
        }
    }
    check(fake.text() == "Hi سڵاو، چۆنی؟", &format!("Kurdish snippet expands (got {:?})", fake.text()))?;
    fake.set_text("");
    x.reset();
    for c in " ;SIG".chars() {
        fake.type_text(&c.to_string())?;
        if let Some(e) = x.on_char(c, &app) {
            let sn = lib.snippets.iter().find(|s| s.id == e.id).unwrap().clone();
            perform_expansion(fake.as_ref(), &lib, &sn, &e)?;
        }
    }
    check(fake.text() == " BEST REGARDS,\nALEX", &format!("case-matching snippet (got {:?})", fake.text()))?;
    log.push("snippets: Kurdish abbreviation and case matching expand in the pretend text box".into());
    Ok(())
}

fn remaps(log: &mut Vec<String>) -> R {
    let mut r = Remapper::new(&[Remap {
        id: 1,
        from: Key::Vk(0x14).into(),
        to: RemapTo::Key(Key::Vk(0x1B)),
        enabled: true,
        scope: Scope::default(),
        note: String::new(),
    }]);
    let app = AppInfo::new("code.exe", "x");
    let out = r.on_event(Event::down(Key::Vk(0x14)), &app).ok_or("CapsLock was not remapped")?;
    check(out == vec![Event::down(Key::Vk(0x1B))], "CapsLock acts as Esc")?;
    log.push("remaps: CapsLock becomes Esc while held".into());

    // The Copilot key (Win+Shift+F23) as Left Ctrl, from a PowerToys file.
    let items = crate::powertoys::parse(r#"{"remapShortcuts":{"global":[{"originalKeys":"91;160;134","exactMatch":false,"operationType":0,"newRemapKeys":"162"}]}}"#)?;
    let mut lib = Library::default();
    crate::powertoys::apply(&items, &[true], &mut lib);
    check(lib.remaps.len() == 1 && lib.remaps[0].from.is_copilot(), "the PowerToys Copilot remap is read")?;
    let mut r = Remapper::new(&lib.remaps);
    let mut feed = |e: Event| {
        r.observe(e);
        r.on_event(e, &app)
    };
    feed(Event::down(Key::Vk(0x5B)));
    feed(Event::down(Key::Vk(0xA0)));
    let out = feed(Event::down(Key::Vk(0x86))).ok_or("the Copilot key was not remapped")?;
    check(out.last() == Some(&Event::down(Key::Vk(0xA2))), "the Copilot key holds Left Ctrl")?;
    check(out.contains(&Event::up(Key::Vk(0x5B))) && out.contains(&Event::down(Key::Vk(0xE8))), "Win is let go of behind a harmless key")?;
    check(feed(Event::up(Key::Vk(0x86))) == Some(vec![Event::up(Key::Vk(0xA2))]), "Left Ctrl is let go of")?;
    check(feed(Event::up(Key::Vk(0x5B))) == Some(vec![]), "the real Win release is kept from the apps")?;
    log.push("remaps: the Copilot key becomes Left Ctrl, without the Start menu".into());
    Ok(())
}

fn macros(log: &mut Vec<String>) -> R {
    let mut lib = Library::default();
    let mut m = Macro::new(1, "Blocks");
    m.steps = vec![
        Step::Repeat { count: 3 },
        Step::TypeText { text: "{loop}".into(), method: TypeMethod::Type },
        Step::End,
        Step::Clipboard { op: ClipOp::Set { text: "  shout  ".into() } },
        Step::Clipboard { op: ClipOp::Transform { transform: TextTransform::Trim } },
        Step::Clipboard { op: ClipOp::Transform { transform: TextTransform::Upper } },
        Step::If { cond: Condition::Clipboard { compare: Compare::Equals, value: "SHOUT".into() }, not: false },
        Step::SendKeys { keys: "Ctrl+V".into() },
        Step::Else,
        Step::TypeText { text: "wrong".into(), method: TypeMethod::Type },
        Step::End,
        Step::Script { code: "let n = 6 * 7; type_text(` ${n}`);".into() },
    ];
    lib.macros.push(m);
    let fake = Arc::new(FakeBackend::new());
    run(&lib, "Blocks", &fake)?;
    check(fake.text() == "123SHOUT 42", &format!("loops, clipboard, if/else and a script (got {:?})", fake.text()))?;
    log.push("macros: repeat, clipboard transforms, if/else and a script run in order".into());
    Ok(())
}

fn startup_and_import(log: &mut Vec<String>) -> R {
    let s = DryRun::default();
    s.set(true)?;
    check(s.enabled(), "start-with-Windows goes through the dry run")?;
    let mut src = Library::default();
    let mut m = Macro::new(1, "Cleanup");
    m.steps.push(Step::RunCommand { command: "del /q %TEMP%\\x".into(), visible: false, wait: true, output_var: String::new() });
    src.macros.push(m);
    let text = crate::store::export(&src, None);
    let mut lib = Library::default();
    crate::store::import(&text, &mut lib)?;
    check(lib.macros[0].needs_confirmation(), "imported commands ask first")?;
    log.push("safety: imported command macros need confirmation; startup uses a dry run".into());
    Ok(())
}

fn demo(log: &mut Vec<String>) -> R {
    let lib = crate::demo::library();
    for m in &lib.macros {
        let problems = crate::runner::check_macro(m);
        check(problems.is_empty(), &format!("demo macro {} is valid: {problems:?}", m.name))?;
    }
    let d = crate::store::Data { version: 1, settings: Default::default(), library: lib };
    let cfg = crate::engine::hook_config(&d);
    check(!cfg.bindings.is_empty() && !cfg.snippets.is_empty(), "the demo has hotkeys and snippets")?;
    let _ = Hotkey::new("Ctrl+A");
    log.push(format!("demo: {} macros, {} snippets, {} remaps are valid", d.library.macros.len(), d.library.snippets.len(), d.library.remaps.len()));
    Ok(())
}

pub fn run_all() -> Result<Vec<String>, String> {
    let mut log = Vec::new();
    hotkeys(&mut log)?;
    snippets(&mut log)?;
    remaps(&mut log)?;
    macros(&mut log)?;
    startup_and_import(&mut log)?;
    demo(&mut log)?;
    Ok(log)
}

#[cfg(test)]
mod tests {
    #[test]
    fn selftest_passes() {
        let log = super::run_all().unwrap();
        assert_eq!(log.len(), 7);
    }
}
