//! Runs macros: compiles the flat step list (with `If … Else … End`,
//! `Repeat … End`, `While … End`) into blocks, then performs each step
//! through a [`Backend`]. Also performs snippet expansions.
//!
//! Every wait is cut into short slices that check the stop flag, so the
//! panic key ends a macro within a few tens of milliseconds.

use crate::backend::{color_close, find_image, parse_color, snap_rect, Backend, Bitmap, WinInfo};
use crate::expand::{apply_case, Expansion};
use crate::keys::{parse_send, Key};
use crate::matcher::Event;
use crate::model::*;
use crate::remap::shortcut_events;
use crate::template::{self, Env, FieldSpec};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, PartialEq, Debug)]
pub enum RunError {
    /// Stopped by the panic key, the Stop button or a cancelled prompt.
    Stopped,
    Failed { step: Option<usize>, message: String },
}

impl RunError {
    pub fn fail(step: usize, message: impl Into<String>) -> RunError {
        RunError::Failed {
            step: Some(step),
            message: message.into(),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            RunError::Stopped => "Stopped".into(),
            RunError::Failed {
                step: Some(i),
                message,
            } => format!("Step {}: {message}", i + 1),
            RunError::Failed { step: None, message } => message.clone(),
        }
    }
}

/// A block structure built from the flat list. Indexes point into the steps.
#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    Step(usize),
    If {
        at: usize,
        then: Vec<Node>,
        els: Vec<Node>,
    },
    Loop {
        at: usize,
        body: Vec<Node>,
    },
    Break(usize),
}

enum Term {
    End(usize),
    Else(usize),
}

fn parse_block(steps: &[Step], pos: &mut usize, loops: usize) -> Result<(Vec<Node>, Option<Term>), (usize, String)> {
    let mut nodes = Vec::new();
    while *pos < steps.len() {
        let i = *pos;
        *pos += 1;
        match &steps[i] {
            Step::If { .. } => {
                let (then, term) = parse_block(steps, pos, loops)?;
                match term {
                    Some(Term::End(_)) => nodes.push(Node::If {
                        at: i,
                        then,
                        els: Vec::new(),
                    }),
                    Some(Term::Else(_)) => {
                        let (els, term2) = parse_block(steps, pos, loops)?;
                        match term2 {
                            Some(Term::End(_)) => nodes.push(Node::If { at: i, then, els }),
                            Some(Term::Else(j)) => {
                                return Err((j, "This If already has an Else.".into()))
                            }
                            None => return Err((i, "This If has no End.".into())),
                        }
                    }
                    None => return Err((i, "This If has no End.".into())),
                }
            }
            Step::Repeat { .. } | Step::While { .. } => {
                let (body, term) = parse_block(steps, pos, loops + 1)?;
                match term {
                    Some(Term::End(_)) => nodes.push(Node::Loop { at: i, body }),
                    Some(Term::Else(j)) => return Err((j, "Else belongs to an If, not a loop.".into())),
                    None => return Err((i, "This loop has no End.".into())),
                }
            }
            Step::Else => return Ok((nodes, Some(Term::Else(i)))),
            Step::End => return Ok((nodes, Some(Term::End(i)))),
            Step::Break => {
                if loops == 0 {
                    return Err((i, "\"Leave the loop\" is only allowed inside Repeat or While.".into()));
                }
                nodes.push(Node::Break(i));
            }
            _ => nodes.push(Node::Step(i)),
        }
    }
    Ok((nodes, None))
}

/// Builds the block structure, or says which step is wrong.
pub fn compile(steps: &[Step]) -> Result<Vec<Node>, (usize, String)> {
    let mut pos = 0;
    let (nodes, term) = parse_block(steps, &mut pos, 0)?;
    match term {
        None => Ok(nodes),
        Some(Term::End(i)) => Err((i, "This End has no If, Repeat or While to close.".into())),
        Some(Term::Else(i)) => Err((i, "This Else has no If.".into())),
    }
}

/// How deep each step is nested, for indenting the list.
pub fn indents(steps: &[Step]) -> Vec<usize> {
    let mut depth: usize = 0;
    steps
        .iter()
        .map(|s| match s {
            Step::End => {
                depth = depth.saturating_sub(1);
                depth
            }
            Step::Else => depth.saturating_sub(1),
            s if s.opens_block() => {
                depth += 1;
                depth - 1
            }
            _ => depth,
        })
        .collect()
}

/// Problems with a single step that can be seen without running it.
pub fn check_step(step: &Step) -> Option<String> {
    let regex_ok = |p: &str| regex::Regex::new(p).err().map(|e| format!("The pattern is not valid: {e}"));
    match step {
        Step::SendKeys { keys } => parse_send(keys).err(),
        Step::TypeText { text, .. } if text.is_empty() => Some("There is no text to type.".into()),
        Step::Open { target, .. } if target.trim().is_empty() => Some("Choose what to open.".into()),
        Step::RunCommand { command, .. } if command.trim().is_empty() => {
            Some("Type the command to run.".into())
        }
        Step::WaitPixel { color, .. }
        | Step::If { cond: Condition::PixelIs { color, .. }, .. }
        | Step::While { cond: Condition::PixelIs { color, .. }, .. }
            if parse_color(color).is_none() =>
        {
            Some("Write the colour as #RRGGBB.".into())
        }
        Step::Clipboard {
            op: ClipOp::Transform {
                transform: TextTransform::Replace(p, _),
            },
        } => regex_ok(p),
        Step::If {
            cond: Condition::Clipboard { compare: Compare::Matches, value },
            ..
        }
        | Step::If {
            cond: Condition::Variable { compare: Compare::Matches, value, .. },
            ..
        }
        | Step::While {
            cond: Condition::Clipboard { compare: Compare::Matches, value },
            ..
        }
        | Step::While {
            cond: Condition::Variable { compare: Compare::Matches, value, .. },
            ..
        } => regex_ok(value),
        Step::Window {
            window: WindowMatch::TitleRegex(r),
            ..
        } => regex_ok(r),
        Step::SetVar { name, .. } | Step::Prompt { var: name, .. } if !valid_var(name) => {
            Some("Variable names use letters, digits and _ only.".into())
        }
        Step::Script { code } => crate::script::check_syntax(code).err(),
        Step::Repeat { count: 0 } => Some("Repeat at least once.".into()),
        Step::RunMacro { name } if name.trim().is_empty() => Some("Choose a macro.".into()),
        _ => None,
    }
}

