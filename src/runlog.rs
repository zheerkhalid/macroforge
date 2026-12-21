//! The list of runs: macros, snippet expansions and remap use; when, which
//! one, what started it, how it ended. Only names and results are kept,
//! never typed text or keystrokes: a snippet by its name, a remap by its
//! own keys ("Copilot key → LCtrl").
//!
//! Snippets and remaps can be used many times a minute, so uses close
//! together are coalesced into one entry ("used 14 times") that is updated
//! in place, and written to the log file once it is finished.

use jiff::civil::DateTime as NaiveDateTime;
use jiff::SignedDuration;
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

/// What an entry is about (the Log page filter).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Macro,
    Snippet,
    Remap,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Macro => "Macro",
            Kind::Snippet => "Snippet",
            Kind::Remap => "Remap",
        }
    }
}

/// The Log page filter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Macros,
    Snippets,
    Remaps,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Macros, Filter::Snippets, Filter::Remaps];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Macros => "Macros",
            Filter::Snippets => "Snippets",
            Filter::Remaps => "Remaps",
        }
    }

    /// Whether the entry is shown; `only_problems` keeps failures and skipped runs.
    pub fn shows(self, e: &Entry, only_problems: bool) -> bool {
        let kind = match self {
            Filter::All => true,
            Filter::Macros => e.kind == Kind::Macro,
            Filter::Snippets => e.kind == Kind::Snippet,
            Filter::Remaps => e.kind == Kind::Remap,
        };
        kind && (!only_problems || e.is_problem())
    }
}

/// Uses of the same snippet or remap less than this far apart share one entry.
pub const COALESCE: SignedDuration = SignedDuration::from_secs(60);

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    /// The last use, for coalesced entries.
    pub time: NaiveDateTime,
    pub name: String,
    pub trigger: String,
    pub outcome: Outcome,
    pub ms: u64,
    /// Lines a script wrote with `log()`.
    pub output: Vec<String>,
    pub kind: Kind,
    /// The snippet or remap id (coalescing); 0 for macros and notes.
    pub source: u64,
    /// How many uses this entry stands for.
    pub count: u32,
    /// The first use.
    pub first: NaiveDateTime,
    /// Still taking uses: not written to the log file yet.
    pub open: bool,
}

impl Entry {
    pub fn new(time: NaiveDateTime, name: impl Into<String>, trigger: impl Into<String>, outcome: Outcome) -> Entry {
        Entry {
            time,
            name: name.into(),
            trigger: trigger.into(),
            outcome,
            ms: 0,
            output: vec![],
            kind: Kind::Macro,
            source: 0,
            count: 1,
            first: time,
            open: false,
        }
    }

    pub fn with_kind(mut self, kind: Kind) -> Entry {
        self.kind = kind;
        self
    }

    pub fn is_problem(&self) -> bool {
        matches!(self.outcome, Outcome::Failed(_) | Outcome::Skipped(_))
    }

    /// The name with the number of uses: "Copilot key → LCtrl · used 14 times".
    pub fn title(&self) -> String {
        if self.count > 1 {
            format!("{} · used {} times", self.name, self.count)
        } else {
            self.name.clone()
        }
    }

    /// When: one time, or the first and last use of a coalesced entry.
    pub fn when(&self) -> String {
        let full = |t: &NaiveDateTime| t.strftime("%d %b %H:%M:%S").to_string();
        if self.count > 1 && self.first != self.time {
            let last = if self.first.date() == self.time.date() {
                self.time.strftime("%H:%M:%S").to_string()
            } else {
                full(&self.time)
            };
            format!("{} – {last}", full(&self.first))
        } else {
            full(&self.time)
        }
    }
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

    /// One use of a snippet or remap. Joins the newest entry of the same
    /// source and result if its last use was at most `window` ago (the entry
    /// moves to the top and counts one more), otherwise starts a new entry.
    /// Returns true when it joined.
    #[allow(clippy::too_many_arguments)]
    pub fn note_use(
        &mut self,
        kind: Kind,
        source: u64,
        name: &str,
        trigger: &str,
        outcome: Outcome,
        time: NaiveDateTime,
        window: SignedDuration,
    ) -> bool {
        let found = self
            .entries
            .iter()
            .position(|e| e.kind == kind && e.source == source && e.source != 0);
        if let Some(i) = found {
            let e = &self.entries[i];
            let gap = time.duration_since(e.time);
            if e.open && e.outcome == outcome && e.trigger == trigger && gap <= window && gap >= -window {
                let mut e = self.entries.remove(i).expect("found above");
                e.count = e.count.saturating_add(1);
                if time > e.time {
                    e.time = time;
                }
                if time < e.first {
                    e.first = time;
                }
                e.name = name.to_string();
                self.entries.push_front(e);
                return true;
            }
        }
        let mut e = Entry::new(time, name, trigger, outcome).with_kind(kind);
        e.source = source;
        e.open = true;
        self.push(e);
        false
    }

