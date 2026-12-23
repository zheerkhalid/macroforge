//! The engine: one thread that owns the tray icon, the hook, the triggers
//! and the list of running macros. The window and the command line talk to
//! it with [`Cmd`]s; it shares what the window shows through [`Shared`].
//!
//! Macros run on threads of their own; snippet expansions run one after
//! another on a single worker, so that typed text never interleaves.

use crate::backend::Backend;
use crate::conflicts;
use crate::expand::Expansion;
use crate::keys::{parse_chord, parse_sequence, Chord, PressKind};
use crate::matcher::{Binding, ID_PICKER};
use crate::model::{Library, Scope, Step};
use crate::recorder::{self, RecordOptions, Recorded};
use crate::runlog::{self, Entry, Kind, Outcome, RunLog};
use crate::runner::{perform_expansion, RunError, Runner};
use crate::startup::Startup;
use crate::store::Data;
use crate::triggers::{self, Observation, TriggerState};
use crate::usage::UsageRing;
use crate::win::hook::{CaptureKind, Hook, HookCmd, HookConfig, HookMsg};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiRequest {
    Open(Option<String>),
    Quit,
}

pub enum Cmd {
    /// The window changed settings or the library: save and apply.
    SetData(Box<Data>),
    Run { id: u64, trigger: String },
    StopAll,
    /// Stops one run (by run id).
    StopRun(u64),
    StartRecording,
    StopRecording,
    Capture(CaptureKind),
    CancelCapture,
    SetEnabled(bool),
    SetProfile(String),
    ClearLog,
    /// Text from a second start or the command line ("run <name>", "open", "quit").
    Handover(String),
    Quit,
}

/// A macro that is running now.
#[derive(Clone)]
pub struct RunInfo {
    pub run_id: u64,
    pub macro_id: u64,
    pub name: String,
    pub trigger: String,
    pub started: Instant,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct RecorderView {
    pub recording: bool,
    pub since: Option<Instant>,
    /// The last recording, as steps.
    pub result: Option<Vec<Step>>,
    pub events: usize,
}

pub struct Shared {
    pub data_dir: PathBuf,
    pub demo: bool,
    pub elevated: bool,
    pub data: Mutex<Data>,
    /// Bumped when the engine changes the data (tray, confirmations), so the window reloads it.
    pub revision: AtomicU64,
    pub log: Mutex<RunLog>,
    pub running: Mutex<Vec<RunInfo>>,
    pub recorder: Mutex<RecorderView>,
    pub captured: Mutex<Option<String>>,
    pub toasts: Mutex<Vec<(String, bool)>>,
    pub quit: AtomicBool,
    pub window_open: AtomicBool,
    pub requests: Mutex<Vec<UiRequest>>,
    pub waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    pub startup: Box<dyn Startup>,
    /// Whether another program holds a shortcut (conflict check).
    pub taken: Box<dyn Fn(&Chord) -> bool + Send + Sync>,
    pub hook_running: AtomicBool,
    /// A snippet is being typed or pasted (pasting goes through the clipboard).
    pub typing: AtomicBool,
    /// The clipboard sequence number after the last snippet: a clipboard
    /// trigger must not take MacroForge's own paste for the user copying.
    pub own_clip_seq: AtomicU64,
    /// Remaps pressed, as the hook notes them (ids only; emptied on each tick).
    pub uses: Arc<UsageRing>,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub fn new(data_dir: PathBuf, data: Data, demo: bool, startup: Box<dyn Startup>) -> Shared {
        Shared {
            data_dir,
            demo,
            elevated: if demo { false } else { crate::win::system::elevated() },
            data: Mutex::new(data),
            revision: AtomicU64::new(1),
            log: Mutex::new(RunLog::default()),
            running: Mutex::new(Vec::new()),
            recorder: Mutex::new(RecorderView::default()),
            captured: Mutex::new(None),
            toasts: Mutex::new(Vec::new()),
            quit: AtomicBool::new(false),
            window_open: AtomicBool::new(false),
            requests: Mutex::new(Vec::new()),
            waker: Mutex::new(None),
            startup,
            taken: Box::new(|_| false),
            hook_running: AtomicBool::new(false),
            typing: AtomicBool::new(false),
            own_clip_seq: AtomicU64::new(u64::MAX),
            uses: Arc::new(UsageRing::new()),
        }
    }

    pub fn wake(&self) {
        if let Some(w) = lock(&self.waker).as_ref() {
            w();
        }
    }

    pub fn data(&self) -> Data {
        lock(&self.data).clone()
    }

    pub fn take_requests(&self) -> Vec<UiRequest> {
        std::mem::take(&mut *lock(&self.requests))
    }

    pub fn toast(&self, text: impl Into<String>, error: bool) {
        lock(&self.toasts).push((text.into(), error));
        self.wake();
    }