pub fn valid_var(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Every problem in a macro: (step index or None, message).
pub fn check_macro(m: &Macro) -> Vec<(Option<usize>, String)> {
    let mut out = Vec::new();
    if let Err((i, msg)) = compile(&m.steps) {
        out.push((Some(i), msg));
    }
    for (i, s) in m.steps.iter().enumerate() {
        if let Some(msg) = check_step(s) {
            out.push((Some(i), msg));
        }
    }
    for t in &m.triggers {
        if let Trigger::Hotkey { hotkey } = t {
            if let Err(e) = hotkey.chords() {
                out.push((None, format!("Hotkey \"{}\": {e}", hotkey.keys)));
            }
        }
    }
    out
}

enum CopyError {
    Run(RunError),
    Text(String),
}

impl From<String> for CopyError {
    fn from(e: String) -> CopyError {
        CopyError::Text(e)
    }
}

enum Flow {
    Normal,
    Break,
}

/// Finds a window by a match (the text may contain variables already filled in).
pub fn find_window(b: &dyn Backend, m: &WindowMatch) -> Option<WinInfo> {
    match m {
        WindowMatch::Active => b.active_window(),
        _ => b.windows().into_iter().find(|w| m.matches(&w.exe, &w.title)),
    }
}

/// Presses keys written as text ("Ctrl+C, Tab*2").
pub fn send_keys(b: &dyn Backend, keys: &str) -> Result<(), String> {
    let parts = parse_send(keys)?;
    b.send(&shortcut_events(&parts))
}

fn tap(b: &dyn Backend, key: Key, times: usize) -> Result<(), String> {
    if times == 0 {
        return Ok(());
    }
    let mut evs = Vec::with_capacity(times * 2);
    for _ in 0..times {
        evs.push(Event::down(key));
        evs.push(Event::up(key));
    }
    b.send(&evs)
}

/// Puts text on the clipboard, pastes it with Ctrl+V and puts back what was
/// there before: text, a picture, copied files.
pub fn paste_text(b: &dyn Backend, text: &str) -> Result<(), String> {
    let old = b.clipboard_save();
    b.set_clipboard_passing(text)?;
    let ours = b.clipboard_seq();
    b.sleep(40);
    let sent = send_keys(b, "Ctrl+V");
    // Give the app time to read the clipboard before it is restored.
    b.sleep(250);
    // Something new was copied meanwhile: that is what should stay.
    let changed = b.clipboard_seq() != ours && b.clipboard_text().as_deref() != Some(text);
    let restored = if changed { Ok(()) } else { b.clipboard_restore(&old) };
    sent.and(restored)
}

/// Types text piece by piece, so that the stop key works in a long one.
/// Returns false when it was stopped.
pub fn type_stoppable(b: &dyn Backend, text: &str, cancel: &AtomicBool) -> Result<bool, String> {
    let mut rest = text;
    while !rest.is_empty() {
        if cancel.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let mut end = rest.char_indices().nth(200).map_or(rest.len(), |(i, _)| i);
        // "\r\n" is one Enter.
        if rest[..end].ends_with('\r') && rest[end..].starts_with('\n') {
            end += 1;
        }
        b.type_text(&rest[..end])?;
        rest = &rest[end..];
    }
    Ok(true)
}

/// Presses Ctrl+C and returns what was copied; `None` when nothing was.
/// `wait` sleeps, and fails when the macro is stopped.
pub fn copy_selection<E: From<String>>(b: &dyn Backend, mut wait: impl FnMut(u64) -> Result<(), E>) -> Result<Option<String>, E> {
    let before = b.clipboard_seq();
    send_keys(b, "Ctrl+C").map_err(E::from)?;
    let mut waited = 0;
    while b.clipboard_seq() == before {
        if waited >= 1000 {
            return Ok(None);
        }
        wait(20)?;
        waited += 20;
    }
    Ok(Some(b.clipboard_text().unwrap_or_default()))
}

/// Types the text (or pastes it), then moves the caret back for `{cursor}`.
pub fn put_text(b: &dyn Backend, text: &str, method: TypeMethod, back: usize) -> Result<(), String> {
    match method {
        TypeMethod::Type => b.type_text(text)?,
        TypeMethod::Paste => paste_text(b, text)?,
    }
    tap(b, Key::Vk(0x25), back)
}

/// Looks up a snippet by its abbreviation (for `{snippet:…}`).
pub fn snippet_text(lib: &Library, abbr: &str) -> Option<String> {
    lib.snippets
        .iter()
        .find(|s| s.abbr == abbr)
        .or_else(|| lib.snippets.iter().find(|s| s.abbr.eq_ignore_ascii_case(abbr)))
        .map(|s| s.text.clone())
}

/// Replaces a just-typed abbreviation with its snippet.
pub fn perform_expansion(b: &dyn Backend, lib: &Library, snippet: &Snippet, x: &Expansion) -> Result<bool, String> {
    let lookup = |a: &str| snippet_text(lib, a);
    let specs = template::fields(&snippet.text, &lookup);
    let mut fields = HashMap::new();
    if !specs.is_empty() {
        let title = if snippet.label.is_empty() {
            snippet.abbr.clone()
        } else {
            snippet.label.clone()
        };
        let Some(values) = b.ask(&title, &specs) else {
            // Cancelled: the abbreviation stays as typed.
            return Ok(false);
        };
        for (spec, v) in specs.iter().zip(values) {
            fields.insert(spec.name.clone(), v);
        }
    }
    let vars = HashMap::new();
    let clip = || b.clipboard_text().unwrap_or_default();
    let rendered = template::render(
        &snippet.text,
        &Env {
            now: b.now(),
            clipboard: &clip,
            vars: &vars,
            snippet: &lookup,
            fields: &fields,
            random_seed: crate::template::epoch_millis(b.now()) ^ snippet.id,
        },
    );
    let text = apply_case(&rendered.text, x.case);
    let caret_moves = rendered.cursor_back.is_some();
    if snippet.method == TypeMethod::Paste || caret_moves {
        // The Shift of the last typed character may still be down: it would
        // make Ctrl+Shift+V of the paste, or select instead of moving.
        let mut waited = 0;
        while b.modifiers_down() != 0 && waited < 300 {
            b.sleep(15);
            waited += 15;
        }
        if b.modifiers_down() != 0 {
            b.release_modifiers();
        }
    }
    tap(b, Key::Vk(0x08), x.erase)?;
    let delimiter = x.delimiter.map(|c| c.to_string()).unwrap_or_default();
    let back = rendered
        .cursor_back
        .map(|n| n + delimiter.chars().count())
        .unwrap_or(0);
    match snippet.method {
        TypeMethod::Type => b.type_text(&format!("{text}{delimiter}"))?,
        TypeMethod::Paste => {
            paste_text(b, &text)?;
            if !delimiter.is_empty() {
                b.type_text(&delimiter)?;
            }
        }
    }
    tap(b, Key::Vk(0x25), back)?;
    Ok(true)
}

/// Runs macros. Lives on the thread that runs the macro.
pub struct Runner {
    pub b: Arc<dyn Backend>,
    pub lib: Arc<Library>,
    pub cancel: Arc<AtomicBool>,
    pub vars: Rc<RefCell<HashMap<String, String>>>,
    /// Lines written by scripts (`log`) and notes, for the run log.
    pub output: Rc<RefCell<Vec<String>>>,
    pub steps_done: usize,
    speed: f32,
    depth: usize,
    held: Vec<Key>,
    images: HashMap<String, Bitmap>,
}

const MAX_DEPTH: usize = 8;

impl Runner {
    pub fn new(b: Arc<dyn Backend>, lib: Arc<Library>, cancel: Arc<AtomicBool>) -> Runner {
        Runner {
            b,
            lib,
            cancel,
            vars: Rc::new(RefCell::new(HashMap::new())),
            output: Rc::new(RefCell::new(Vec::new())),
            steps_done: 0,
            speed: 1.0,
            depth: 0,
            held: Vec::new(),
            images: HashMap::new(),
        }
    }

    pub fn set_var(&self, name: &str, value: &str) {
        self.vars.borrow_mut().insert(name.to_string(), value.to_string());
    }

    pub fn var(&self, name: &str) -> String {
        self.vars.borrow().get(name).cloned().unwrap_or_default()
    }

    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn check(&self) -> Result<(), RunError> {
        if self.stopped() {
            Err(RunError::Stopped)
        } else {
            Ok(())
        }
    }

    /// Sleeps in short slices, ending early when stopped.
    fn sleep(&self, ms: u64) -> Result<(), RunError> {
        let mut left = ms;
        while left > 0 {
            self.check()?;
            let slice = left.min(25);
            self.b.sleep(slice);
            left -= slice;
        }
        self.check()
    }

    fn render(&self, text: &str) -> String {
        let vars = self.vars.borrow();
        let b = self.b.clone();
        template::render_simple(text, self.b.now(), &vars, &move || b.clipboard_text().unwrap_or_default())
    }

    fn render_match(&self, m: &WindowMatch) -> WindowMatch {
        match m {
            WindowMatch::Active => WindowMatch::Active,
            WindowMatch::Title(t) => WindowMatch::Title(self.render(t)),
            WindowMatch::Program(p) => WindowMatch::Program(self.render(p)),
            WindowMatch::TitleRegex(r) => WindowMatch::TitleRegex(self.render(r)),
        }
    }

    /// Before sending input: wait for the user to let go of the hotkey's
    /// modifiers, so that typed text does not turn into shortcuts.
    fn prepare_input(&mut self) -> Result<(), RunError> {
        if !self.held.is_empty() {
            return Ok(());
        }
        let mut waited = 0;
        while self.b.modifiers_down() != 0 && waited < 1500 {
            self.sleep(25)?;
            waited += 25;
        }
        if self.b.modifiers_down() != 0 {
            self.b.release_modifiers();
        }
        Ok(())
    }

    fn release_held(&mut self) {
        let held: Vec<Key> = std::mem::take(&mut self.held);
        let evs: Vec<Event> = held.into_iter().rev().map(Event::up).collect();
        if !evs.is_empty() {
            let _ = self.b.send(&evs);
        }
    }

    /// Runs a whole macro (its repeat count included). Keys and buttons it
    /// left held are released whatever happens.
    pub fn run_macro(&mut self, m: &Macro) -> Result<(), RunError> {
        let nodes = compile(&m.steps).map_err(|(i, msg)| RunError::fail(i, msg))?;
        self.speed = m.speed.clamp(0.05, 50.0);
        let mut n = 0u32;
        let result = loop {
            if m.repeat > 0 && n >= m.repeat {
                break Ok(());
            }
            self.set_var("run", &(n + 1).to_string());
            if let Err(e) = self.exec(&m.steps, &nodes) {
                break Err(e);
            }
            n += 1;
            if m.repeat == 0 {
                // "Until stopped": never spin without a pause.
                if let Err(e) = self.sleep(10) {
                    break Err(e);
                }
            }
        };
        self.release_held();
        result
    }

    fn exec(&mut self, steps: &[Step], nodes: &[Node]) -> Result<Flow, RunError> {
        for node in nodes {
            self.check()?;
            match node {
                Node::Step(i) => {
                    self.steps_done += 1;
                    self.step(*i, &steps[*i])?;
                }
                Node::Break(_) => return Ok(Flow::Break),
                Node::If { at, then, els } => {
                    let Step::If { cond, not } = &steps[*at] else {
                        continue;
                    };
                    let ok = self.test(cond).map_err(|e| RunError::fail(*at, e))? != *not;
                    if let Flow::Break = self.exec(steps, if ok { then } else { els })? {
                        return Ok(Flow::Break);
                    }
                }
                Node::Loop { at, body } => match &steps[*at] {
                    Step::Repeat { count } => {
                        for i in 0..*count {
                            self.set_var("loop", &(i + 1).to_string());
                            if let Flow::Break = self.exec(steps, body)? {
                                break;
                            }
                        }
                    }
                    Step::While { cond, not, max } => {
                        let mut i = 0u32;
                        loop {
                            let ok = self.test(cond).map_err(|e| RunError::fail(*at, e))? != *not;
                            if !ok {
                                break;
                            }
                            if i >= *max {
                                return Err(RunError::fail(
                                    *at,
                                    format!("The loop ran {max} times without its condition changing."),
                                ));
                            }
                            i += 1;
                            self.set_var("loop", &i.to_string());
                            if let Flow::Break = self.exec(steps, body)? {
                                break;
                            }
                            // A While without waits must not freeze the PC.
                            self.sleep(1)?;
                        }
                    }
                    _ => {}
                },
            }
        }
        Ok(Flow::Normal)
    }

    fn locate_image(&mut self, path: &str, tolerance: u8) -> Result<Option<(i32, i32)>, String> {
        let path = self.render(path);
        if !self.images.contains_key(&path) {
            let img = self.b.load_image(&path)?;
            self.images.insert(path.clone(), img);
        }
        let needle = &self.images[&path];
        let Some((origin, screen)) = self.b.capture() else {
            return Err("The screen could not be read.".into());
        };
        Ok(find_image(&screen, needle, tolerance).map(|(x, y)| {
            (
                origin.x + x as i32 + needle.w as i32 / 2,
                origin.y + y as i32 + needle.h as i32 / 2,
            )
        }))
    }

    fn resolve(&mut self, pos: &MousePos) -> Result<(i32, i32), String> {
        Ok(match pos {
            MousePos::Current => self.b.cursor(),
            MousePos::Screen { x, y } => (*x, *y),
            MousePos::Window { x, y } => {
                let w = self
                    .b
                    .active_window()
                    .ok_or("There is no active window to click in.")?;
                (w.rect.x + x, w.rect.y + y)
            }
            MousePos::Offset { dx, dy } => {
                let (x, y) = self.b.cursor();
                (x + dx, y + dy)
            }
            MousePos::Image {
                path,
                tolerance,
                dx,
                dy,
            } => {
                let (x, y) = self
                    .locate_image(path, *tolerance)?
                    .ok_or_else(|| format!("The picture {} is not on the screen.", file_name(path)))?;
                (x + dx, y + dy)
            }
        })
    }

    /// Evaluates a condition.
    pub fn test(&mut self, cond: &Condition) -> Result<bool, String> {
        Ok(match cond {
            Condition::WindowExists { window } => {
                find_window(self.b.as_ref(), &self.render_match(window)).is_some()
            }
            Condition::WindowActive { window } => match self.b.active_window() {
                Some(w) => self.render_match(window).matches(&w.exe, &w.title),
                None => false,
            },
            Condition::Clipboard { compare, value } => {
                let clip = self.b.clipboard_text().unwrap_or_default();
                compare.test(&clip, &self.render(value))
            }
            Condition::Variable {
                name,
                compare,
                value,
            } => compare.test(&self.var(name), &self.render(value)),
            Condition::PixelIs {
                x,
                y,
                color,
                tolerance,
            } => {
                let want = parse_color(color).ok_or("Write the colour as #RRGGBB.")?;
                self.b
                    .pixel(*x, *y)
                    .is_some_and(|c| color_close(c, want, *tolerance))
            }
            Condition::ImageOnScreen { path, tolerance } => {
                self.locate_image(path, *tolerance)?.is_some()
            }
            Condition::FileExists { path } => self.b.file_exists(&self.render(path)),
        })
    }

    /// Waits until `done` returns true, checking every 100 ms.
    fn wait_until(
        &mut self,
        timeout_ms: u64,
        what: &str,
        mut done: impl FnMut(&mut Runner) -> Result<bool, String>,
    ) -> Result<(), String> {
        let mut waited = 0u64;
        loop {
            if done(self)? {
                return Ok(());
            }
            if waited >= timeout_ms {
                return Err(format!(
                    "Gave up waiting for {what} after {}.",
                    format_ms(timeout_ms)
                ));
            }
            if self.sleep(100).is_err() {
                return Err("\u{0}stopped".into());
            }
            waited += 100;
        }
    }

    fn step(&mut self, i: usize, step: &Step) -> Result<(), RunError> {
        let fail = |e: String| {
            if e == "\u{0}stopped" {
                RunError::Stopped
            } else {
                RunError::fail(i, e)
            }
        };
        let b = self.b.clone();
        match step {
            Step::TypeText { text, method } => {
                let lib = self.lib.clone();
                let lookup = |a: &str| snippet_text(&lib, a);
                let specs = template::fields(text, &lookup);
                let mut fields = HashMap::new();
                if !specs.is_empty() {
                    let values = b.ask("Fill in", &specs).ok_or(RunError::Stopped)?;
                    for (s, v) in specs.iter().zip(values) {
                        fields.insert(s.name.clone(), v);
                    }
                }
                let rendered = {
                    let vars = self.vars.borrow();
                    let clip = || b.clipboard_text().unwrap_or_default();
                    template::render(
                        text,
                        &Env {
                            now: b.now(),
                            clipboard: &clip,
                            vars: &vars,
                            snippet: &lookup,
                            fields: &fields,
                            random_seed: crate::template::epoch_millis(b.now()) + i as u64,
                        },
                    )
                };
                self.prepare_input()?;
                let back = rendered.cursor_back.unwrap_or(0);
                if *method == TypeMethod::Type {
                    if !type_stoppable(b.as_ref(), &rendered.text, &self.cancel).map_err(fail)? {
                        return Err(RunError::Stopped);
                    }
                    tap(b.as_ref(), Key::Vk(0x25), back).map_err(fail)?;
                } else {
                    put_text(b.as_ref(), &rendered.text, *method, back).map_err(fail)?;
                }
            }
            Step::SendKeys { keys } => {
                self.prepare_input()?;
                send_keys(b.as_ref(), &self.render(keys)).map_err(fail)?;
            }
            Step::Key { key, dir } => {
                if *dir != KeyDir::Up {
                    self.prepare_input()?;
                }
                match dir {
                    KeyDir::Press => tap(b.as_ref(), *key, 1).map_err(fail)?,
                    KeyDir::Down => {
                        b.send(&[Event::down(*key)]).map_err(fail)?;
                        if !self.held.contains(key) {
                            self.held.push(*key);
                        }
                    }
                    KeyDir::Up => {
                        b.send(&[Event::up(*key)]).map_err(fail)?;
                        self.held.retain(|k| k != key);
                    }
                }
            }
            Step::Open { target, args } => {
                b.open(&self.render(target), &self.render(args)).map_err(fail)?;
            }
            Step::RunCommand {
                command,
                visible,
                wait,
                output_var,
            } => {
                let out = b.run(&self.render(command), *visible, *wait, &self.cancel);
                self.check()?;
                let out = out.map_err(fail)?;
                if *wait && !output_var.is_empty() {
                    self.set_var(output_var, out.trim_end());
                }
            }
            Step::Window { window, op } => {
                let m = self.render_match(window);
                let w = find_window(b.as_ref(), &m)
                    .ok_or_else(|| fail(format!("No window matches: {}.", m.describe())))?;
                match op {
                    WindowOp::Snap { to } => {
                        let area = b.work_area(w.id);
                        let r = snap_rect(area, *to);
                        b.window_op(w.id, &WindowOp::Restore).map_err(fail)?;
                        b.window_op(
                            w.id,
                            &WindowOp::Move {
                                x: r.x,
                                y: r.y,
                                width: r.w,
                                height: r.h,
                            },
                        )
                        .map_err(fail)?;
                    }
                    other => b.window_op(w.id, other).map_err(fail)?,
                }
            }
            Step::Mouse { action, pos } => {
                self.prepare_input()?;
                let (x, y) = self.resolve(pos).map_err(fail)?;
                let moved = !matches!(pos, MousePos::Current);
                match action {
                    MouseAction::Move => b.mouse_move(x, y).map_err(fail)?,
                    MouseAction::Click { button, count } => {
                        if moved {
                            b.mouse_move(x, y).map_err(fail)?;
                        }
                        tap(b.as_ref(), button.key(), (*count).clamp(1, 10) as usize).map_err(fail)?;
                    }
                    MouseAction::Down { button } => {
                        if moved {
                            b.mouse_move(x, y).map_err(fail)?;
                        }
                        b.send(&[Event::down(button.key())]).map_err(fail)?;
                        if !self.held.contains(&button.key()) {
                            self.held.push(button.key());
                        }
                    }
                    MouseAction::Up { button } => {
                        if moved {
                            b.mouse_move(x, y).map_err(fail)?;
                        }
                        b.send(&[Event::up(button.key())]).map_err(fail)?;
                        self.held.retain(|k| *k != button.key());
                    }
                    MouseAction::Drag { button, to } => {
                        let (tx, ty) = self.resolve(to).map_err(fail)?;
                        b.mouse_move(x, y).map_err(fail)?;
                        b.send(&[Event::down(button.key())]).map_err(fail)?;
                        self.held.push(button.key());
                        let steps = 12;
                        for s in 1..=steps {
                            self.sleep(12)?;
                            let px = x + (tx - x) * s / steps;
                            let py = y + (ty - y) * s / steps;
                            b.mouse_move(px, py).map_err(fail)?;
                        }
                        b.send(&[Event::up(button.key())]).map_err(fail)?;
                        self.held.retain(|k| *k != button.key());
                    }
                    MouseAction::Wheel { amount, horizontal } => {
                        if moved {
                            b.mouse_move(x, y).map_err(fail)?;
                        }
                        let key = match (horizontal, *amount >= 0) {
                            (false, true) => Key::WheelUp,
                            (false, false) => Key::WheelDown,
                            (true, true) => Key::WheelRight,
                            (true, false) => Key::WheelLeft,
                        };
                        let evs: Vec<Event> = (0..amount.unsigned_abs().min(100)).map(|_| Event::down(key)).collect();
                        b.send(&evs).map_err(fail)?;
                    }
                }
            }
            Step::Wait { ms } => {
                let scaled = (*ms as f64 / self.speed as f64).round() as u64;
                self.sleep(scaled)?;
            }
            Step::WaitWindow {
                window,
                state,
                timeout_ms,
            } => {
                let m = self.render_match(window);
                let state = *state;
                let what = m.describe();
                self.wait_until(*timeout_ms, &what, |r| {
                    Ok(match state {
                        WindowState::Exists => find_window(r.b.as_ref(), &m).is_some(),
                        WindowState::Closed => find_window(r.b.as_ref(), &m).is_none(),
                        WindowState::Active => r
                            .b
                            .active_window()
                            .is_some_and(|w| m.matches(&w.exe, &w.title)),
                    })
                })
                .map_err(fail)?;
            }
            Step::WaitPixel {
                x,
                y,
                color,
                tolerance,
                timeout_ms,
            } => {
                let want = parse_color(color).ok_or_else(|| fail("Write the colour as #RRGGBB.".into()))?;
                let (x, y, tol) = (*x, *y, *tolerance);
                self.wait_until(*timeout_ms, &format!("pixel {x}, {y} to be {color}"), |r| {
                    Ok(r.b.pixel(x, y).is_some_and(|c| color_close(c, want, tol)))
                })
                .map_err(fail)?;
            }
            Step::WaitImage {
                path,
                tolerance,
                timeout_ms,
            } => {
                let p = path.clone();
                let tol = *tolerance;
                self.wait_until(*timeout_ms, &format!("picture {}", file_name(path)), |r| {
                    Ok(r.locate_image(&p, tol)?.is_some())
                })
                .map_err(fail)?;
            }
            Step::If { .. } | Step::Else | Step::End | Step::Repeat { .. } | Step::While { .. } | Step::Break => {}
            Step::Clipboard { op } => match op {
                ClipOp::Get { var } => {
                    let t = b.clipboard_text().unwrap_or_default();
                    self.set_var(var, &t);
                }
                ClipOp::Set { text } => b.set_clipboard_text(&self.render(text)).map_err(fail)?,
                ClipOp::Clear => b.clear_clipboard().map_err(fail)?,
                ClipOp::Transform { transform } => {
                    let t = b.clipboard_text().unwrap_or_default();
                    let new = transform_text(&t, transform).map_err(fail)?;
                    b.set_clipboard_text(&new).map_err(fail)?;
                }
                ClipOp::CopySelection { var } => {
                    self.prepare_input()?;
                    let copied = copy_selection(b.as_ref(), |ms| self.sleep(ms).map_err(CopyError::Run)).map_err(|e| match e {
                        CopyError::Run(e) => e,
                        CopyError::Text(e) => fail(e),
                    })?;
                    // Nothing selected: empty, not what was copied earlier.
                    if !var.is_empty() {
                        let t = copied.unwrap_or_default();
                        self.set_var(var, &t);
                    }
                }
            },
            Step::SetVar { name, value } => {
                let v = self.render(value);
                let v = match v.strip_prefix('=') {
                    Some(expr) => crate::script::eval_expr(expr).map_err(fail)?,
                    None => v,
                };
                self.set_var(name, &v);
            }
            Step::Prompt {
                var,
                message,
                default,
            } => {
                let spec = FieldSpec {
                    name: self.render(message),
                    default: self.render(default),
                    options: Vec::new(),
                };
                let answer = b.ask("MacroForge", &[spec]).ok_or(RunError::Stopped)?;
                self.set_var(var, answer.first().map(|s| s.as_str()).unwrap_or(""));
            }
            Step::Notify { title, text } => b.notify(&self.render(title), &self.render(text)),
            Step::Message { title, text } => {
                b.message(&self.render(title), &self.render(text));
                self.check()?;
            }
            Step::PlaySound { sound } => b.play_sound(sound),
            Step::Media { key } => tap(b.as_ref(), Key::Vk(key.vk()), 1).map_err(fail)?,
            Step::System { action } => b.system(*action).map_err(fail)?,
            Step::RunMacro { name } => {
                if self.depth >= MAX_DEPTH {
                    return Err(fail("Macros call each other too deeply.".into()));
                }
                let lib = self.lib.clone();
                let m = lib
                    .macro_by_name(name)
                    .ok_or_else(|| fail(format!("There is no macro called \"{name}\".")))?;
                let nodes = compile(&m.steps).map_err(|(j, msg)| fail(format!("In \"{}\", step {}: {msg}", m.name, j + 1)))?;
                let saved = self.speed;
                self.speed = m.speed.clamp(0.05, 50.0);
                self.depth += 1;
                let r = self.exec(&m.steps, &nodes);
                self.depth -= 1;
                self.speed = saved;
                r?;
            }
            Step::Script { code } => {
                let ctx = crate::script::ScriptCtx {
                    b: self.b.clone(),
                    vars: self.vars.clone(),
                    cancel: self.cancel.clone(),
                    output: self.output.clone(),
                    held: Rc::new(RefCell::new(self.held.clone())),
                };
                let res = crate::script::run(code, &ctx);
                // Keys the script held stay known, so they are released when the macro ends.
                self.held = ctx.held.borrow().clone();
                if let Err(e) = res {
                    self.check()?;
                    return Err(fail(e));
                }
            }
            Step::Comment { .. } => {}
        }
        Ok(())
    }
}

/// Upper / lower / title case, trim, or a regular-expression replace.
pub fn transform_text(text: &str, t: &TextTransform) -> Result<String, String> {
    Ok(match t {
        TextTransform::Upper => text.to_uppercase(),
        TextTransform::Lower => text.to_lowercase(),
        TextTransform::Trim => text.trim().to_string(),
        TextTransform::Title => {
            let mut out = String::with_capacity(text.len());
            let mut start = true;
            for c in text.chars() {
                if c.is_alphanumeric() {
                    if start {
                        out.extend(c.to_uppercase());
                    } else {
                        out.extend(c.to_lowercase());
                    }
                    start = false;
                } else {
                    out.push(c);
                    start = true;
                }
            }
            out
        }
        TextTransform::Replace(pattern, with) => {
            let re = regex::Regex::new(pattern).map_err(|e| format!("The pattern is not valid: {e}"))?;
            re.replace_all(text, with.as_str()).into_owned()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use crate::keys::Key;

    fn run(steps: Vec<Step>) -> (Arc<FakeBackend>, Result<(), RunError>, Runner) {
        run_with(steps, Library::default())
    }

    fn run_with(steps: Vec<Step>, lib: Library) -> (Arc<FakeBackend>, Result<(), RunError>, Runner) {
        let fake = Arc::new(FakeBackend::new());
        let mut m = Macro::new(1, "t");
        m.steps = steps;
        let mut r = Runner::new(fake.clone(), Arc::new(lib), Arc::new(AtomicBool::new(false)));
        let res = r.run_macro(&m);
        (fake, res, r)
    }

    fn typed(t: &str) -> Step {
        Step::TypeText {
            text: t.into(),
            method: TypeMethod::Type,
        }
    }

    #[test]
    fn blocks_compile_and_report_mistakes() {
        let ok = vec![
            Step::If {
                cond: Condition::FileExists { path: "x".into() },
                not: false,
            },
            typed("a"),
            Step::Else,
            Step::Repeat { count: 2 },
            Step::Break,
            Step::End,
            Step::End,
        ];
        assert!(compile(&ok).is_ok());
        assert_eq!(indents(&ok), vec![0, 1, 0, 1, 2, 1, 0]);
        assert_eq!(compile(&[Step::End]).unwrap_err().0, 0);
        assert_eq!(compile(&[Step::Else]).unwrap_err().0, 0);
        assert!(compile(&[Step::Repeat { count: 1 }]).is_err());
        assert!(compile(&[Step::Break]).is_err());
        let two_else = vec![
            Step::If {
                cond: Condition::FileExists { path: "x".into() },
                not: false,
            },
            Step::Else,
            Step::Else,
            Step::End,
        ];
        assert_eq!(compile(&two_else).unwrap_err().0, 2);
    }

    #[test]
    fn typing_keys_and_variables() {
        let (fake, res, _) = run(vec![
            Step::SetVar {
                name: "who".into(),
                value: "Zana".into(),
            },
            typed("Hi {who}, {cursor}!"),
            Step::SendKeys {
                keys: "Home".into(),
            },
        ]);
        assert!(res.is_ok());
        assert_eq!(fake.text(), "Hi Zana, !");
        assert_eq!(fake.caret(), 0);
        assert!(fake.log().contains(&"type:Hi Zana, !".to_string()));
    }

    #[test]
    fn if_else_and_loops() {
        let (fake, res, r) = run(vec![
            Step::SetVar {
                name: "n".into(),
                value: "0".into(),
            },
            Step::Repeat { count: 3 },
            Step::SetVar {
                name: "n".into(),
                value: "={n} + 1".into(),
            },
            Step::End,
            Step::If {
                cond: Condition::Variable {
                    name: "n".into(),
                    compare: Compare::Equals,
                    value: "3".into(),
                },
                not: false,
            },
            typed("three"),
            Step::Else,
            typed("other"),
            Step::End,
            Step::While {
                cond: Condition::Variable {
                    name: "n".into(),
                    compare: Compare::Greater,
                    value: "0".into(),
                },
                not: false,
                max: 10,
            },
            Step::SetVar {
                name: "n".into(),
                value: "={n} - 1".into(),
            },
            Step::If {
                cond: Condition::Variable {
                    name: "n".into(),
                    compare: Compare::Equals,
                    value: "1".into(),
                },
                not: false,
            },
            Step::Break,
            Step::End,
            Step::End,
        ]);
        assert!(res.is_ok(), "{res:?}");
        assert_eq!(fake.text(), "three");
        assert_eq!(r.var("n"), "1");
    }

    #[test]
    fn while_loops_are_bounded() {
        let (_, res, _) = run(vec![
            Step::While {
                cond: Condition::Variable {
                    name: "x".into(),
                    compare: Compare::IsEmpty,
                    value: String::new(),
                },
                not: false,
                max: 5,
            },
            Step::End,
        ]);
        assert!(matches!(res, Err(RunError::Failed { step: Some(0), .. })));
    }

    #[test]
    fn clipboard_steps() {
        let (fake, res, r) = run(vec![
            Step::Clipboard {
                op: ClipOp::Set {
                    text: "  Order 42 for rêzan  ".into(),
                },
            },
            Step::Clipboard {
                op: ClipOp::Transform {
                    transform: TextTransform::Trim,
                },
            },
            Step::Clipboard {
                op: ClipOp::Transform {
                    transform: TextTransform::Replace(r"\d+".into(), "#$0".into()),
                },
            },
            Step::Clipboard {
                op: ClipOp::Transform {
                    transform: TextTransform::Upper,
                },
            },
            Step::Clipboard {
                op: ClipOp::Get { var: "c".into() },
            },
        ]);
        assert!(res.is_ok());
        assert_eq!(r.var("c"), "ORDER #42 FOR RÊZAN");
        assert_eq!(fake.clipboard_text().unwrap(), "ORDER #42 FOR RÊZAN");
        assert_eq!(transform_text("hello wORLD", &TextTransform::Title).unwrap(), "Hello World");
        assert!(transform_text("x", &TextTransform::Replace("(".into(), "".into())).is_err());
    }

    #[test]
    fn paste_restores_the_clipboard() {
        let fake = FakeBackend::new();
        fake.set_clipboard_text("old").unwrap();
        put_text(&fake, "new text", TypeMethod::Paste, 0).unwrap();
        assert_eq!(fake.text(), "new text");
        assert_eq!(fake.clipboard_text().unwrap(), "old");
    }

    #[test]
    fn windows_and_waits() {
        let fake = Arc::new(FakeBackend::new());
        fake.add_window("Report.docx - Word", "WINWORD.EXE");
        let mut m = Macro::new(1, "w");
        m.steps = vec![
            Step::Window {
                window: WindowMatch::Program("notepad.exe".into()),
                op: WindowOp::Activate,
            },
            Step::Window {
                window: WindowMatch::Active,
                op: WindowOp::Snap { to: Snap::Left },
            },
            Step::WaitWindow {
                window: WindowMatch::Title("Report".into()),
                state: WindowState::Exists,
                timeout_ms: 1000,
            },
            Step::Wait { ms: 2000 },
        ];
        m.speed = 2.0;
        let start = fake.now();
        let mut r = Runner::new(fake.clone(), Arc::new(Library::default()), Arc::new(AtomicBool::new(false)));
        assert!(r.run_macro(&m).is_ok());
        let st = fake.state();
        assert_eq!(st.windows[0].exe, "notepad.exe");
        assert_eq!(st.windows[0].rect, crate::backend::Rect::new(0, 0, 960, 1040));
        drop(st);
        // The 2 s wait at double speed took 1 s.
        assert_eq!(fake.now().duration_since(start).as_millis(), 1000);
        // A window that never appears times out with a clear message.
        let (_, res, _) = run(vec![Step::WaitWindow {
            window: WindowMatch::Title("Nope".into()),
            state: WindowState::Exists,
            timeout_ms: 500,
        }]);
        match res {
            Err(RunError::Failed { message, .. }) => assert!(message.contains("Gave up")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn mouse_steps_and_image_search() {
        let fake = Arc::new(FakeBackend::new());
        {
            let mut st = fake.state();
            let mut needle = Bitmap::new(4, 4, 0xFF0000);
            needle.set(1, 1, 0x00FF00);
            for y in 0..4 {
                for x in 0..4 {
                    let c = needle.get(x, y);
                    st.screen.set(200 + x, 50 + y, c);
                }
            }
            st.images.insert("button.png".into(), needle);
        }
        let mut m = Macro::new(1, "m");
        m.steps = vec![
            Step::Mouse {
                action: MouseAction::Click {
                    button: MouseButton::Left,
                    count: 2,
                },
                pos: MousePos::Window { x: 10, y: 20 },
            },
            Step::Mouse {
                action: MouseAction::Click {
                    button: MouseButton::Right,
                    count: 1,
                },
                pos: MousePos::Image {
                    path: "button.png".into(),
                    tolerance: 10,
                    dx: 0,
                    dy: 0,
                },
            },
            Step::Mouse {
                action: MouseAction::Wheel {
                    amount: -2,
                    horizontal: false,
                },
                pos: MousePos::Current,
            },
        ];
        let mut r = Runner::new(fake.clone(), Arc::new(Library::default()), Arc::new(AtomicBool::new(false)));
        assert!(r.run_macro(&m).is_ok());
        let log = fake.log();
        assert!(log.contains(&"move:110,120".to_string()), "{log:?}");
        assert_eq!(log.iter().filter(|l| *l == "down:MouseLeft").count(), 2);
        assert!(log.contains(&"move:202,52".to_string()), "{log:?}");
        assert_eq!(log.iter().filter(|l| *l == "wheel:WheelDown").count(), 2);
        // Not on screen: a clear error.
        let (_, res, _) = run(vec![Step::Mouse {
            action: MouseAction::Move,
            pos: MousePos::Image {
                path: "missing.png".into(),
                tolerance: 0,
                dx: 0,
                dy: 0,
            },
        }]);
        assert!(matches!(res, Err(RunError::Failed { .. })));
    }

    #[test]
    fn held_keys_are_released_even_on_failure() {
        let (fake, res, _) = run(vec![
            Step::Key {
                key: Key::Vk(0xA0),
                dir: KeyDir::Down,
            },
            Step::Window {
                window: WindowMatch::Title("does not exist".into()),
                op: WindowOp::Close,
            },
        ]);
        assert!(res.is_err());
        let log = fake.log();
        assert_eq!(log.last().unwrap(), "up:LShift");
    }

    #[test]
    fn keys_a_script_holds_are_released_when_the_macro_ends() {
        // A script that holds Shift and then fails (or simply forgets key_up)
        // must not leave Shift stuck down.
        let (fake, res, _) = run(vec![Step::Script {
            code: "key_down(\"LShift\"); key_down(\"LCtrl\"); key_up(\"LCtrl\"); throw \"oops\";".into(),
        }]);
        assert!(res.is_err());
        assert!(fake.state().held.is_empty(), "{:?}", fake.log());
        assert_eq!(fake.log().last().unwrap(), "up:LShift");
        // A key held by a Key Down step and let go by a script is not released twice.
        let (fake, res, _) = run(vec![
            Step::Key {
                key: Key::Vk(0xA0),
                dir: KeyDir::Down,
            },
            Step::Script {
                code: "key_up(\"LShift\");".into(),
            },
        ]);
        assert!(res.is_ok());
        assert_eq!(fake.log().iter().filter(|l| *l == "up:LShift").count(), 1);
    }

    #[test]
    fn stop_flag_ends_the_macro() {
        let fake = Arc::new(FakeBackend::new());
        let cancel = Arc::new(AtomicBool::new(true));
        let mut m = Macro::new(1, "x");
        m.steps = vec![Step::Wait { ms: 100_000 }, typed("never")];
        let mut r = Runner::new(fake.clone(), Arc::new(Library::default()), cancel);
        assert_eq!(r.run_macro(&m), Err(RunError::Stopped));
        assert_eq!(fake.text(), "");
    }

    #[test]
    fn prompts_fields_and_cancel() {
        let fake = Arc::new(FakeBackend::new());
        fake.state().answers.push_back(Some(vec!["Shilan".into()]));
        let mut m = Macro::new(1, "p");
        m.steps = vec![
            Step::Prompt {
                var: "name".into(),
                message: "Your name?".into(),
                default: String::new(),
            },
            typed("Hello {name}"),
        ];
        let mut r = Runner::new(fake.clone(), Arc::new(Library::default()), Arc::new(AtomicBool::new(false)));
        assert!(r.run_macro(&m).is_ok());
        assert_eq!(fake.text(), "Hello Shilan");
        fake.state().answers.push_back(None);
        assert_eq!(r.run_macro(&m), Err(RunError::Stopped));
    }

    #[test]
    fn run_other_macros_with_a_depth_limit() {
        let mut lib = Library::default();
        let mut inner = Macro::new(2, "Inner");
        inner.steps = vec![typed("[inner]")];
        let mut selfish = Macro::new(3, "Loop");
        selfish.steps = vec![Step::RunMacro { name: "Loop".into() }];
        lib.macros.push(inner);
        lib.macros.push(selfish);
        let (fake, res, _) = run_with(vec![Step::RunMacro { name: "inner".into() }], lib.clone());
        assert!(res.is_ok());
        assert_eq!(fake.text(), "[inner]");
        let (_, res, _) = run_with(vec![Step::RunMacro { name: "Loop".into() }], lib);
        assert!(matches!(res, Err(RunError::Failed { .. })));
    }

    #[test]
    fn expansion_replaces_the_abbreviation() {
        let fake = FakeBackend::new();
        fake.set_text("Send to ;addr");
        let mut lib = Library::default();
        let s = Snippet::new(1, ";addr", "12 Salim St.\nSulaymaniyah{cursor}");
        lib.snippets.push(s.clone());
        let x = Expansion {
            id: 1,
            erase: 5,
            delimiter: None,
            case: crate::expand::CaseStyle::AsIs,
        };
        assert!(perform_expansion(&fake, &lib, &s, &x).unwrap());
        assert_eq!(fake.text(), "Send to 12 Salim St.\nSulaymaniyah");
        // Word-end with a delimiter and a cursor in the middle.
        let fake = FakeBackend::new();
        fake.set_text("brb ");
        let s = Snippet::new(2, "brb", "be {cursor}right back");
        let x = Expansion {
            id: 2,
            erase: 4,
            delimiter: Some(' '),
            case: crate::expand::CaseStyle::Capitalize,
        };
        assert!(perform_expansion(&fake, &lib, &s, &x).unwrap());
        assert_eq!(fake.text(), "Be right back ");
        assert_eq!(fake.caret(), 3);
    }

    #[test]
    fn expansion_with_fields_and_cancel() {
        let fake = FakeBackend::new();
        fake.set_text(";thx");
        let lib = Library::default();
        let s = Snippet::new(1, ";thx", "Thanks {field:Name}!");
        fake.state().answers.push_back(Some(vec!["Aram".into()]));
        let x = Expansion {
            id: 1,
            erase: 4,
            delimiter: None,
            case: crate::expand::CaseStyle::AsIs,
        };
        assert!(perform_expansion(&fake, &lib, &s, &x).unwrap());
        assert_eq!(fake.text(), "Thanks Aram!");
        fake.set_text(";thx");
        fake.state().answers.push_back(None);
        assert!(!perform_expansion(&fake, &lib, &s, &x).unwrap());
        assert_eq!(fake.text(), ";thx");
    }

    #[test]
    fn checks() {
        let mut m = Macro::new(1, "c");
        m.steps = vec![
            Step::SendKeys { keys: "Ctrl+Nope".into() },
            Step::Clipboard {
                op: ClipOp::Transform {
                    transform: TextTransform::Replace("(".into(), String::new()),
                },
            },
            Step::End,
        ];
        m.triggers.push(Trigger::Hotkey {
            hotkey: crate::keys::Hotkey::new("Ctrl+"),
        });
        let problems = check_macro(&m);
        assert_eq!(problems.len(), 4, "{problems:?}");
    }

    #[test]
    fn a_picture_on_the_clipboard_survives_a_paste() {
        let fake = FakeBackend::new();
        fake.state().clip_other = vec![(8, vec![1, 2, 3])];
        paste_text(&fake, "hello").unwrap();
        assert_eq!(fake.state().clip_other, vec![(8, vec![1, 2, 3])]);
        assert_eq!(fake.state().clipboard, None);
    }

    #[test]
    fn long_text_is_typed_in_pieces_and_can_be_stopped() {
        let fake = FakeBackend::new();
        let text = format!("{}\r\n{}", "é".repeat(199), "x".repeat(300));
        assert!(type_stoppable(&fake, &text, &AtomicBool::new(false)).unwrap());
        let typed: Vec<String> = fake.state().log.iter().filter_map(|l| l.strip_prefix("type:").map(String::from)).collect();
        assert_eq!(typed.concat(), text);
        assert!(typed.len() == 3 && typed[0].ends_with("\r\n"), "{}", typed.len());
        assert!(!type_stoppable(&fake, &text, &AtomicBool::new(true)).unwrap());
    }
}
