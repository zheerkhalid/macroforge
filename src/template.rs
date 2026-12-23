//! Placeholders in snippet and step text.
//!
//! | Placeholder | Becomes |
//! |---|---|
//! | `{date}` `{date:%d.%m.%Y}` | today's date (strftime format) |
//! | `{time}` `{time:%H:%M:%S}` | the time now |
//! | `{datetime}` | date and time |
//! | `{date+1d}` `{date-2w:%A}` | another day (d, w, h, m = minutes) |
//! | `{clipboard}` | the text on the clipboard |
//! | `{cursor}` | where the cursor is left after typing |
//! | `{field:Name}` `{field:Name=default}` | asked when the snippet is used |
//! | `{choice:Name=A\|B\|C}` | a choice, asked when used |
//! | `{snippet:;sig}` | the text of another snippet |
//! | `{var:name}` or `{name}` | a macro variable |
//! | `{random:1-6}` | a whole number in that range |
//! | `{{` `}}` | literal braces |

use jiff::civil::DateTime as NaiveDateTime;
use jiff::SignedDuration;
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Clone, PartialEq, Debug)]
pub enum Token {
    Text(String),
    Date {
        kind: DateKind,
        offset_secs: i64,
        format: Option<String>,
    },
    Clipboard,
    Cursor,
    Field {
        name: String,
        default: String,
    },
    Choice {
        name: String,
        options: Vec<String>,
    },
    Snippet(String),
    Var(String),
    Random(i64, i64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DateKind {
    Date,
    Time,
    DateTime,
}

/// A value the user is asked for before the text is typed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FieldSpec {
    pub name: String,
    pub default: String,
    /// Non-empty for a choice.
    pub options: Vec<String>,
}

fn parse_offset(spec: &str) -> Option<i64> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Some(0);
    }
    let (sign, rest) = match spec.as_bytes()[0] {
        b'+' => (1, &spec[1..]),
        b'-' => (-1, &spec[1..]),
        _ => return None,
    };
    let unit = rest.chars().last()?;
    let n: i64 = rest[..rest.len() - unit.len_utf8()].trim().parse().ok()?;
    let secs = match unit {
        'd' => 86_400,
        'w' => 7 * 86_400,
        'h' => 3600,
        'm' => 60,
        _ => return None,
    };
    Some(sign * n * secs)
}

fn parse_placeholder(inner: &str) -> Option<Token> {
    let (head, arg) = match inner.split_once(':') {
        Some((h, a)) => (h.trim(), Some(a)),
        None => (inner.trim(), None),
    };
    let lower = head.to_ascii_lowercase();
    for (word, kind) in [
        ("datetime", DateKind::DateTime),
        ("date", DateKind::Date),
        ("time", DateKind::Time),
    ] {
        if let Some(rest) = lower.strip_prefix(word) {
            // `{timeout}` or `{date_text}` is a variable, not a date.
            let Some(offset_secs) = parse_offset(rest) else { continue };
            return Some(Token::Date {
                kind,
                offset_secs,
                format: arg.map(|a| a.to_string()).filter(|a| !a.is_empty()),
            });
        }
    }
    match lower.as_str() {
        "clipboard" | "clip" if arg.is_none() => Some(Token::Clipboard),
        "cursor" if arg.is_none() => Some(Token::Cursor),
        "field" | "input" => {
            let a = arg?;
            let (name, default) = match a.split_once('=') {
                Some((n, d)) => (n.trim(), d.to_string()),
                None => (a.trim(), String::new()),
            };
            (!name.is_empty()).then(|| Token::Field {
                name: name.to_string(),
                default,
            })
        }
        "choice" => {
            let (name, opts) = arg?.split_once('=')?;
            let options: Vec<String> = opts
                .split('|')
                .map(|o| o.trim().to_string())
                .filter(|o| !o.is_empty())
                .collect();
            (!name.trim().is_empty() && !options.is_empty()).then(|| Token::Choice {
                name: name.trim().to_string(),
                options,
            })
        }
        "snippet" => {
            let a = arg?.trim();
            (!a.is_empty()).then(|| Token::Snippet(a.to_string()))
        }
        "var" => {
            let a = arg?.trim();
            (!a.is_empty()).then(|| Token::Var(a.to_string()))
        }
        "random" => {
            let (lo, hi) = arg?.split_once('-')?;
            let lo: i64 = lo.trim().parse().ok()?;
            let hi: i64 = hi.trim().parse().ok()?;
            (lo <= hi).then_some(Token::Random(lo, hi))
        }
        _ => {
            // A bare word is a variable (resolved only when it exists).
            let ok = arg.is_none()
                && !inner.chars().any(char::is_whitespace)
                && !head.is_empty()
                && head.len() <= 40
                && head.chars().all(|c| c.is_alphanumeric() || c == '_');
            ok.then(|| Token::Var(head.to_string()))
        }
    }
}

