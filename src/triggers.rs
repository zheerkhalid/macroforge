//! Event triggers: apps starting, closing or coming to the front, clock
//! times, repeating timers, idle time, USB drives, clipboard changes,
//! sign-in, the network connecting and new files in a folder.
//!
//! Pure logic: the engine looks at the PC every half second and hands what
//! it saw to [`TriggerState::update`], which compares it with the previous
//! look and says which macros to start. The first look only sets the
//! starting point, so nothing fires for things that were already so.

use crate::model::{app_matches, AppInfo, Macro, Trigger};
use jiff::civil::DateTime as NaiveDateTime;
use std::collections::{BTreeSet, HashMap, HashSet};

/// What the engine saw. Parts that no trigger needs are left as `None`.
#[derive(Clone, Debug, Default)]
pub struct Observation {
    pub now: Option<NaiveDateTime>,
    /// Running program file names, lower case.
    pub processes: Option<BTreeSet<String>>,
    pub front: Option<AppInfo>,
    pub idle_secs: u64,
    /// Letters of removable drives.
    pub drives: Option<BTreeSet<char>>,
    pub clipboard_seq: Option<u32>,
    pub net_up: Option<bool>,
    /// Folder (as written in the trigger) -> file names in it.
    pub folders: HashMap<String, BTreeSet<String>>,
    /// Watched folders that could not be read this time (removed, a drive
    /// taken out): when they come back, their files are not "new".
    pub gone_folders: Vec<String>,
}

/// A macro to start, with variables describing what happened.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fired {
    pub macro_id: u64,
    pub trigger: String,
    pub vars: Vec<(String, String)>,
}

/// What the engine needs to look at for these macros.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Needs {
    pub processes: bool,
    pub front: bool,
    pub idle: bool,
    pub drives: bool,
    pub clipboard: bool,
    pub network: bool,
    pub folders: bool,
    pub clock: bool,
}

impl Needs {
    pub fn any(&self) -> bool {
        self.processes || self.front || self.idle || self.drives || self.clipboard || self.network || self.folders || self.clock
    }
}

pub fn needs<'a>(macros: impl IntoIterator<Item = &'a Macro>) -> Needs {
    let mut n = Needs::default();
    for m in macros {
        for t in &m.triggers {
            match t {
                Trigger::AppStart { .. } | Trigger::AppClose { .. } => n.processes = true,
                Trigger::AppFocus { .. } => n.front = true,
                Trigger::Schedule { .. } | Trigger::Every { .. } => n.clock = true,
                Trigger::Idle { .. } => n.idle = true,
                Trigger::UsbDrive => n.drives = true,
                Trigger::ClipboardChange => n.clipboard = true,
                Trigger::NetworkConnect => n.network = true,
                Trigger::FileCreated { .. } => n.folders = true,
                Trigger::Hotkey { .. } | Trigger::Login => {}
            }
        }
    }
    n
}