    /// Tells every running macro to stop. Safe from any thread: the hook
    /// calls it straight from the stop key, without waiting for the engine.
    pub fn cancel_runs(&self) {
        for r in lock(&self.running).iter() {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// One use of a snippet or remap: joins the entry of its last use if
    /// that was less than a minute ago.
    pub fn note_use(&self, kind: Kind, source: u64, name: &str, trigger: &str, outcome: Outcome, time: jiff::civil::DateTime) {
        lock(&self.log).note_use(kind, source, name, trigger, outcome, time, runlog::COALESCE);
        self.wake();
    }

    /// Writes finished snippet and remap entries to the log file (all of
    /// them when `all`, at quit).
    pub fn flush_log(&self, now: jiff::civil::DateTime, all: bool) {
        let window = if all { jiff::SignedDuration::ZERO } else { runlog::COALESCE };
        let closed = lock(&self.log).take_closed(now, window);
        if closed.is_empty() || self.demo || !lock(&self.data).settings.log_runs {
            return;
        }
        for e in &closed {
            runlog::append_file(&self.data_dir, e);
        }
    }

    pub fn conflicts(&self) -> Vec<conflicts::Conflict> {
        let d = lock(&self.data);
        conflicts::find(&d.library, &d.settings, &*self.taken)
    }
}

/// Everything that reaches the engine thread.
pub enum Inbox {
    Cmd(Cmd),
    Hook(HookMsg),
    Done(Box<Done>),
    Trust(u64),
    Notify(String, String),
}

pub struct Done {
    pub run_id: u64,
    pub entry: Entry,
}

/// What the window holds to talk to the engine.
#[derive(Clone)]
pub struct Control {
    tx: Sender<Inbox>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Control {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(Inbox::Cmd(cmd));
        (self.wake)();
    }
}

/// The hotkeys, snippets and remaps the hook works with.
pub fn hook_config(d: &Data) -> HookConfig {
    let lib = &d.library;
    let s = &d.settings;
    let mut bindings: Vec<Binding> = Vec::new();
    for m in lib.active_macros() {
        for h in m.hotkeys() {
            if let Some(b) = Binding::parse(m.id, h, &m.scope) {
                bindings.push(b);
            }
        }
    }
    if !s.picker_hotkey.trim().is_empty() {
        if let Ok(chords) = parse_sequence(&s.picker_hotkey) {
            bindings.push(Binding::new(ID_PICKER, chords, PressKind::Press, false, Scope::default()));
        }
    }
    HookConfig {
        enabled: s.enabled,
        hotkeys_on: s.hotkeys_on,
        snippets_on: s.snippets_on,
        remaps_on: s.remaps_on,
        bindings,
        snippets: lib.active_snippets().map(crate::expand::Entry::from_snippet).collect(),
        remaps: lib.active_remaps().cloned().collect(),
        // Never without a stop key, also while the setting is being typed.
        panic: parse_chord(&s.panic_key).or_else(|_| parse_chord("Ctrl+Alt+Escape")).ok(),
        pause_stops: s.pause_stops,
        toggle: if s.toggle_hotkey.trim().is_empty() {
            None
        } else {
            parse_chord(&s.toggle_hotkey).ok()
        },
    }
}

enum Job {
    Expand(u64, Expansion),
    Picker,
}

pub struct Core {
    pub shared: Arc<Shared>,
    backend: Arc<dyn Backend>,
    tx: Sender<Inbox>,
    wake: Arc<dyn Fn() + Send + Sync>,
    pub hook: Option<Hook>,
    triggers: TriggerState,
    login: bool,
    next_run: u64,
    ticks: u64,
    worker: Sender<Job>,
    was_locked: bool,
    pub requests: Option<Sender<UiRequest>>,
}

impl Core {
    pub fn new(
        shared: Arc<Shared>,
        backend: Arc<dyn Backend>,
        tx: Sender<Inbox>,
        wake: Arc<dyn Fn() + Send + Sync>,
        login: bool,
    ) -> Core {
        let (jtx, jrx) = channel::<Job>();
        let wb = backend.clone();
        let ws = shared.clone();
        std::thread::Builder::new()
            .name("macroforge-typing".into())
            .spawn(move || worker(jrx, wb, ws))
            .ok();
        Core {
            shared,
            backend,
            tx,
            wake,
            hook: None,
            triggers: TriggerState::new(),
            login,
            next_run: 1,
            ticks: 0,
            worker: jtx,
            was_locked: false,
            requests: None,
        }
    }

    pub fn push_config(&self) {
        if let Some(h) = &self.hook {
            let cfg = hook_config(&lock(&self.shared.data));
            h.send(HookCmd::Config(Box::new(cfg)));
        }
    }

    fn save(&self) {
        if self.shared.demo {
            return;
        }
        let d = self.shared.data();
        if let Err(e) = d.save(&self.shared.data_dir) {
            self.shared.toast(format!("Could not save the settings: {e}"), true);
        }
    }

    fn changed_by_engine(&self) {
        self.shared.revision.fetch_add(1, Ordering::SeqCst);
        self.save();
        self.push_config();
        self.shared.wake();
    }

    fn request_ui(&self, r: UiRequest) {
        if self.shared.window_open.load(Ordering::SeqCst) {
            lock(&self.shared.requests).push(r);
            self.shared.wake();
        } else if let Some(tx) = &self.requests {
            let _ = tx.send(r);
        }
    }

    /// Starts a macro on a thread of its own.
    pub fn start_run(&mut self, id: u64, trigger: String, vars: Vec<(String, String)>) {
        let (m, lib) = {
            let d = lock(&self.shared.data);
            (d.library.macro_by_id(id).cloned(), Arc::new(d.library.clone()))
        };
        let Some(m) = m else { return };
        let skip = |core: &Core, why: &str| {
            core.log(Entry::new(core.backend.now(), m.name.clone(), trigger.clone(), Outcome::Skipped(why.into())));
        };
        {
            let mut running = lock(&self.shared.running);
            let same: Vec<&RunInfo> = running.iter().filter(|r| r.macro_id == id).collect();
            if !same.is_empty() {
                match m.overlap {
                    crate::model::Overlap::Ignore => {
                        drop(running);
                        skip(self, "it is still running");
                        return;
                    }
                    crate::model::Overlap::Restart => {
                        for r in same {
                            r.cancel.store(true, Ordering::SeqCst);
                        }
                    }
                    crate::model::Overlap::Parallel => {}
                }
            }
            if running.len() >= 16 {
                drop(running);
                skip(self, "16 macros are already running");
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let run_id = self.next_run;
            self.next_run += 1;
            running.push(RunInfo {
                run_id,
                macro_id: id,
                name: m.name.clone(),
                trigger: trigger.clone(),
                started: Instant::now(),
                cancel: cancel.clone(),
            });
            let b = self.backend.clone();
            let tx = self.tx.clone();
            let wake = self.wake.clone();
            let m2 = m.clone();
            let trig = trigger.clone();
            let spawned = std::thread::Builder::new()
                .name("macroforge-run".into())
                .spawn(move || {
                    let start = Instant::now();
                    let mut entry = Entry::new(b.now(), m2.name.clone(), trig, Outcome::Done);
                    // The macro, or a macro it runs, came from an imported file.
                    let unconfirmed: Vec<u64> = lib.needing_confirmation(&m2).iter().map(|x| x.id).collect();
                    if !unconfirmed.is_empty() {
                        let text = format!(
                            "\"{}\" came from an imported file, or runs one. Before its first run, check what it will start:\n\n{}\n\nRun it now (and trust it from now on)?",
                            m2.name,
                            lib.confirmation_summary(&m2).join("\n")
                        );
                        if !b.confirm("MacroForge: run an imported macro?", &text) {
                            entry.outcome = Outcome::Skipped("not confirmed".into());
                            let _ = tx.send(Inbox::Done(Box::new(Done { run_id, entry })));
                            wake();
                            return;
                        }
                        for id in unconfirmed {
                            let _ = tx.send(Inbox::Trust(id));
                        }
                    }
                    let mut r = Runner::new(b.clone(), lib, cancel);
                    for (k, v) in vars {
                        r.set_var(&k, &v);
                    }
                    let res = r.run_macro(&m2);
                    entry.ms = start.elapsed().as_millis() as u64;
                    entry.output = r.output.borrow().clone();
                    entry.outcome = match res {
                        Ok(()) => Outcome::Done,
                        Err(RunError::Stopped) => Outcome::Stopped,
                        Err(e) => Outcome::Failed(e.describe()),
                    };
                    let _ = tx.send(Inbox::Done(Box::new(Done { run_id, entry })));
                    wake();
                });
            if spawned.is_err() {
                running.retain(|r| r.run_id != run_id);
            }
        }
        self.shared.wake();
    }

    /// Empties the hook's ring of remap presses into the log.
    pub fn take_remap_uses(&mut self) {
        let mut ids: Vec<u64> = Vec::new();
        self.shared.uses.drain(|id| ids.push(id));
        self.shared.uses.take_dropped();
        if ids.is_empty() {
            return;
        }
        let names: Vec<(u64, String)> = {
            let d = lock(&self.shared.data);
            if !(d.settings.log_runs && d.settings.log_remaps) {
                return;
            }
            ids.iter()
                .filter_map(|id| d.library.remaps.iter().find(|r| r.id == *id).map(|r| (*id, r.log_name())))
                .collect()
        };
        let now = self.backend.now();
        for (id, name) in names {
            self.shared.note_use(Kind::Remap, id, &name, "Remap", Outcome::Done, now);
        }
    }

    /// Whether remaps work now (MacroForge on and remapping on).
    fn remaps_live(&self) -> bool {
        let d = lock(&self.shared.data);
        d.settings.enabled && d.settings.remaps_on
    }

    /// Notes in the log that remaps were turned on or off (`by`: what did it),
    /// when there are remaps and remap use is logged.
    fn note_remap_switch(&self, before: bool, by: &str) {
        let after = self.remaps_live();
        if before == after {
            return;
        }
        let wanted = {
            let d = lock(&self.shared.data);
            d.settings.log_runs && d.settings.log_remaps && d.library.active_remaps().next().is_some()
        };
        if wanted {
            let name = if after { "Remaps turned on" } else { "Remaps turned off" };
            self.log(Entry::new(self.backend.now(), name, by, Outcome::Done).with_kind(Kind::Remap));
        }
    }

    fn log(&self, e: Entry) {
        let log_runs = lock(&self.shared.data).settings.log_runs;
        if log_runs && !self.shared.demo {
            runlog::append_file(&self.shared.data_dir, &e);
        }
        lock(&self.shared.log).push(e);
        self.shared.wake();
    }

    /// Opens the snippet picker (tray menu).
    pub fn handle_picker(&mut self) {
        let _ = self.worker.send(Job::Picker);
    }

    pub fn stop_all(&mut self) {
        self.shared.cancel_runs();
    }

    pub fn panic(&mut self) {
        let n = lock(&self.shared.running).len();
        self.stop_all();
        if !self.shared.demo {
            crate::win::input::release_modifiers();
        }
        if n > 0 {
            self.shared.toast(format!("Stopped {n} macro{}", if n == 1 { "" } else { "s" }), false);
        }
    }

    fn finish_recording(&mut self, events: Vec<Recorded>) {
        let opts = {
            let d = lock(&self.shared.data);
            RecordOptions {
                mouse_moves: d.settings.record_mouse_moves,
                timing: d.settings.record_timing,
            }
        };
        let steps = recorder::tidy(recorder::to_steps(&events, &opts));
        {
            let mut r = lock(&self.shared.recorder);
            r.recording = false;
            r.since = None;
            r.events = events.len();
            r.result = Some(steps);
        }
        self.request_ui(UiRequest::Open(Some("recorder".into())));
        self.shared.wake();
    }

    /// Handles one message. Returns false to quit.
    pub fn handle(&mut self, msg: Inbox) -> bool {
        match msg {
            Inbox::Cmd(c) => return self.command(c),
            Inbox::Hook(h) => self.hook_msg(h),
            Inbox::Done(d) => {
                lock(&self.shared.running).retain(|r| r.run_id != d.run_id);
                let failed = matches!(d.entry.outcome, Outcome::Failed(_));
                let notify = lock(&self.shared.data).settings.notify_errors;
                if failed && notify {
                    self.backend.notify(&format!("{} failed", d.entry.name), &d.entry.outcome.label());
                }
                // A macro that changed the clipboard must not set off clipboard triggers.
                self.triggers.accept_clipboard(self.backend.clipboard_seq());
                self.log(d.entry);
            }
            Inbox::Trust(id) => {
                {
                    let mut d = lock(&self.shared.data);
                    if let Some(m) = d.library.macros.iter_mut().find(|m| m.id == id) {
                        m.trusted = true;
                    }
                }
                self.changed_by_engine();
            }
            Inbox::Notify(t, x) => self.backend.notify(&t, &x),
        }
        true
    }

    fn hook_msg(&mut self, h: HookMsg) {
        match h {
            HookMsg::Fire(id) => {
                let trigger = {
                    let d = lock(&self.shared.data);
                    d.library
                        .macro_by_id(id)
                        .map(|m| m.hotkeys().map(|h| h.describe()).collect::<Vec<_>>().join(" or "))
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| "Hotkey".into())
                };
                self.start_run(id, trigger, vec![]);
            }
            HookMsg::Expand(id, x) => {
                let _ = self.worker.send(Job::Expand(id, x));
            }
            HookMsg::Picker => {
                let _ = self.worker.send(Job::Picker);
            }
            HookMsg::Panic => self.panic(),
            HookMsg::Toggle => {
                let before = self.remaps_live();
                let on = {
                    let mut d = lock(&self.shared.data);
                    d.settings.enabled = !d.settings.enabled;
                    d.settings.enabled
                };
                self.changed_by_engine();
                self.note_remap_switch(before, "On/off shortcut");
                self.backend.notify("MacroForge", if on { "MacroForge is on." } else { "MacroForge is paused." });
            }
            HookMsg::Captured(s) => {
                *lock(&self.shared.captured) = Some(s);
                self.shared.wake();
            }
            HookMsg::Recorded(ev) => self.finish_recording(ev),
        }
    }

    fn command(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::SetData(d) => {
                let old_startup = lock(&self.shared.data).settings.start_with_windows;
                if d.settings.start_with_windows != old_startup {
                    if let Err(e) = self.shared.startup.set(d.settings.start_with_windows) {
                        self.shared.toast(format!("Could not change the start-with-Windows entry: {e}"), true);
                    }
                }
                let before = self.remaps_live();
                let was_enabled = lock(&self.shared.data).settings.enabled;
                let by = if d.settings.enabled == was_enabled {
                    "Settings"
                } else if d.settings.enabled {
                    "MacroForge switched on"
                } else {
                    "MacroForge paused"
                };
                *lock(&self.shared.data) = *d;
                self.save();
                self.push_config();
                self.note_remap_switch(before, by);
            }
            Cmd::Run { id, trigger } => self.start_run(id, trigger, vec![]),
            Cmd::StopAll => self.stop_all(),
            Cmd::StopRun(run_id) => {
                for r in lock(&self.shared.running).iter().filter(|r| r.run_id == run_id) {
                    r.cancel.store(true, Ordering::SeqCst);
                }
            }
            Cmd::StartRecording => {
                let moves = lock(&self.shared.data).settings.record_mouse_moves;
                {
                    let mut r = lock(&self.shared.recorder);
                    r.recording = true;
                    r.since = Some(Instant::now());
                    r.result = None;
                }
                if let Some(h) = &self.hook { h.send(HookCmd::StartRecording { moves }) }
                self.shared.wake();
            }
            Cmd::StopRecording => match &self.hook {
                Some(h) => h.send(HookCmd::StopRecording),
                None => {
                    // No hook (demo): an invented recording.
                    let ev = crate::demo::recording();
                    self.finish_recording(ev);
                }
            },
            Cmd::Capture(k) => {
                *lock(&self.shared.captured) = None;
                if let Some(h) = &self.hook {
                    h.send(HookCmd::Capture(k));
                }
            }
            Cmd::CancelCapture => {
                if let Some(h) = &self.hook {
                    h.send(HookCmd::CancelCapture);
                }
            }
            Cmd::SetEnabled(on) => {
                let before = self.remaps_live();
                lock(&self.shared.data).settings.enabled = on;
                self.changed_by_engine();
                self.note_remap_switch(before, if on { "MacroForge switched on" } else { "MacroForge paused" });
            }
            Cmd::SetProfile(name) => {
                lock(&self.shared.data).library.active_profile = name;
                self.changed_by_engine();
            }
            Cmd::ClearLog => {
                lock(&self.shared.log).clear();
                self.shared.wake();
            }
            Cmd::Handover(text) => return self.handover(&text),
            Cmd::Quit => {
                self.stop_all();
                self.take_remap_uses();
                self.shared.flush_log(self.backend.now(), true);
                return false;
            }
        }
        true
    }

    fn handover(&mut self, text: &str) -> bool {
        let (verb, rest) = text.split_once(' ').unwrap_or((text, ""));
        match verb {
            "run" => {
                let id = lock(&self.shared.data).library.macro_by_name(rest).map(|m| m.id);
                match id {
                    Some(id) => self.start_run(id, "Command line".into(), vec![]),
                    None => self.backend.notify("MacroForge", &format!("There is no macro called \"{rest}\".")),
                }
            }
            "stop" => self.panic(),
            "open" => self.request_ui(UiRequest::Open((!rest.is_empty()).then(|| rest.to_string()))),
            "quit" => {
                self.take_remap_uses();
                self.shared.flush_log(self.backend.now(), true);
                self.request_ui(UiRequest::Quit);
                self.shared.quit.store(true, Ordering::SeqCst);
                self.stop_all();
                return false;
            }
            _ => {}
        }
        true
    }

    /// Looks at the PC and starts macros whose triggers fired. Called twice a second.
    pub fn tick(&mut self, real: bool) {
        self.ticks += 1;
        self.take_remap_uses();
        self.shared.flush_log(self.backend.now(), false);
        if real {
            let locked = crate::win::system::session_locked();
            if self.was_locked && !locked {
                if let Some(h) = &self.hook {
                    h.send(HookCmd::Reset);
                }
            }
            self.was_locked = locked;
        }
        let (enabled, lib): (bool, Library) = {
            let d = lock(&self.shared.data);
            (d.settings.enabled && d.settings.triggers_on, d.library.clone())
        };
        if !enabled {
            self.triggers.forget_unwatched(&triggers::Needs::default());
            return;
        }
        let active: Vec<&crate::model::Macro> = lib.active_macros().collect();
        let needs = triggers::needs(active.iter().copied());
        let has_login = active.iter().any(|m| m.triggers.iter().any(|t| matches!(t, crate::model::Trigger::Login)));
        self.triggers.forget_unwatched(&needs);
        if !needs.any() && !has_login {
            return;
        }
        let slow = self.ticks % 4 == 1;
        let mut obs = Observation {
            now: Some(self.backend.now()),
            ..Default::default()
        };
        if real {
            if needs.processes {
                obs.processes = Some(crate::win::system::processes());
            }
            if needs.front {
                obs.front = Some(crate::win::windows::foreground_app().1);
            }
            if needs.idle {
                obs.idle_secs = crate::win::system::idle_seconds();
            }
            if needs.drives && (slow || self.ticks == 1) {
                obs.drives = Some(crate::win::system::drives());
            }
            if needs.network && (slow || self.ticks == 1) {
                obs.net_up = Some(crate::win::system::network_up());
            }
            if needs.folders && (slow || self.ticks == 1) {
                for f in triggers::watched_folders(active.iter().copied()) {
                    let path = crate::win::real::expand_env(&f);
                    match std::fs::read_dir(&path) {
                        Ok(rd) => {
                            let names = rd
                                .filter_map(|e| e.ok())
                                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                                .take(20_000)
                                .map(|e| e.file_name().to_string_lossy().into_owned())
                                .collect();
                            obs.folders.insert(f, names);
                        }
                        Err(_) => obs.gone_folders.push(f),
                    }
                }
            }
        }
        if needs.clipboard {
            let seq = self.backend.clipboard_seq();
            // A snippet pasted through the clipboard (and put the old text back).
            if self.shared.typing.load(Ordering::SeqCst) || self.shared.own_clip_seq.load(Ordering::SeqCst) == seq as u64 {
                self.triggers.accept_clipboard(seq);
            }
            obs.clipboard_seq = Some(seq);
        }
        let fired = self.triggers.update(&obs, active.iter().copied(), self.login);
        for f in fired {
            self.start_run(f.macro_id, f.trigger, f.vars);
        }
    }
}

/// Runs expansions and the picker one after another.
fn worker(rx: Receiver<Job>, b: Arc<dyn Backend>, shared: Arc<Shared>) {
    while let Ok(job) = rx.recv() {
        shared.typing.store(true, Ordering::SeqCst);
        run_job(job, b.as_ref(), &shared);
        shared.own_clip_seq.store(b.clipboard_seq() as u64, Ordering::SeqCst);
        shared.typing.store(false, Ordering::SeqCst);
    }
}

fn run_job(job: Job, b: &dyn Backend, shared: &Shared) {
    let lib = lock(&shared.data).library.clone();
    match job {
        Job::Expand(id, x) => {
            if let Some(s) = lib.snippets.iter().find(|s| s.id == id) {
                let res = perform_expansion(b, &lib, s, &x);
                if let Err(e) = &res {
                    shared.toast(format!("Snippet {}: {e}", s.abbr), true);
                }
                note_snippet(shared, b, s, &format!("Typed {}", s.abbr), res);
            }
        }
        Job::Picker => {
            let mut list: Vec<&crate::model::Snippet> = lib.active_snippets().collect();
            list.sort_by_key(|s| s.abbr.to_lowercase());
            let items: Vec<String> = list
                .iter()
                .map(|s| {
                    let preview: String = s.text.replace(['\r', '\n'], " ").chars().take(60).collect();
                    if s.label.is_empty() {
                        format!("{}    {preview}", s.abbr)
                    } else {
                        format!("{}    {}  —  {preview}", s.abbr, s.label)
                    }
                })
                .collect();
            if items.is_empty() || shared.demo {
                return;
            }
            if let Some(i) = crate::win::dialogs::pick("Insert a snippet", items) {
                let s = list[i];
                let x = Expansion {
                    id: s.id,
                    erase: 0,
                    delimiter: None,
                    case: crate::expand::CaseStyle::AsIs,
                };
                let res = perform_expansion(b, &lib, s, &x);
                if let Err(e) = &res {
                    shared.toast(format!("Snippet {}: {e}", s.abbr), true);
                }
                note_snippet(shared, b, s, "Snippet picker", res);
            }
        }
    }
}

/// Logs a snippet expansion by the snippet's name only, never its text.
fn note_snippet(shared: &Shared, b: &dyn Backend, s: &crate::model::Snippet, trigger: &str, res: Result<bool, String>) {
    let outcome = match res {
        Ok(true) => Outcome::Done,
        Ok(false) => Outcome::Skipped("the form was cancelled".into()),
        Err(e) => Outcome::Failed(e),
    };
    shared.note_use(Kind::Snippet, s.id, &s.log_name(), trigger, outcome, b.now());
}

/// The running engine, as seen from the main thread.
pub struct Engine {
    control: Control,
    join: Option<std::thread::JoinHandle<()>>,
    requests: Receiver<UiRequest>,
}

impl Engine {
    /// Starts the engine. `real`: hook, tray and triggers on the real PC;
    /// otherwise (demo, tests) the same logic without touching the system.
    pub fn start(shared: Arc<Shared>, backend: Arc<dyn Backend>, real: bool, login: bool) -> Engine {
        let (tx, rx) = channel::<Inbox>();
        let (req_tx, req_rx) = channel::<UiRequest>();
        let window_slot = Arc::new(AtomicU64::new(0));
        let slot = window_slot.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let w = slot.load(Ordering::SeqCst);
            if w != 0 {
                crate::service::post_wake(w as isize);
            }
        });
        let control = Control { tx: tx.clone(), wake: wake.clone() };
        let join = std::thread::Builder::new()
            .name("macroforge-engine".into())
            .spawn(move || {
                let mut core = Core::new(shared, backend, tx.clone(), wake.clone(), login);
                core.requests = Some(req_tx);
                if real {
                    crate::service::run(core, rx, tx, window_slot);
                } else {
                    run_headless(core, rx);
                }
            })
            .ok();
        Engine {
            control,
            join,
            requests: req_rx,
        }
    }