/// Splits text into plain text and placeholders. Unknown `{…}` stays as text.
pub fn parse(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' && chars.get(i + 1) == Some(&'{') {
            buf.push('{');
            i += 2;
            continue;
        }
        if c == '}' && chars.get(i + 1) == Some(&'}') {
            buf.push('}');
            i += 2;
            continue;
        }
        if c == '{' {
            if let Some(len) = chars[i + 1..].iter().position(|&c| c == '}') {
                let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                if !inner.contains('{') {
                    if let Some(tok) = parse_placeholder(&inner) {
                        if !buf.is_empty() {
                            out.push(Token::Text(std::mem::take(&mut buf)));
                        }
                        out.push(tok);
                        i += len + 2;
                        continue;
                    }
                }
            }
        }
        buf.push(c);
        i += 1;
    }
    if !buf.is_empty() {
        out.push(Token::Text(buf));
    }
    out
}

/// Milliseconds since 1970 of a local time (a seed for random numbers).
pub fn epoch_millis(t: NaiveDateTime) -> u64 {
    t.duration_since(jiff::civil::date(1970, 1, 1).at(0, 0, 0, 0)).as_millis() as u64
}

/// Formats a time with a strftime pattern; an invalid pattern gives an error text
/// instead of a crash.
pub fn format_time(t: &NaiveDateTime, pattern: &str) -> String {
    jiff::fmt::strtime::format(pattern, *t).unwrap_or_else(|_| format!("[bad date format {pattern}]"))
}

/// What the text is rendered with.
pub struct Env<'a> {
    pub now: NaiveDateTime,
    pub clipboard: &'a dyn Fn() -> String,
    pub vars: &'a HashMap<String, String>,
    pub snippet: &'a dyn Fn(&str) -> Option<String>,
    pub fields: &'a HashMap<String, String>,
    pub random_seed: u64,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Rendered {
    pub text: String,
    /// How many characters come after `{cursor}` (the caret is moved back that far).
    pub cursor_back: Option<usize>,
}

const MAX_DEPTH: usize = 5;

/// The fields a text (and the snippets it includes) asks for, in order, once each.
pub fn fields(text: &str, snippet: &dyn Fn(&str) -> Option<String>) -> Vec<FieldSpec> {
    let mut out: Vec<FieldSpec> = Vec::new();
    collect_fields(text, snippet, 0, &mut out);
    out
}

fn collect_fields(
    text: &str,
    snippet: &dyn Fn(&str) -> Option<String>,
    depth: usize,
    out: &mut Vec<FieldSpec>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for t in parse(text) {
        match t {
            Token::Field { name, default } => {
                if !out.iter().any(|f| f.name == name) {
                    out.push(FieldSpec {
                        name,
                        default,
                        options: Vec::new(),
                    });
                }
            }
            Token::Choice { name, options } => {
                if !out.iter().any(|f| f.name == name) {
                    out.push(FieldSpec {
                        name,
                        default: options[0].clone(),
                        options,
                    });
                }
            }
            Token::Snippet(abbr) => {
                if let Some(inner) = snippet(&abbr) {
                    collect_fields(&inner, snippet, depth + 1, out);
                }
            }
            _ => {}
        }
    }
}