/// The folders that file triggers watch.
pub fn watched_folders<'a>(macros: impl IntoIterator<Item = &'a Macro>) -> Vec<String> {
    let mut v: Vec<String> = macros
        .into_iter()
        .flat_map(|m| m.triggers.iter())
        .filter_map(|t| match t {
            Trigger::FileCreated { folder, .. } if !folder.trim().is_empty() => Some(folder.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// `*.pdf`, `report-??.xlsx`, `*` (case does not matter). Empty matches all.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.trim().to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    if p.is_empty() {
        return true;
    }
    // Iterative wildcard matching with backtracking on the last '*'.
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Parses "HH:MM" (also "H:MM").
pub fn parse_time(text: &str) -> Option<(u32, u32)> {
    let (h, m) = text.trim().split_once(':')?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = m.trim().parse().ok()?;
    (h < 24 && m < 60).then_some((h, m))
}

#[derive(Default)]
pub struct TriggerState {
    started: bool,
    // What the last look saw. `None` until it was looked at: a trigger needs
    // something to compare with, or a macro switched on later would take
    // every running app and every drive for new.
    processes: Option<BTreeSet<String>>,
    front_exe: Option<String>,
    drives: Option<BTreeSet<char>>,
    clip_seq: Option<u32>,
    net_up: Option<bool>,
    folders: HashMap<String, BTreeSet<String>>,
    last_minute: Option<(i16, i16, i8, i8)>,
    every_last: HashMap<(u64, usize), NaiveDateTime>,
    /// The day and time each clock trigger last fired: when the clock is
    /// put back (daylight saving ends), the same time does not fire twice.
    schedule_fired: HashMap<(u64, usize), (jiff::civil::Date, u32, u32)>,
    idle_fired: HashSet<(u64, usize)>,
}

impl TriggerState {
    pub fn new() -> TriggerState {
        TriggerState::default()
    }

    /// Takes the current clipboard as already seen (after MacroForge itself
    /// changed it, so a clipboard macro does not set itself off again).
    pub fn accept_clipboard(&mut self, seq: u32) {
        self.clip_seq = Some(seq);
    }

    /// Forgets what is not being watched (no macro needs it now, or triggers
    /// are off), so that old looks are never compared with later ones.
    pub fn forget_unwatched(&mut self, needs: &Needs) {
        if !needs.processes {
            self.processes = None;
        }
        if !needs.front {
            self.front_exe = None;
        }
        if !needs.drives {
            self.drives = None;
        }
        if !needs.clipboard {
            self.clip_seq = None;
        }
        if !needs.network {
            self.net_up = None;
        }
        if !needs.folders {
            self.folders.clear();
        }
        if !needs.any() {
            self.every_last.clear();
        }
    }

    /// Compares with the previous look. `login` is true for the first look
    /// after MacroForge was started at sign-in.
    pub fn update<'a>(&mut self, obs: &Observation, macros: impl IntoIterator<Item = &'a Macro>, login: bool) -> Vec<Fired> {
        let macros: Vec<&Macro> = macros.into_iter().collect();
        let first = !self.started;
        self.started = true;
        let mut out = Vec::new();
        let fire = |out: &mut Vec<Fired>, m: &Macro, t: &Trigger, vars: Vec<(String, String)>| {
            out.push(Fired {
                macro_id: m.id,
                trigger: t.describe(),
                vars,
            });
        };

        let procs_now = obs.processes.clone();
        let front_now = obs.front.as_ref().map(|a| a.exe.to_lowercase());
        let drives_now = obs.drives.clone();
        let minute = obs.now.map(|n| (n.year(), n.day_of_year(), n.hour(), n.minute()));
        let new_minute = minute.is_some() && minute != self.last_minute;

        for m in &macros {
            for (idx, t) in m.triggers.iter().enumerate() {
                match t {
                    Trigger::Login => {
                        if first && login {
                            fire(&mut out, m, t, vec![]);
                        }
                    }
                    Trigger::AppStart { app } | Trigger::AppClose { app } => {
                        let (Some(now), Some(was)) = (&procs_now, &self.processes) else { continue };
                        let matched = |set: &BTreeSet<String>| {
                            set.iter().find(|p| app_matches(app, &AppInfo::new(p, ""))).cloned()
                        };
                        let before = matched(was);
                        let after = matched(now);
                        match t {
                            Trigger::AppStart { .. } if before.is_none() => {
                                if let Some(p) = after {
                                    fire(&mut out, m, t, vec![("app".into(), p)]);
                                }
                            }
                            Trigger::AppClose { .. } if after.is_none() => {
                                if let Some(p) = before {
                                    fire(&mut out, m, t, vec![("app".into(), p)]);
                                }
                            }
                            _ => {}
                        }
                    }
                    Trigger::AppFocus { app } => {
                        let (Some(front), Some(exe), Some(was)) = (&obs.front, &front_now, &self.front_exe) else { continue };
                        if exe != was && app_matches(app, front) {
                            fire(
                                &mut out,
                                m,
                                t,
                                vec![("app".into(), front.exe.clone()), ("title".into(), front.title.clone())],
                            );
                        }
                    }
                    Trigger::Schedule { time, days } => {
                        let (Some(now), true) = (obs.now, new_minute) else { continue };
                        let Some((h, mi)) = parse_time(time) else { continue };
                        let day = now.weekday().to_monday_zero_offset();
                        if now.hour() as u32 == h && now.minute() as u32 == mi && days & (1 << day) != 0 {
                            let stamp = (now.date(), h, mi);
                            if self.schedule_fired.insert((m.id, idx), stamp) != Some(stamp) {
                                fire(&mut out, m, t, vec![]);
                            }
                        }
                    }
                    Trigger::Every { minutes } => {
                        let Some(now) = obs.now else { continue };
                        let key = (m.id, idx);
                        let last = *self.every_last.entry(key).or_insert(now);
                        if now < last {
                            // The clock was put back (daylight saving ended, or by
                            // hand): count from now instead of waiting it out.
                            self.every_last.insert(key, now);
                            continue;
                        }
                        let every = (*minutes).max(1) as i64 * 60;
                        if now.duration_since(last).as_secs() >= every {
                            self.every_last.insert(key, now);
                            fire(&mut out, m, t, vec![]);
                        }
                    }
                    Trigger::Idle { seconds } => {
                        let key = (m.id, idx);
                        if obs.idle_secs >= *seconds as u64 {
                            if self.idle_fired.insert(key) && !first {
                                fire(&mut out, m, t, vec![("idle".into(), obs.idle_secs.to_string())]);
                            }
                        } else {
                            self.idle_fired.remove(&key);
                        }
                    }
                    Trigger::UsbDrive => {
                        let (Some(now), Some(was)) = (&drives_now, &self.drives) else { continue };
                        for d in now.difference(was) {
                            fire(&mut out, m, t, vec![("drive".into(), format!("{d}:"))]);
                        }
                    }
                    Trigger::ClipboardChange => {
                        let (Some(seq), Some(was)) = (obs.clipboard_seq, self.clip_seq) else { continue };
                        if seq != was {
                            fire(&mut out, m, t, vec![]);
                        }
                    }
                    Trigger::NetworkConnect => {
                        let (Some(up), Some(was)) = (obs.net_up, self.net_up) else { continue };
                        if up && !was {
                            fire(&mut out, m, t, vec![]);
                        }
                    }
                    Trigger::FileCreated { folder, pattern } => {
                        let Some(now) = obs.folders.get(folder) else { continue };
                        let Some(before) = self.folders.get(folder) else { continue };
                        for name in now.difference(before) {
                            if glob_match(pattern, name) {
                                let path = std::path::Path::new(folder).join(name);
                                fire(
                                    &mut out,
                                    m,
                                    t,
                                    vec![
                                        ("file".into(), path.to_string_lossy().into_owned()),
                                        ("filename".into(), name.clone()),
                                    ],
                                );
                            }
                        }
                    }
                    Trigger::Hotkey { .. } => {}
                }
            }
        }

        // Not everything is looked at every time: keep the last look.
        self.processes = procs_now.or(self.processes.take());
        self.front_exe = front_now.or(self.front_exe.take());
        self.drives = drives_now.or(self.drives.take());
        self.clip_seq = obs.clipboard_seq.or(self.clip_seq);
        self.net_up = obs.net_up.or(self.net_up);
        for (k, v) in &obs.folders {
            self.folders.insert(k.clone(), v.clone());
        }
        for k in &obs.gone_folders {
            self.folders.remove(k);
        }
        if minute.is_some() {
            self.last_minute = minute;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32, s: u32) -> NaiveDateTime {
        // 2026-12-07 is a Monday.
        jiff::civil::date(2026, 12, 7).at(h as i8, m as i8, s as i8, 0)
    }

    fn mac(id: u64, t: Trigger) -> Macro {
        let mut m = Macro::new(id, &format!("m{id}"));
        m.triggers.push(t);
        m
    }

    fn procs(list: &[&str]) -> Option<BTreeSet<String>> {
        Some(list.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn app_start_close_and_focus() {
        let ms = vec![
            mac(1, Trigger::AppStart { app: "calc.exe".into() }),
            mac(2, Trigger::AppClose { app: "calc".into() }),
            mac(3, Trigger::AppFocus { app: "notepad.exe".into() }),
        ];
        let mut st = TriggerState::new();
        let mut o = Observation {
            processes: procs(&["explorer.exe", "calc.exe"]),
            front: Some(AppInfo::new("explorer.exe", "")),
            ..Default::default()
        };
        assert!(st.update(&o, &ms, false).is_empty(), "already running: nothing fires");
        o.processes = procs(&["explorer.exe"]);
        let f = st.update(&o, &ms, false);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].macro_id, 2);
        assert_eq!(f[0].vars, vec![("app".to_string(), "calc.exe".to_string())]);
        o.processes = procs(&["explorer.exe", "calc.exe"]);
        o.front = Some(AppInfo::new("Notepad.exe", "x"));
        let ids: Vec<u64> = st.update(&o, &ms, false).iter().map(|f| f.macro_id).collect();
        assert_eq!(ids, vec![1, 3]);
        assert!(st.update(&o, &ms, false).is_empty(), "no change, no fire");
    }

    #[test]
    fn schedule_every_and_idle() {
        let ms = vec![
            mac(1, Trigger::Schedule { time: "09:00".into(), days: 0b1 }),
            mac(2, Trigger::Schedule { time: "09:00".into(), days: 0b10 }),
            mac(3, Trigger::Every { minutes: 5 }),
            mac(4, Trigger::Idle { seconds: 60 }),
        ];
        let mut st = TriggerState::new();
        let obs = |t: NaiveDateTime, idle: u64| Observation {
            now: Some(t),
            idle_secs: idle,
            ..Default::default()
        };
        assert!(st.update(&obs(at(8, 59, 50), 0), &ms, false).is_empty());
        let f = st.update(&obs(at(9, 0, 1), 0), &ms, false);
        assert_eq!(f.iter().map(|f| f.macro_id).collect::<Vec<_>>(), vec![1], "Monday only");
        assert!(st.update(&obs(at(9, 0, 30), 0), &ms, false).is_empty(), "once per minute");
        let f = st.update(&obs(at(9, 4, 50), 70), &ms, false);
        assert_eq!(f.iter().map(|f| f.macro_id).collect::<Vec<_>>(), vec![3, 4]);
        assert!(st.update(&obs(at(9, 4, 51), 71), &ms, false).is_empty(), "idle fires once");
        st.update(&obs(at(9, 4, 52), 0), &ms, false);
        let f = st.update(&obs(at(9, 4, 55), 65), &ms, false);
        assert_eq!(f.iter().map(|f| f.macro_id).collect::<Vec<_>>(), vec![4], "again after activity");
    }

    #[test]
    fn drives_clipboard_network_login_and_files() {
        let ms = vec![
            mac(1, Trigger::UsbDrive),
            mac(2, Trigger::ClipboardChange),
            mac(3, Trigger::NetworkConnect),
            mac(4, Trigger::Login),
            mac(5, Trigger::FileCreated { folder: "C:\\In".into(), pattern: "*.pdf".into() }),
        ];
        let mut st = TriggerState::new();
        let mut o = Observation {
            drives: Some(['C'].into_iter().collect()),
            clipboard_seq: Some(10),
            net_up: Some(false),
            ..Default::default()
        };
        o.folders.insert("C:\\In".into(), ["a.pdf".to_string()].into_iter().collect());
        let f = st.update(&o, &ms, true);
        assert_eq!(f.iter().map(|f| f.macro_id).collect::<Vec<_>>(), vec![4], "sign-in fires on the first look only");
        o.drives = Some(['C', 'E'].into_iter().collect());
        o.clipboard_seq = Some(11);
        o.net_up = Some(true);
        o.folders.insert(
            "C:\\In".into(),
            ["a.pdf".to_string(), "b.PDF".to_string(), "c.txt".to_string()].into_iter().collect(),
        );
        let f = st.update(&o, &ms, true);
        assert_eq!(f.iter().map(|f| f.macro_id).collect::<Vec<_>>(), vec![1, 2, 3, 5]);
        assert_eq!(f[0].vars[0].1, "E:");
        assert_eq!(f[3].vars[1].1, "b.PDF");
        assert!(st.update(&o, &ms, true).is_empty());
        st.accept_clipboard(12);
        o.clipboard_seq = Some(12);
        assert!(st.update(&o, &ms, true).is_empty(), "MacroForge's own change is ignored");
    }

    #[test]
    fn clock_put_back_neither_stalls_nor_repeats() {
        let ms = vec![
            mac(1, Trigger::Schedule { time: "01:30".into(), days: 0b111_1111 }),
            mac(2, Trigger::Every { minutes: 5 }),
        ];
        let mut st = TriggerState::new();
        let obs = |t: NaiveDateTime| Observation {
            now: Some(t),
            ..Default::default()
        };
        st.update(&obs(at(1, 29, 0)), &ms, false);
        let f = st.update(&obs(at(1, 30, 0)), &ms, false);
        assert_eq!(f.iter().map(|f| f.macro_id).collect::<Vec<_>>(), vec![1]);
        st.update(&obs(at(1, 59, 59)), &ms, false);
        // Daylight saving ends: 02:00 becomes 01:00 again.
        let f = st.update(&obs(at(1, 0, 0)), &ms, false);
        assert!(f.is_empty());
        let f = st.update(&obs(at(1, 30, 0)), &ms, false);
        assert!(f.iter().all(|f| f.macro_id != 1), "01:30 does not fire twice in one night");
        // "Every 5 minutes" keeps going after the clock went back, not an hour later.
        let f = st.update(&obs(at(1, 35, 1)), &ms, false);
        assert_eq!(f.iter().map(|f| f.macro_id).collect::<Vec<_>>(), vec![2]);
        // The next day 01:30 fires again.
        let next = at(1, 30, 0) + jiff::SignedDuration::from_hours(24);
        let f = st.update(&obs(next), &ms, false);
        assert!(f.iter().any(|f| f.macro_id == 1));
    }

    #[test]
    fn a_folder_that_comes_back_does_not_fire_for_its_old_files() {
        let ms = vec![mac(1, Trigger::FileCreated { folder: "E:\\Scans".into(), pattern: "*".into() })];
        let mut st = TriggerState::new();
        let files = |names: &[&str]| -> BTreeSet<String> { names.iter().map(|s| s.to_string()).collect() };
        let mut o = Observation::default();
        o.folders.insert("E:\\Scans".into(), files(&["a.png"]));
        st.update(&o, &ms, false);
        // The drive is taken out: the folder cannot be read.
        let gone = Observation {
            gone_folders: vec!["E:\\Scans".into()],
            ..Default::default()
        };
        assert!(st.update(&gone, &ms, false).is_empty());
        // Another drive with the same letter, holding 300 old files, is put in.
        let many: Vec<String> = (0..300).map(|i| format!("old{i}.png")).collect();
        let mut o = Observation::default();
        o.folders.insert("E:\\Scans".into(), many.iter().cloned().collect());
        assert!(st.update(&o, &ms, false).is_empty(), "the files already there are not new");
        // A file that really is new fires.
        let mut more: BTreeSet<String> = many.iter().cloned().collect();
        more.insert("new.png".into());
        let mut o = Observation::default();
        o.folders.insert("E:\\Scans".into(), more);
        let f = st.update(&o, &ms, false);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].vars[1].1, "new.png");
    }

    #[test]
    fn globs_times_and_needs() {
        assert!(glob_match("*.pdf", "Report.PDF"));
        assert!(glob_match("report-??.xlsx", "report-07.xlsx"));
        assert!(!glob_match("report-??.xlsx", "report-7.xlsx"));
        assert!(glob_match("", "x"));
        assert!(glob_match("a*b*c", "aXXbYYc"));
        assert!(!glob_match("a*b*c", "aXXbYY"));
        assert_eq!(parse_time("9:05"), Some((9, 5)));
        assert_eq!(parse_time("24:00"), None);
        let ms = vec![mac(1, Trigger::UsbDrive), mac(2, Trigger::Every { minutes: 1 })];
        let n = needs(&ms);
        assert!(n.drives && n.clock && !n.processes);
        let ms = vec![mac(1, Trigger::FileCreated { folder: "D:\\x".into(), pattern: String::new() })];
        assert_eq!(watched_folders(&ms), vec!["D:\\x".to_string()]);
    }

    #[test]
    fn triggers_switched_on_later_start_from_what_is_there() {
        let idle = vec![mac(9, Trigger::Idle { seconds: 60 })];
        let ms = vec![
            mac(1, Trigger::AppStart { app: "calc.exe".into() }),
            mac(2, Trigger::UsbDrive),
            mac(3, Trigger::ClipboardChange),
            mac(4, Trigger::NetworkConnect),
            mac(5, Trigger::AppFocus { app: "calc.exe".into() }),
        ];
        let mut st = TriggerState::new();
        st.update(&Observation::default(), &idle, false);
        let mut o = Observation {
            processes: procs(&["calc.exe"]),
            front: Some(AppInfo::new("calc.exe", "")),
            drives: Some(['C', 'D'].into_iter().collect()),
            clipboard_seq: Some(77),
            net_up: Some(true),
            ..Default::default()
        };
        assert!(st.update(&o, &ms, false).is_empty(), "nothing changed, it was only looked at");
        // Off for a while, with changes meanwhile, and on again.
        st.forget_unwatched(&Needs::default());
        o.clipboard_seq = Some(99);
        o.drives = Some(['C', 'D', 'E'].into_iter().collect());
        assert!(st.update(&o, &ms, false).is_empty());
        o.clipboard_seq = Some(100);
        let ids: Vec<u64> = st.update(&o, &ms, false).iter().map(|f| f.macro_id).collect();
        assert_eq!(ids, vec![3]);
    }
}
