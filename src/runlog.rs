//! The list of macro runs: when, which macro, what started it, how it ended.
//! Only names and results are kept, never typed text or keystrokes.

use chrono::NaiveDateTime;
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done,
    Stopped,
    Failed(String),
    /// Not started (already running, or the user declined the confirmation).
    Skipped(String),
}

impl Outcome {
    pub fn label(&self) -> String {
        match self {
            Outcome::Done => "Done".into(),
            Outcome::Stopped => "Stopped".into(),
            Outcome::Failed(e) => format!("Failed: {e}"),
            Outcome::Skipped(why) => format!("Not run: {why}"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub time: NaiveDateTime,
    pub name: String,
    pub trigger: String,
    pub outcome: Outcome,
    pub ms: u64,
    /// Lines a script wrote with `log()`.
    pub output: Vec<String>,
}

pub const KEEP: usize = 500;

#[derive(Default, Debug, Clone)]
pub struct RunLog {
    pub entries: VecDeque<Entry>,
}

impl RunLog {
    pub fn push(&mut self, e: Entry) {
        self.entries.push_front(e);
        while self.entries.len() > KEEP {
            self.entries.pop_back();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn failures(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e.outcome, Outcome::Failed(_)))
            .count()
    }
}

/// One line for the log file.
pub fn line(e: &Entry) -> String {
    format!(
        "{}\t{}\t{}\t{}\t{} ms",
        e.time.format("%Y-%m-%d %H:%M:%S"),
        e.name.replace(['\t', '\n'], " "),
        e.trigger.replace(['\t', '\n'], " "),
        e.outcome.label().replace(['\t', '\n'], " "),
        e.ms
    )
}

/// Appends to `runs.log` in the data folder; the file is cut back when it grows past 1 MB.
pub fn append_file(dir: &Path, e: &Entry) {
    let path = dir.join("runs.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            let keep: Vec<&str> = text.lines().rev().take(2000).collect();
            let kept: Vec<&str> = keep.into_iter().rev().collect();
            let _ = std::fs::write(&path, kept.join("\n") + "\n");
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{}", line(e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn keeps_the_newest_and_formats_lines() {
        let t = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let mut log = RunLog::default();
        for i in 0..(KEEP + 3) {
            log.push(Entry {
                time: t,
                name: format!("m{i}"),
                trigger: "Ctrl+Alt+K".into(),
                outcome: if i % 2 == 0 { Outcome::Done } else { Outcome::Failed("x".into()) },
                ms: 5,
                output: vec![],
            });
        }
        assert_eq!(log.entries.len(), KEEP);
        assert_eq!(log.entries[0].name, format!("m{}", KEEP + 2));
        assert!(log.failures() > 0);
        assert_eq!(
            line(&log.entries[0]),
            "2026-12-05 10:00:00\tm502\tCtrl+Alt+K\tDone\t5 ms"
        );
    }
}