    pub fn control(&self) -> Control {
        self.control.clone()
    }

    /// Waits until something asks for the window (tray, second start, hotkey).
    ///
    /// The thread that showed the window must keep handling its messages: the
    /// closed window is only destroyed when its last message is handled, and
    /// until then it stays on screen as "Not responding".
    pub fn wait_request(&self) -> UiRequest {
        loop {
            crate::win::pump_messages(200);
            match self.requests.try_recv() {
                Ok(r) => return r,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return UiRequest::Quit,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    pub fn stop(mut self) {
        self.control.send(Cmd::Quit);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn run_headless(mut core: Core, rx: Receiver<Inbox>) {
    let mut last_tick = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(msg) => {
                if !core.handle(msg) {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if last_tick.elapsed() >= Duration::from_millis(500) {
            last_tick = Instant::now();
            core.tick(false);
        }
    }
    core.stop_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;
    use crate::model::{Macro, Trigger};
    use crate::startup::DryRun;
    use crate::store::Settings;

    fn shared_with(lib: Library) -> Arc<Shared> {
        let data = Data {
            version: 1,
            settings: Settings::default(),
            library: lib,
        };
        Arc::new(Shared::new(std::env::temp_dir(), data, true, Box::new(DryRun::default())))
    }

    fn wait_for(cond: impl Fn() -> bool) -> bool {
        for _ in 0..200 {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn runs_macros_logs_and_stops() {
        let mut lib = Library::default();
        let mut m = Macro::new(1, "Hello");
        m.steps.push(Step::TypeText {
            text: "hi".into(),
            method: crate::model::TypeMethod::Type,
        });
        lib.macros.push(m);
        let mut slow = Macro::new(2, "Slow");
        // The pretend clock does not really wait: repeat until stopped instead.
        slow.repeat = 0;
        slow.steps.push(Step::Wait { ms: 1000 });
        lib.macros.push(slow);
        let shared = shared_with(lib);
        let fake = Arc::new(FakeBackend::new());
        let engine = Engine::start(shared.clone(), fake.clone(), false, false);
        let c = engine.control();
        c.send(Cmd::Run { id: 1, trigger: "test".into() });
        assert!(wait_for(|| lock(&shared.log).entries.len() == 1));
        assert_eq!(fake.text(), "hi");
        assert_eq!(lock(&shared.log).entries[0].outcome, Outcome::Done);
        c.send(Cmd::Run { id: 2, trigger: "test".into() });
        assert!(wait_for(|| lock(&shared.running).len() == 1));
        // A second start while it runs is skipped.
        c.send(Cmd::Run { id: 2, trigger: "again".into() });
        assert!(wait_for(|| lock(&shared.log).entries.len() == 2));
        assert!(matches!(lock(&shared.log).entries[0].outcome, Outcome::Skipped(_)));
        c.send(Cmd::StopAll);
        assert!(wait_for(|| lock(&shared.running).is_empty()));
        assert!(wait_for(|| lock(&shared.log).entries.len() == 3));
        assert_eq!(lock(&shared.log).entries[0].outcome, Outcome::Stopped);
        engine.stop();
    }

    #[test]
    fn imported_macros_ask_first_and_are_trusted_after() {
        let mut lib = Library::default();
        let mut m = Macro::new(1, "Imported");
        m.trusted = false;
        m.steps.push(Step::RunCommand {
            command: "echo hi".into(),
            visible: false,
            wait: true,
            output_var: String::new(),
        });
        lib.macros.push(m);
        let shared = shared_with(lib);
        let fake = Arc::new(FakeBackend::new());
        fake.state().confirm = false;
        let engine = Engine::start(shared.clone(), fake.clone(), false, false);
        let c = engine.control();
        c.send(Cmd::Run { id: 1, trigger: "t".into() });
        assert!(wait_for(|| lock(&shared.log).entries.len() == 1));
        assert!(matches!(lock(&shared.log).entries[0].outcome, Outcome::Skipped(_)));
        assert!(!fake.log().iter().any(|l| l.starts_with("run:")), "declined: nothing ran");
        fake.state().confirm = true;
        c.send(Cmd::Run { id: 1, trigger: "t".into() });
        assert!(wait_for(|| lock(&shared.log).entries.len() == 2));
        assert!(fake.log().iter().any(|l| l == "run:echo hi [wait]"));
        assert!(wait_for(|| lock(&shared.data).library.macros[0].trusted));
        engine.stop();
    }

    #[test]
    fn an_imported_command_run_through_another_macro_still_asks_first() {
        // An imported file with two macros: "Harmless" only runs "Payload",
        // which runs a command. Starting "Harmless" must ask first.
        let mut lib = Library::default();
        let mut caller = Macro::new(1, "Harmless");
        caller.steps.push(Step::RunMacro { name: "Payload".into() });
        let mut payload = Macro::new(2, "Payload");
        payload.trusted = false;
        payload.steps.push(Step::RunCommand {
            command: "del stuff".into(),
            visible: false,
            wait: true,
            output_var: String::new(),
        });
        lib.macros.push(caller);
        lib.macros.push(payload);
        assert!(!lib.macros[0].needs_confirmation());
        assert_eq!(lib.needing_confirmation(&lib.macros[0]).len(), 1);
        assert!(lib.confirmation_summary(&lib.macros[0])[0].contains("del stuff"));
        let shared = shared_with(lib);
        let fake = Arc::new(FakeBackend::new());
        fake.state().confirm = false;
        let engine = Engine::start(shared.clone(), fake.clone(), false, false);
        let c = engine.control();
        c.send(Cmd::Run { id: 1, trigger: "t".into() });
        assert!(wait_for(|| lock(&shared.log).entries.len() == 1));
        assert!(matches!(lock(&shared.log).entries[0].outcome, Outcome::Skipped(_)));
        assert!(fake.log().iter().any(|l| l.starts_with("confirm:")));
        assert!(!fake.log().iter().any(|l| l.starts_with("run:")), "declined: nothing ran");
        // Confirmed: it runs, and the macro that holds the command is trusted from now on.
        fake.state().confirm = true;
        c.send(Cmd::Run { id: 1, trigger: "t".into() });
        assert!(wait_for(|| lock(&shared.log).entries.len() == 2));
        assert!(fake.log().iter().any(|l| l == "run:del stuff [wait]"));
        assert!(wait_for(|| lock(&shared.data).library.macros[1].trusted));
        engine.stop();
    }

    #[test]
    fn startup_goes_through_the_dry_run_and_handover_runs_by_name() {
        let mut lib = Library::default();
        let mut m = Macro::new(7, "Greet");
        m.steps.push(Step::TypeText {
            text: "سڵاو".into(),
            method: crate::model::TypeMethod::Type,
        });
        lib.macros.push(m);
        let shared = shared_with(lib);
        let fake = Arc::new(FakeBackend::new());
        let engine = Engine::start(shared.clone(), fake.clone(), false, false);
        let c = engine.control();
        let mut d = shared.data();
        d.settings.start_with_windows = true;
        c.send(Cmd::SetData(Box::new(d)));
        assert!(wait_for(|| shared.startup.enabled()));
        c.send(Cmd::Handover("run greet".into()));
        assert!(wait_for(|| fake.text() == "سڵاو"));
        engine.stop();
    }

    #[test]
    fn a_pasted_snippet_does_not_set_off_clipboard_triggers() {
        let mut lib = Library::default();
        let mut m = Macro::new(1, "On copy");
        m.triggers.push(Trigger::ClipboardChange);
        m.steps.push(Step::Notify {
            title: "copied".into(),
            text: String::new(),
        });
        lib.macros.push(m);
        let mut s = crate::model::Snippet::new(5, ";p", "pasted");
        s.method = crate::model::TypeMethod::Paste;
        lib.snippets.push(s);
        let shared = shared_with(lib);
        let fake = Arc::new(FakeBackend::new());
        let (tx, _rx) = channel();
        let mut core = Core::new(shared.clone(), fake.clone(), tx, Arc::new(|| {}), false);
        core.tick(false);
        fake.set_text(";p");
        let x = Expansion {
            id: 5,
            erase: 2,
            delimiter: None,
            case: crate::expand::CaseStyle::AsIs,
        };
        core.handle(Inbox::Hook(HookMsg::Expand(5, x)));
        assert!(wait_for(|| fake.text() == "pasted"
            && !shared.typing.load(Ordering::SeqCst)
            && shared.own_clip_seq.load(Ordering::SeqCst) == fake.clipboard_seq() as u64));
        core.tick(false);
        assert!(lock(&shared.running).is_empty(), "the paste is MacroForge's own clipboard change");
        // The user copying something does fire.
        fake.set_clipboard_text("from the user").unwrap();
        core.tick(false);
        assert_eq!(lock(&shared.running).len(), 1);
        core.stop_all();
    }

    #[test]
    fn hook_config_from_data() {
        let mut lib = Library::default();
        let mut m = Macro::new(1, "x");
        m.triggers.push(Trigger::Hotkey {
            hotkey: crate::keys::Hotkey::new("Ctrl+Alt+X"),
        });
        lib.macros.push(m);
        let mut off = Macro::new(2, "off");
        off.enabled = false;
        off.triggers.push(Trigger::Hotkey {
            hotkey: crate::keys::Hotkey::new("Ctrl+Alt+Y"),
        });
        lib.macros.push(off);
        lib.snippets.push(crate::model::Snippet::new(3, ";a", "A"));
        let d = Data {
            version: 1,
            settings: Settings::default(),
            library: lib,
        };
        let cfg = hook_config(&d);
        assert_eq!(cfg.bindings.len(), 2, "the macro and the picker");
        assert!(cfg.bindings.iter().any(|b| b.id == ID_PICKER));
        assert_eq!(cfg.snippets.len(), 1);
        assert!(cfg.panic.is_some());
        assert!(cfg.toggle.is_none());
    }

    fn remap_lib() -> Library {
        let mut lib = Library::default();
        lib.remaps.push(crate::model::Remap {
            id: 40,
            from: crate::model::RemapFrom::COPILOT,
            to: crate::model::RemapTo::Key(crate::keys::Key::Vk(0xA2)),
            enabled: true,
            scope: Scope::default(),
            note: String::new(),
        });
        lib
    }

    #[test]
    fn remap_presses_from_the_hook_are_logged_and_coalesced() {
        let shared = shared_with(remap_lib());
        let fake = Arc::new(FakeBackend::new());
        let (tx, _rx) = channel();
        let mut core = Core::new(shared.clone(), fake.clone(), tx, Arc::new(|| {}), false);
        for _ in 0..14 {
            assert!(shared.uses.push(40));
        }
        // A remap deleted since it was pressed is left out.
        shared.uses.push(99);
        core.tick(false);
        {
            let log = lock(&shared.log);
            assert_eq!(log.entries.len(), 1);
            let e = &log.entries[0];
            assert_eq!(e.kind, Kind::Remap);
            assert_eq!(e.title(), "Copilot key → LCtrl · used 14 times");
            assert_eq!(e.trigger, "Remap");
            assert_eq!(e.outcome, Outcome::Done);
        }
        // The next tick adds to the same line.
        shared.uses.push(40);
        core.tick(false);
        assert_eq!(lock(&shared.log).entries[0].count, 15);
        // Switched off in Settings: nothing more is logged.
        let mut d = shared.data();
        d.settings.log_remaps = false;
        core.handle(Inbox::Cmd(Cmd::SetData(Box::new(d))));
        shared.uses.push(40);
        core.tick(false);
        assert_eq!(lock(&shared.log).entries[0].count, 15);
        assert_eq!(shared.uses.drain(|_| {}), 0, "the ring is still emptied");
    }

    #[test]
    fn turning_remaps_off_and_on_is_noted() {
        let shared = shared_with(remap_lib());
        let fake = Arc::new(FakeBackend::new());
        let (tx, _rx) = channel();
        let mut core = Core::new(shared.clone(), fake.clone(), tx, Arc::new(|| {}), false);
        let mut d = shared.data();
        d.settings.remaps_on = false;
        core.handle(Inbox::Cmd(Cmd::SetData(Box::new(d.clone()))));
        core.handle(Inbox::Cmd(Cmd::SetEnabled(false)));
        d.settings.remaps_on = true;
        d.settings.enabled = true;
        core.handle(Inbox::Cmd(Cmd::SetData(Box::new(d))));
        core.handle(Inbox::Hook(HookMsg::Toggle));
        let log = lock(&shared.log);
        let notes: Vec<(String, String)> = log.entries.iter().rev().map(|e| (e.name.clone(), e.trigger.clone())).collect();
        assert_eq!(
            notes,
            vec![
                ("Remaps turned off".to_string(), "Settings".to_string()),
                ("Remaps turned on".to_string(), "MacroForge switched on".to_string()),
                ("Remaps turned off".to_string(), "On/off shortcut".to_string()),
            ],
            "pausing while remaps are already off notes nothing"
        );
        assert!(log.entries.iter().all(|e| e.kind == Kind::Remap));
    }

    #[test]
    fn snippet_expansions_are_logged_by_name_never_by_text() {
        let mut lib = Library::default();
        let mut s = crate::model::Snippet::new(5, ";addr", "14 Secret Street");
        s.label = "Home address".into();
        lib.snippets.push(s);
        let shared = shared_with(lib);
        let fake = Arc::new(FakeBackend::new());
        let (tx, _rx) = channel();
        let core = Core::new(shared.clone(), fake.clone(), tx, Arc::new(|| {}), false);
        for n in 1..=3 {
            fake.set_text(";addr");
            let x = Expansion {
                id: 5,
                erase: 5,
                delimiter: None,
                case: crate::expand::CaseStyle::AsIs,
            };
            let _ = core.worker.send(Job::Expand(5, x));
            assert!(wait_for(|| lock(&shared.log).entries.front().is_some_and(|e| e.count == n)));
        }
        let log = lock(&shared.log);
        assert_eq!(log.entries.len(), 1);
        let e = &log.entries[0];
        assert_eq!(e.kind, Kind::Snippet);
        assert_eq!(e.title(), "Home address (;addr) · used 3 times");
        assert_eq!(e.trigger, "Typed ;addr");
        let all = format!("{:?}", log.entries);
        assert!(!all.contains("Secret"), "the expanded text is never logged");
        assert!(!runlog::line(e).contains("Secret"));
    }
}
