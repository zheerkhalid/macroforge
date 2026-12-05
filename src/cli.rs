//! Command-line actions: `--list` and `--run "<macro>"`.

use crate::runlog::{Entry, Outcome};
use crate::runner::{RunError, Runner};
use crate::store::Data;
use std::path::Path;
use crate::keys::{Chord, Key, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub fn list(data_dir: &Path) -> i32 {
    let d = Data::load(data_dir);
    if d.library.macros.is_empty() {
        println!("No macros.");
    }
    for m in &d.library.macros {
        let triggers: Vec<String> = m.triggers.iter().map(|t| t.describe()).collect();
        println!(
            "{}{}{}",
            m.name,
            if m.enabled { "" } else { "  (off)" },
            if triggers.is_empty() { String::new() } else { format!("  [{}]", triggers.join("; ")) }
        );
    }
    0
}

/// Whether the stop key is held right now (`down` tells whether a key code
/// is down): the stop chord with exactly its modifiers, or Pause alone.
pub fn stop_key_held(panic: Option<&Chord>, pause: bool, down: &dyn Fn(u16) -> bool) -> bool {
    let mut mods = 0;
    if down(0x11) {
        mods |= MOD_CTRL;
    }
    if down(0x12) {
        mods |= MOD_ALT;
    }
    if down(0x10) {
        mods |= MOD_SHIFT;
    }
    if down(0x5B) || down(0x5C) {
        mods |= MOD_WIN;
    }
    if pause && mods == 0 && down(0x13) {
        return true;
    }
    match panic {
        Some(c) => match c.key {
            Key::Vk(vk) if c.prefix.is_none() => {
                let own = crate::keys::modifier_of_vk(vk);
                down(vk) && (mods & !own) == c.mods
            }
            _ => false,
        },
        None => false,
    }
}

/// Runs a macro: handed to the running MacroForge when there is one,
/// otherwise run here and now.
pub fn run(data_dir: &Path, name: &str) -> i32 {
    if crate::service::send_text(&format!("run {name}")) {
        println!("Asked the running MacroForge to run \"{name}\".");
        return 0;
    }
    let d = Data::load(data_dir);
    let Some(m) = d.library.macro_by_name(name).cloned() else {
        eprintln!("There is no macro called \"{name}\". MacroForge.exe --list shows them.");
        return 2;
    };
    let backend: Arc<dyn crate::backend::Backend> = Arc::new(crate::win::real::RealBackend::new(Arc::new(|t: &str, x: &str| {
        println!("{t}: {x}");
    })));
    if !d.library.needing_confirmation(&m).is_empty() {
        let text = format!(
            "\"{}\" came from an imported file, or runs one, and would start:\n\n{}\n\nRun it?",
            m.name,
            d.library.confirmation_summary(&m).join("\n")
        );
        if !backend.confirm("MacroForge: run an imported macro?", &text) {
            println!("Not run.");
            return 3;
        }
    }
    let start = std::time::Instant::now();
    let cancel = Arc::new(AtomicBool::new(false));
    // No MacroForge (and so no hook) is running: watch the stop key here,
    // so that a macro run from the command line can be stopped like any other.
    let done = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (cancel, done) = (cancel.clone(), done.clone());
        let panic = crate::keys::parse_chord(&d.settings.panic_key).ok();
        let pause = d.settings.pause_stops;
        std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                if stop_key_held(panic.as_ref(), pause, &crate::win::input::is_down) {
                    cancel.store(true, Ordering::SeqCst);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        })
    };
    let mut r = Runner::new(backend.clone(), Arc::new(d.library.clone()), cancel);
    let res = r.run_macro(&m);
    done.store(true, Ordering::SeqCst);
    let _ = watcher.join();
    for line in r.output.borrow().iter() {
        println!("{line}");
    }
    let outcome = match &res {
        Ok(()) => Outcome::Done,
        Err(RunError::Stopped) => Outcome::Stopped,
        Err(e) => Outcome::Failed(e.describe()),
    };
    println!("{}", outcome.label());
    if d.settings.log_runs {
        crate::runlog::append_file(
            data_dir,
            &Entry {
                time: chrono::Local::now().naive_local(),
                name: m.name.clone(),
                trigger: "Command line".into(),
                outcome: outcome.clone(),
                ms: start.elapsed().as_millis() as u64,
                output: vec![],
            },
        );
    }
    if res.is_ok() {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stop_key_is_seen_without_the_hook() {
        let chord = crate::keys::parse_chord("Ctrl+Alt+Esc").unwrap();
        let held = |keys: &'static [u16]| move |vk: u16| keys.contains(&vk);
        assert!(stop_key_held(Some(&chord), true, &held(&[0x11, 0x12, 0x1B])));
        assert!(!stop_key_held(Some(&chord), true, &held(&[0x11, 0x1B])));
        assert!(!stop_key_held(Some(&chord), true, &held(&[0x1B])));
        assert!(stop_key_held(Some(&chord), true, &held(&[0x13])));
        assert!(!stop_key_held(Some(&chord), false, &held(&[0x13])));
        assert!(!stop_key_held(Some(&chord), true, &held(&[0x11, 0x13])));
        assert!(!stop_key_held(None, true, &held(&[0x41])));
    }
}