    /// Entries whose last use is more than `window` before `now`: no longer
    /// open, ready for the log file (oldest first). `window` 0 takes them all.
    pub fn take_closed(&mut self, now: NaiveDateTime, window: SignedDuration) -> Vec<Entry> {
        let mut out = Vec::new();
        for e in self.entries.iter_mut().rev() {
            if e.open && (window.is_zero() || now.duration_since(e.time) > window) {
                e.open = false;
                out.push(e.clone());
            }
        }
        out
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
    let name = if e.count > 1 {
        format!("{} (until {})", e.title(), e.time.strftime("%H:%M:%S"))
    } else {
        e.name.clone()
    };
    format!(
        "{}\t{}\t{}\t{}\t{} ms",
        e.first.strftime("%Y-%m-%d %H:%M:%S"),
        name.replace(['\t', '\n'], " "),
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

    #[test]
    fn keeps_the_newest_and_formats_lines() {
        let t = jiff::civil::date(2026, 12, 5).at(10, 0, 0, 0);
        let mut log = RunLog::default();
        for i in 0..(KEEP + 3) {
            let mut e = Entry::new(t, format!("m{i}"), "Ctrl+Alt+K", if i % 2 == 0 { Outcome::Done } else { Outcome::Failed("x".into()) });
            e.ms = 5;
            log.push(e);
        }
        assert_eq!(log.entries.len(), KEEP);
        assert_eq!(log.entries[0].name, format!("m{}", KEEP + 2));
        assert!(log.failures() > 0);
        assert_eq!(
            line(&log.entries[0]),
            "2026-12-05 10:00:00\tm502\tCtrl+Alt+K\tDone\t5 ms"
        );
    }

    fn at(h: i8, m: i8, sec: i8) -> NaiveDateTime {
        jiff::civil::date(2026, 12, 5).at(h, m, sec, 0)
    }

    #[test]
    fn uses_close_together_share_one_entry() {
        let mut log = RunLog::default();
        let name = "Copilot key → LCtrl";
        // 14 presses, 5 s apart, with a macro run in between.
        for i in 0..14 {
            let t = at(9, 0, 0) + SignedDuration::from_secs(5 * i);
            let joined = log.note_use(Kind::Remap, 7, name, "Remap", Outcome::Done, t, COALESCE);
            assert_eq!(joined, i > 0);
            if i == 3 {
                log.push(Entry::new(t, "Morning setup", "Ctrl+Alt+M", Outcome::Done));
            }
        }
        assert_eq!(log.entries.len(), 2);
        let e = &log.entries[0];
        assert_eq!(e.kind, Kind::Remap);
        assert_eq!(e.count, 14);
        assert_eq!(e.first, at(9, 0, 0));
        assert_eq!(e.time, at(9, 1, 5));
        assert_eq!(e.title(), "Copilot key → LCtrl · used 14 times");
        assert_eq!(e.when(), "05 Dec 09:00:00 – 09:01:05");
        // Another remap gets its own entry.
        log.note_use(Kind::Remap, 8, "CapsLock → Esc", "Remap", Outcome::Done, at(9, 1, 6), COALESCE);
        assert_eq!(log.entries.len(), 3);
        // More than 60 s after the last use: a new entry.
        assert!(!log.note_use(Kind::Remap, 7, name, "Remap", Outcome::Done, at(9, 2, 6), COALESCE));
        assert_eq!(log.entries.len(), 4);
        assert_eq!(log.entries[0].count, 1);
        assert_eq!(log.entries[0].title(), name);
        // A snippet with the same id is another thing; a failure is not merged with successes.
        log.note_use(Kind::Snippet, 7, ";addr", "Typed", Outcome::Done, at(9, 2, 7), COALESCE);
        log.note_use(Kind::Snippet, 7, ";addr", "Typed", Outcome::Failed("x".into()), at(9, 2, 8), COALESCE);
        assert_eq!(log.entries.len(), 6);
    }

    #[test]
    fn finished_groups_are_closed_once_for_the_file() {
        let mut log = RunLog::default();
        for i in 0..3 {
            log.note_use(Kind::Remap, 1, "A → B", "Remap", Outcome::Done, at(9, 0, i * 10), COALESCE);
        }
        assert!(log.take_closed(at(9, 0, 50), COALESCE).is_empty(), "still open");
        let closed = log.take_closed(at(9, 1, 21), COALESCE);
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].count, 3);
        assert_eq!(line(&closed[0]), "2026-12-05 09:00:00\tA → B · used 3 times (until 09:00:20)\tRemap\tDone\t0 ms");
        assert!(log.take_closed(at(9, 5, 0), COALESCE).is_empty(), "taken once");
        // A closed entry does not take more uses.
        log.note_use(Kind::Remap, 1, "A → B", "Remap", Outcome::Done, at(9, 1, 22), COALESCE);
        assert_eq!(log.entries.len(), 2);
        // Quitting takes everything open.
        assert_eq!(log.take_closed(at(9, 1, 22), SignedDuration::ZERO).len(), 1);
    }

    #[test]
    fn the_filter_picks_kinds_and_problems() {
        let t = at(9, 0, 0);
        let m = Entry::new(t, "m", "x", Outcome::Done);
        let bad = Entry::new(t, "m", "x", Outcome::Failed("no".into()));
        let s = Entry::new(t, "s", "x", Outcome::Done).with_kind(Kind::Snippet);
        let r = Entry::new(t, "r", "x", Outcome::Done).with_kind(Kind::Remap);
        let all = [&m, &bad, &s, &r];
        let count = |f: Filter, p: bool| all.iter().filter(|e| f.shows(e, p)).count();
        assert_eq!(count(Filter::All, false), 4);
        assert_eq!(count(Filter::Macros, false), 2);
        assert_eq!(count(Filter::Snippets, false), 1);
        assert_eq!(count(Filter::Remaps, false), 1);
        assert_eq!(count(Filter::All, true), 1);
        assert_eq!(count(Filter::Remaps, true), 0);
    }
}
