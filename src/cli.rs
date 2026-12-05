//! Command-line actions: `--list` and `--run "<macro>"`.

use crate::runlog::{Entry, Outcome};
use crate::runner::{RunError, Runner};
use crate::store::Data;
use std::path::Path;
use std::sync::atomic::AtomicBool;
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
    if m.needs_confirmation() {
        let text = format!(
            "\"{}\" came from an imported file and would start:\n\n{}\n\nRun it?",
            m.name,
            m.sensitive_summary().join("\n")
        );
        if !backend.confirm("MacroForge: run an imported macro?", &text) {
            println!("Not run.");
            return 3;
        }
    }
    let start = std::time::Instant::now();
    let mut r = Runner::new(backend.clone(), Arc::new(d.library.clone()), Arc::new(AtomicBool::new(false)));
    let res = r.run_macro(&m);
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