fn next_random(seed: &mut u64) -> u64 {
    // xorshift64*
    let mut x = (*seed).max(1);
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *seed = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// Fills in the placeholders.
pub fn render(text: &str, env: &Env) -> Rendered {
    let mut seed = env.random_seed;
    let mut out = String::new();
    let mut cursor: Option<usize> = None;
    render_into(text, env, 0, &mut out, &mut cursor, &mut seed);
    let cursor_back = cursor.map(|at| out[at..].chars().count());
    Rendered {
        text: out,
        cursor_back,
    }
}

fn render_into(
    text: &str,
    env: &Env,
    depth: usize,
    out: &mut String,
    cursor: &mut Option<usize>,
    seed: &mut u64,
) {
    for t in parse(text) {
        match t {
            Token::Text(s) => out.push_str(&s),
            Token::Date {
                kind,
                offset_secs,
                format,
            } => {
                let at = env.now.checked_add(SignedDuration::from_secs(offset_secs)).unwrap_or(env.now);
                let pattern = format.unwrap_or_else(|| {
                    match kind {
                        DateKind::Date => "%Y-%m-%d",
                        DateKind::Time => "%H:%M",
                        DateKind::DateTime => "%Y-%m-%d %H:%M",
                    }
                    .to_string()
                });
                out.push_str(&format_time(&at, &pattern));
            }
            Token::Clipboard => out.push_str(&(env.clipboard)()),
            Token::Cursor => {
                if cursor.is_none() {
                    *cursor = Some(out.len());
                }
            }
            Token::Field { name, default } => {
                out.push_str(env.fields.get(&name).map(|s| s.as_str()).unwrap_or(&default))
            }
            Token::Choice { name, options } => out.push_str(
                env.fields
                    .get(&name)
                    .map(|s| s.as_str())
                    .unwrap_or(&options[0]),
            ),
            Token::Snippet(abbr) => {
                if depth < MAX_DEPTH {
                    if let Some(inner) = (env.snippet)(&abbr) {
                        render_into(&inner, env, depth + 1, out, cursor, seed);
                    }
                }
            }
            Token::Var(name) => match env.vars.get(&name) {
                Some(v) => out.push_str(v),
                None => {
                    // Not a variable: keep the text as typed.
                    out.push('{');
                    out.push_str(&name);
                    out.push('}');
                }
            },
            Token::Random(lo, hi) => {
                let span = (hi - lo + 1) as u64;
                let v = lo + (next_random(seed) % span) as i64;
                let _ = write!(out, "{v}");
            }
        }
    }
}

/// Renders text for a step: variables, dates and the clipboard, no fields.
pub fn render_simple(
    text: &str,
    now: NaiveDateTime,
    vars: &HashMap<String, String>,
    clipboard: &dyn Fn() -> String,
) -> String {
    if !text.contains('{') && !text.contains('}') {
        return text.to_string();
    }
    let none = |_: &str| None;
    let fields = HashMap::new();
    render(
        text,
        &Env {
            now,
            clipboard,
            vars,
            snippet: &none,
            fields: &fields,
            random_seed: (now.duration_since(jiff::civil::date(1970, 1, 1).at(0, 0, 0, 0)).as_nanos() as u64).max(1),
        },
    )
    .text
}

/// The placeholders offered by the "Insert" menu: (label, text inserted).
pub const INSERTABLE: &[(&str, &str)] = &[
    ("Date (2026-12-05)", "{date}"),
    ("Date (05/12/2026)", "{date:%d/%m/%Y}"),
    ("Long date (Saturday 5 December 2026)", "{date:%A %-d %B %Y}"),
    ("Time (14:30)", "{time}"),
    ("Date and time", "{datetime}"),
    ("Tomorrow", "{date+1d}"),
    ("Clipboard text", "{clipboard}"),
    ("Cursor position", "{cursor}"),
    ("Fill-in field", "{field:Name}"),
    ("Choice", "{choice:Greeting=Hello|Hi|Dear}"),
    ("Another snippet", "{snippet:;abbr}"),
    ("Variable", "{var:name}"),
    ("Random number", "{random:1-100}"),
];

#[cfg(test)]
mod tests {
    use super::*;
    fn now() -> NaiveDateTime {
        jiff::civil::date(2026, 12, 5).at(14, 30, 5, 0)
    }

    fn env_render(text: &str, fields: &HashMap<String, String>) -> Rendered {
        let vars: HashMap<String, String> =
            [("name".to_string(), "Zana".to_string())].into_iter().collect();
        let clip = || "CLIP".to_string();
        let snip = |abbr: &str| match abbr {
            ";sig" => Some("Regards,\n{field:Sender=Me}".to_string()),
            ";loop" => Some("x{snippet:;loop}".to_string()),
            _ => None,
        };
        render(
            text,
            &Env {
                now: now(),
                clipboard: &clip,
                vars: &vars,
                snippet: &snip,
                fields,
                random_seed: 42,
            },
        )
    }

    #[test]
    fn dates_and_times() {
        let f = HashMap::new();
        assert_eq!(env_render("{date}", &f).text, "2026-12-05");
        assert_eq!(env_render("{date:%d/%m/%Y}", &f).text, "05/12/2026");
        assert_eq!(env_render("{time}", &f).text, "14:30");
        assert_eq!(env_render("{datetime}", &f).text, "2026-12-05 14:30");
        assert_eq!(env_render("{date+1d}", &f).text, "2026-12-06");
        assert_eq!(env_render("{date-1w:%A}", &f).text, "Saturday");
        assert_eq!(env_render("{date:%A %-d %B %Y}", &f).text, "Saturday 5 December 2026");
        assert_eq!(env_render("{time:%H:%M:%S}", &f).text, "14:30:05");
        assert_eq!(env_render("{date+1d:%a %d %b}", &f).text, "Sun 06 Dec");
        assert_eq!(env_render("{time+90m}", &f).text, "16:00");
        assert!(env_render("{date:%Q}", &f).text.contains("bad date format"));
    }

    #[test]
    fn clipboard_cursor_vars_and_escapes() {
        let f = HashMap::new();
        let r = env_render("Dear {name},\n{cursor}\nPS {clipboard}", &f);
        assert_eq!(r.text, "Dear Zana,\n\nPS CLIP");
        assert_eq!(r.cursor_back, Some(8));
        assert_eq!(env_render("{{date}} {unknown} {a b}", &f).text, "{date} {unknown} {a b}");
        assert_eq!(env_render("{var:name}", &f).text, "Zana");
        assert_eq!(env_render("no placeholders", &f).cursor_back, None);
        assert_eq!(env_render("{ نارین }", &f).text, "{ نارین }");
    }

    #[test]
    fn fields_choices_and_nesting() {
        let snip = |abbr: &str| match abbr {
            ";sig" => Some("Regards,\n{field:Sender=Me}".to_string()),
            _ => None,
        };
        let specs = fields(
            "Hi {field:Client}, {choice:Tone=Warm|Formal} {snippet:;sig} {field:Client}",
            &snip,
        );
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0].name, "Client");
        assert_eq!(specs[1].options, vec!["Warm", "Formal"]);
        assert_eq!(specs[1].default, "Warm");
        assert_eq!(specs[2].default, "Me");
        let mut f = HashMap::new();
        f.insert("Client".to_string(), "Rêzan".to_string());
        f.insert("Sender".to_string(), "Hêmin".to_string());
        let r = env_render("Hi {field:Client} {choice:Tone=Warm|Formal}\n{snippet:;sig}", &f);
        assert_eq!(r.text, "Hi Rêzan Warm\nRegards,\nHêmin");
        // Self-including snippets stop at the depth limit.
        let r = env_render("{snippet:;loop}", &f);
        assert_eq!(r.text, "x".repeat(MAX_DEPTH));
    }

    #[test]
    fn random_is_in_range() {
        let f = HashMap::new();
        for _ in 0..5 {
            let v: i64 = env_render("{random:1-6}", &f).text.parse().unwrap();
            assert!((1..=6).contains(&v));
        }
        assert_eq!(env_render("{random:6-1}", &f).text, "{random:6-1}");
    }

    #[test]
    fn simple_render() {
        let vars: HashMap<String, String> =
            [("n".to_string(), "5".to_string())].into_iter().collect();
        assert_eq!(render_simple("n={n} on {date}", now(), &vars, &|| String::new()), "n=5 on 2026-12-05");
        assert_eq!(render_simple("plain", now(), &vars, &|| String::new()), "plain");
    }

    #[test]
    fn insert_menu_entries_parse() {
        for (_, t) in INSERTABLE {
            let toks = parse(t);
            assert_eq!(toks.len(), 1, "{t}");
            assert!(!matches!(toks[0], Token::Text(_)), "{t}");
        }
    }

    #[test]
    fn variables_may_start_with_date_or_time() {
        for name in ["timeout", "timestamp", "datestamp", "date_text"] {
            assert_eq!(parse(&format!("{{{name}}}")), vec![Token::Var(name.to_string())], "{name}");
        }
        assert!(matches!(parse("{date+1d}")[..], [Token::Date { .. }]));
    }
}
