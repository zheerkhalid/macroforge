//! Watches typed characters for snippet abbreviations. Pure logic: the hook
//! turns key presses into characters (in the keyboard layout of the app in
//! front, so Kurdish and Arabic abbreviations work) and feeds them here.

use crate::model::{AppInfo, ExpandWhen, Scope, Snippet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaseStyle {
    AsIs,
    /// The abbreviation was typed with a capital first letter.
    Capitalize,
    /// The abbreviation was typed in capitals.
    Upper,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Expansion {
    pub id: u64,
    /// Characters to delete (the abbreviation, plus the word-end character).
    pub erase: usize,
    /// The word-end character, typed again after the expansion.
    pub delimiter: Option<char>,
    pub case: CaseStyle,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u64,
    pub abbr: Vec<char>,
    pub when: ExpandWhen,
    pub match_case: bool,
    pub inside_words: bool,
    pub scope: Scope,
}

impl Entry {
    pub fn from_snippet(s: &Snippet) -> Entry {
        Entry {
            id: s.id,
            abbr: s.abbr.chars().collect(),
            when: s.when,
            match_case: s.match_case,
            inside_words: s.inside_words,
            scope: s.scope.clone(),
        }
    }
}

const BUFFER: usize = 80;

#[derive(Default)]
pub struct Expander {
    entries: Vec<Entry>,
    buf: Vec<char>,
}

/// Characters that end a word.
pub fn is_delimiter(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '.' | ',' | '!' | '?' | ':' | ')' | ']' | '}' | '"' | '\'' | '-' | '/' | '،' | '؟' | '؛'
        )
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Applies a case style to an expansion text.
pub fn apply_case(text: &str, case: CaseStyle) -> String {
    match case {
        CaseStyle::AsIs => text.to_string(),
        CaseStyle::Upper => text.to_uppercase(),
        CaseStyle::Capitalize => {
            // The first letter, skipping leading spaces and symbols.
            let mut out = String::with_capacity(text.len());
            let mut done = false;
            for c in text.chars() {
                if !done && c.is_alphabetic() {
                    out.extend(c.to_uppercase());
                    done = true;
                } else {
                    out.push(c);
                }
            }
            out
        }
    }
}

impl Expander {
    pub fn new(entries: Vec<Entry>) -> Expander {
        Expander {
            entries,
            buf: Vec::new(),
        }
    }

    pub fn set_entries(&mut self, entries: Vec<Entry>) {
        self.entries = entries;
        self.buf.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Forget what was typed (click, arrow keys, another window …).
    pub fn reset(&mut self) {
        self.buf.clear();
    }

    pub fn backspace(&mut self) {
        self.buf.pop();
    }

    /// What has been typed recently (for tests).
    pub fn buffer(&self) -> String {
        self.buf.iter().collect()
    }

    /// How `typed` matches `abbr`, if it does.
    fn case_of(entry: &Entry, typed: &[char]) -> Option<CaseStyle> {
        if typed.len() != entry.abbr.len() {
            return None;
        }
        if typed == entry.abbr.as_slice() {
            return Some(CaseStyle::AsIs);
        }
        if !entry.match_case {
            return None;
        }
        let same = typed
            .iter()
            .zip(&entry.abbr)
            .all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()));
        if !same {
            return None;
        }
        let letters: Vec<char> = typed.iter().copied().filter(|c| c.is_alphabetic()).collect();
        let has_upper_letters = letters.iter().any(|c| c.is_uppercase());
        if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
            return Some(CaseStyle::Upper);
        }
        if let Some(first) = letters.first() {
            if first.is_uppercase() && has_upper_letters {
                return Some(CaseStyle::Capitalize);
            }
        }
        Some(CaseStyle::AsIs)
    }

    /// Whether the text before the abbreviation allows it to start here.
    fn boundary_ok(&self, entry: &Entry, end: usize) -> bool {
        if entry.inside_words {
            return true;
        }
        let start = end - entry.abbr.len();
        match start.checked_sub(1).map(|i| self.buf[i]) {
            None => true,
            Some(c) => !is_word_char(c) || !entry.abbr.first().is_some_and(|f| is_word_char(*f)),
        }
    }

    /// The longest snippet whose abbreviation ends the buffer at `end`.
    fn best(&self, end: usize, when: ExpandWhen, app: &AppInfo) -> Option<(u64, usize, CaseStyle)> {
        let mut best: Option<(u64, usize, CaseStyle)> = None;
        for e in &self.entries {
            if e.when != when || e.abbr.is_empty() || e.abbr.len() > end {
                continue;
            }
            let typed = &self.buf[end - e.abbr.len()..end];
            let Some(case) = Self::case_of(e, typed) else {
                continue;
            };
            if !self.boundary_ok(e, end) || !e.scope.allows(app) {
                continue;
            }
            if best.is_none_or(|(_, len, _)| e.abbr.len() > len) {
                best = Some((e.id, e.abbr.len(), case));
            }
        }
        best
    }

    /// One typed character. Returns the snippet to expand, if any.
    pub fn on_char(&mut self, c: char, app: &AppInfo) -> Option<Expansion> {
        if self.entries.is_empty() {
            return None;
        }
        if c == '\u{8}' {
            self.backspace();
            return None;
        }
        if c.is_control() && !matches!(c, '\r' | '\n' | '\t') {
            self.reset();
            return None;
        }
        let c = if c == '\r' { '\n' } else { c };
        // Word-end snippets: the abbreviation followed by this delimiter.
        if is_delimiter(c) {
            let end = self.buf.len();
            if let Some((id, len, case)) = self.best(end, ExpandWhen::WordEnd, app) {
                self.buf.clear();
                return Some(Expansion {
                    id,
                    erase: len + 1,
                    delimiter: Some(c),
                    case,
                });
            }
        }
        self.buf.push(c);
        if self.buf.len() > BUFFER {
            let cut = self.buf.len() - BUFFER;
            self.buf.drain(..cut);
        }
        let end = self.buf.len();
        if let Some((id, len, case)) = self.best(end, ExpandWhen::Immediately, app) {
            self.buf.clear();
            return Some(Expansion {
                id,
                erase: len,
                delimiter: None,
                case,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> AppInfo {
        AppInfo::new("notepad.exe", "x")
    }

    fn ex(snips: &[Snippet]) -> Expander {
        Expander::new(snips.iter().map(Entry::from_snippet).collect())
    }

    fn typed(e: &mut Expander, s: &str) -> Option<Expansion> {
        let mut last = None;
        for c in s.chars() {
            if let Some(x) = e.on_char(c, &app()) {
                last = Some(x);
            }
        }
        last
    }

    #[test]
    fn immediate_expansion() {
        let mut e = ex(&[Snippet::new(1, ";addr", "1 Main St")]);
        let x = typed(&mut e, "see ;addr").unwrap();
        assert_eq!(x.id, 1);
        assert_eq!(x.erase, 5);
        assert_eq!(x.delimiter, None);
        assert_eq!(x.case, CaseStyle::AsIs);
        assert!(e.buffer().is_empty());
        // Backspace corrects a typo.
        assert!(typed(&mut e, ";adx").is_none());
        e.on_char('\u{8}', &app());
        assert!(typed(&mut e, "dr").is_some());
    }

    #[test]
    fn word_end_keeps_the_delimiter() {
        let mut s = Snippet::new(2, "brb", "be right back");
        s.when = ExpandWhen::WordEnd;
        let mut e = ex(&[s]);
        assert!(typed(&mut e, "brb").is_none());
        let x = e.on_char(' ', &app()).unwrap();
        assert_eq!(x.erase, 4);
        assert_eq!(x.delimiter, Some(' '));
        // Not inside a word.
        assert!(typed(&mut e, "xbrb ").is_none());
        // Enter arrives as \r.
        typed(&mut e, "brb");
        assert_eq!(e.on_char('\r', &app()).unwrap().delimiter, Some('\n'));
    }

    #[test]
    fn case_matching() {
        let mut s = Snippet::new(3, "sig", "kind regards");
        s.when = ExpandWhen::WordEnd;
        let mut e = ex(&[s.clone()]);
        assert_eq!(typed(&mut e, "Sig ").unwrap().case, CaseStyle::Capitalize);
        assert_eq!(typed(&mut e, "SIG ").unwrap().case, CaseStyle::Upper);
        assert_eq!(typed(&mut e, "sig ").unwrap().case, CaseStyle::AsIs);
        s.match_case = false;
        let mut e = ex(&[s]);
        assert!(typed(&mut e, "Sig ").is_none());
        assert_eq!(apply_case("kind regards", CaseStyle::Capitalize), "Kind regards");
        assert_eq!(apply_case("kind", CaseStyle::Upper), "KIND");
        assert_eq!(apply_case("«ok»", CaseStyle::Capitalize), "«Ok»");
    }

    #[test]
    fn longest_abbreviation_wins_and_scope_applies() {
        let mut e = ex(&[Snippet::new(1, ";a", "A"), Snippet::new(2, "x;a", "XA")]);
        assert_eq!(typed(&mut e, "x;a").unwrap().id, 2);
        let mut only = Snippet::new(3, ";w", "W");
        only.scope = Scope::only(&["winword.exe"]);
        let mut e = ex(&[only]);
        assert!(typed(&mut e, ";w").is_none());
    }

    #[test]
    fn kurdish_and_arabic_abbreviations() {
        // Sorani Kurdish and Arabic abbreviations, typed in those layouts.
        let mut e = ex(&[
            Snippet::new(1, "سڵو", "سڵاو، چۆنی؟"),
            Snippet::new(2, "؛شكر", "شكراً جزيلاً"),
        ]);
        let x = typed(&mut e, "ئەڵێم سڵو").unwrap();
        assert_eq!(x.id, 1);
        assert_eq!(x.erase, 3);
        assert_eq!(typed(&mut e, " ؛شكر").unwrap().id, 2);
        // Arabic comma and question mark end words.
        assert!(is_delimiter('،') && is_delimiter('؟'));
    }

    #[test]
    fn inside_words_option() {
        let mut s = Snippet::new(1, "teh", "the");
        s.inside_words = true;
        let mut e = ex(&[s]);
        assert!(typed(&mut e, "xteh").is_some());
    }

    #[test]
    fn control_characters_reset() {
        let mut e = ex(&[Snippet::new(1, ";x", "X")]);
        typed(&mut e, ";");
        e.on_char('\u{1b}', &app());
        assert!(typed(&mut e, "x").is_none());
    }
}
