//! The things a user makes: macros (triggers + steps), text snippets and key
//! remaps, grouped in folders and switched by profiles.

use crate::keys::{format_chord, parse_chord, Chord, Hotkey, Key, MOD_SHIFT, MOD_WIN};
use std::fmt;
use serde::{Deserialize, Serialize};

/// Which apps something applies to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScopeMode {
    #[default]
    Everywhere,
    OnlyIn,
    NotIn,
}

/// A set of apps, each written as a program name (`notepad.exe`) or as
/// `title:` followed by part of a window title.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub struct Scope {
    #[serde(default)]
    pub mode: ScopeMode,
    #[serde(default)]
    pub apps: Vec<String>,
}

impl Scope {
    pub fn everywhere() -> Scope {
        Scope::default()
    }

    pub fn only(apps: &[&str]) -> Scope {
        Scope {
            mode: ScopeMode::OnlyIn,
            apps: apps.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// Whether this applies while `app` is in front.
    pub fn allows(&self, app: &AppInfo) -> bool {
        let any = self.apps.iter().any(|m| app_matches(m, app));
        match self.mode {
            ScopeMode::Everywhere => true,
            ScopeMode::OnlyIn => any,
            ScopeMode::NotIn => !any,
        }
    }

    /// More specific scopes win when two hotkeys share keys.
    pub fn specificity(&self) -> u8 {
        match self.mode {
            ScopeMode::OnlyIn => 2,
            ScopeMode::NotIn => 1,
            ScopeMode::Everywhere => 0,
        }
    }

    pub fn describe(&self) -> String {
        match self.mode {
            ScopeMode::Everywhere => "Everywhere".into(),
            ScopeMode::OnlyIn => format!("Only in {}", self.apps.join(", ")),
            ScopeMode::NotIn => format!("Not in {}", self.apps.join(", ")),
        }
    }
}

/// The app in front: its program file name and window title.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct AppInfo {
    pub exe: String,
    pub title: String,
}

impl AppInfo {
    pub fn new(exe: &str, title: &str) -> AppInfo {
        AppInfo {
            exe: exe.to_string(),
            title: title.to_string(),
        }
    }
}

/// `notepad.exe`, `notepad`, `title:Invoice` or `title:/regex/`.
pub fn app_matches(pattern: &str, app: &AppInfo) -> bool {
    let p = pattern.trim();
    if p.is_empty() {
        return false;
    }
    if let Some(t) = p.strip_prefix("title:") {
        let t = t.trim();
        if t.len() > 2 && t.starts_with('/') && t.ends_with('/') {
            return regex::RegexBuilder::new(&t[1..t.len() - 1])
                .case_insensitive(true)
                .build()
                .map(|r| r.is_match(&app.title))
                .unwrap_or(false);
        }
        return !t.is_empty() && app.title.to_lowercase().contains(&t.to_lowercase());
    }
    let exe = app.exe.to_lowercase();
    let want = p.to_lowercase();
    exe == want || exe.strip_suffix(".exe") == Some(want.as_str())
}

/// How to find a window for a window step or condition.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", tag = "by", content = "value")]
pub enum WindowMatch {
    /// The window in front.
    #[default]
    Active,
    /// Part of the title (case does not matter).
    Title(String),
    /// The program file name, e.g. `notepad.exe`.
    Program(String),
    /// A regular expression on the title.
    TitleRegex(String),
}

impl WindowMatch {
    pub fn describe(&self) -> String {
        match self {
            WindowMatch::Active => "the active window".into(),
            WindowMatch::Title(t) => format!("window \"{t}\""),
            WindowMatch::Program(p) => format!("{p} window"),
            WindowMatch::TitleRegex(r) => format!("window /{r}/"),
        }
    }

    pub fn matches(&self, exe: &str, title: &str) -> bool {
        match self {
            WindowMatch::Active => true,
            WindowMatch::Title(t) => {
                !t.trim().is_empty() && title.to_lowercase().contains(&t.trim().to_lowercase())
            }
            WindowMatch::Program(p) => app_matches(p, &AppInfo::new(exe, title)),
            WindowMatch::TitleRegex(r) => regex::RegexBuilder::new(r)
                .case_insensitive(true)
                .build()
                .map(|re| re.is_match(title))
                .unwrap_or(false),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Snap {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
    Maximize,
}

impl Snap {
    pub const ALL: [Snap; 10] = [
        Snap::Left,
        Snap::Right,
        Snap::Top,
        Snap::Bottom,
        Snap::TopLeft,
        Snap::TopRight,
        Snap::BottomLeft,
        Snap::BottomRight,
        Snap::Center,
        Snap::Maximize,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Snap::Left => "Left half",
            Snap::Right => "Right half",
            Snap::Top => "Top half",
            Snap::Bottom => "Bottom half",
            Snap::TopLeft => "Top-left quarter",
            Snap::TopRight => "Top-right quarter",
            Snap::BottomLeft => "Bottom-left quarter",
            Snap::BottomRight => "Bottom-right quarter",
            Snap::Center => "Centre (two thirds)",
            Snap::Maximize => "Fill the screen",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Toggle {
    On,
    Off,
    #[default]
    Toggle,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum WindowOp {
    Activate,
    Minimize,
    Maximize,
    Restore,
    Close,
    AlwaysOnTop { set: Toggle },
    Move { x: i32, y: i32, width: i32, height: i32 },
    Snap { to: Snap },
}

impl WindowOp {
    pub fn label(&self) -> String {
        match self {
            WindowOp::Activate => "Bring to front".into(),
            WindowOp::Minimize => "Minimise".into(),
            WindowOp::Maximize => "Maximise".into(),
            WindowOp::Restore => "Restore".into(),
            WindowOp::Close => "Close".into(),
            WindowOp::AlwaysOnTop { set } => match set {
                Toggle::On => "Always on top: on".into(),
                Toggle::Off => "Always on top: off".into(),
                Toggle::Toggle => "Toggle always on top".into(),
            },
            WindowOp::Move {
                x,
                y,
                width,
                height,
            } => format!("Move to {x}, {y} size {width} x {height}"),
            WindowOp::Snap { to } => format!("Snap: {}", to.label().to_lowercase()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
    X1,
    X2,
}

impl MouseButton {
    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "left",
            MouseButton::Right => "right",
            MouseButton::Middle => "middle",
            MouseButton::X1 => "back (X1)",
            MouseButton::X2 => "forward (X2)",
        }
    }

    pub fn key(self) -> Key {
        match self {
            MouseButton::Left => Key::MouseLeft,
            MouseButton::Right => Key::MouseRight,
            MouseButton::Middle => Key::MouseMiddle,
            MouseButton::X1 => Key::MouseX1,
            MouseButton::X2 => Key::MouseX2,
        }
    }

    pub fn from_key(k: Key) -> Option<MouseButton> {
        Some(match k {
            Key::MouseLeft => MouseButton::Left,
            Key::MouseRight => MouseButton::Right,
            Key::MouseMiddle => MouseButton::Middle,
            Key::MouseX1 => MouseButton::X1,
            Key::MouseX2 => MouseButton::X2,
            _ => return None,
        })
    }
}

/// Where a mouse step happens.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "at")]
pub enum MousePos {
    /// Where the pointer already is.
    Current,
    /// Screen pixels.
    Screen { x: i32, y: i32 },
    /// Pixels from the top-left corner of the active window.
    Window { x: i32, y: i32 },
    /// Pixels from where the pointer is.
    Offset { dx: i32, dy: i32 },
    /// The centre of a picture found on screen (plus an offset).
    Image {
        path: String,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        #[serde(default)]
        dx: i32,
        #[serde(default)]
        dy: i32,
    },
}

pub fn default_tolerance() -> u8 {
    24
}

impl MousePos {
    pub fn describe(&self) -> String {
        match self {
            MousePos::Current => "where the pointer is".into(),
            MousePos::Screen { x, y } => format!("{x}, {y} on screen"),
            MousePos::Window { x, y } => format!("{x}, {y} in the window"),
            MousePos::Offset { dx, dy } => format!("{dx:+}, {dy:+} from the pointer"),
            MousePos::Image { path, .. } => format!("on picture {}", file_name(path)),
        }
    }
}

pub fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "do")]
pub enum MouseAction {
    Move,
    Click {
        #[serde(default)]
        button: MouseButton,
        #[serde(default = "one")]
        count: u32,
    },
    Down {
        #[serde(default)]
        button: MouseButton,
    },
    Up {
        #[serde(default)]
        button: MouseButton,
    },
    /// Press at the position, move to `to`, release.
    Drag {
        #[serde(default)]
        button: MouseButton,
        to: MousePos,
    },
    /// Wheel notches: positive is up (or right when horizontal).
    Wheel {
        amount: i32,
        #[serde(default)]
        horizontal: bool,
    },
}

fn one() -> u32 {
    1
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeyDir {
    #[default]
    Press,
    Down,
    Up,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowState {
    Exists,
    Active,
    Closed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    Equals,
    NotEquals,
    Contains,
    StartsWith,
    Matches,
    Greater,
    Less,
    IsEmpty,
}

impl Compare {
    pub const ALL: [Compare; 8] = [
        Compare::Equals,
        Compare::NotEquals,
        Compare::Contains,
        Compare::StartsWith,
        Compare::Matches,
        Compare::Greater,
        Compare::Less,
        Compare::IsEmpty,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Compare::Equals => "is",
            Compare::NotEquals => "is not",
            Compare::Contains => "contains",
            Compare::StartsWith => "starts with",
            Compare::Matches => "matches pattern",
            Compare::Greater => "is greater than",
            Compare::Less => "is less than",
            Compare::IsEmpty => "is empty",
        }
    }

    /// Compares `a` with `b`; numbers compare as numbers.
    pub fn test(self, a: &str, b: &str) -> bool {
        let num = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok();
        match self {
            Compare::Equals => match (num(a), num(b)) {
                (Some(x), Some(y)) if x.is_finite() && y.is_finite() => (x - y).abs() < 1e-9,
                _ => a.trim().eq_ignore_ascii_case(b.trim()) || a == b,
            },
            Compare::NotEquals => !Compare::Equals.test(a, b),
            Compare::Contains => a.to_lowercase().contains(&b.to_lowercase()),
            Compare::StartsWith => a.to_lowercase().starts_with(&b.to_lowercase()),
            Compare::Matches => regex::Regex::new(b)
                .map(|r| r.is_match(a))
                .unwrap_or(false),
            Compare::Greater => match (num(a), num(b)) {
                (Some(x), Some(y)) => x > y,
                _ => a > b,
            },
            Compare::Less => match (num(a), num(b)) {
                (Some(x), Some(y)) => x < y,
                _ => a < b,
            },
            Compare::IsEmpty => a.trim().is_empty(),
        }
    }
}

/// What an If or a While step tests.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "test")]
pub enum Condition {
    WindowExists { window: WindowMatch },
    WindowActive { window: WindowMatch },
    Clipboard { compare: Compare, value: String },
    Variable { name: String, compare: Compare, value: String },
    PixelIs { x: i32, y: i32, color: String, #[serde(default = "default_tolerance")] tolerance: u8 },
    ImageOnScreen { path: String, #[serde(default = "default_tolerance")] tolerance: u8 },
    FileExists { path: String },
}

impl Condition {
    pub fn describe(&self) -> String {
        match self {
            Condition::WindowExists { window } => format!("{} exists", window.describe()),
            Condition::WindowActive { window } => format!("{} is in front", window.describe()),
            Condition::Clipboard { compare, value } => {
                if *compare == Compare::IsEmpty {
                    "the clipboard is empty".into()
                } else {
                    format!("the clipboard {} \"{value}\"", compare.label())
                }
            }
            Condition::Variable {
                name,
                compare,
                value,
            } => {
                if *compare == Compare::IsEmpty {
                    format!("{{{name}}} is empty")
                } else {
                    format!("{{{name}}} {} \"{value}\"", compare.label())
                }
            }
            Condition::PixelIs { x, y, color, .. } => format!("pixel {x}, {y} is {color}"),
            Condition::ImageOnScreen { path, .. } => {
                format!("picture {} is on screen", file_name(path))
            }
            Condition::FileExists { path } => format!("file {} exists", file_name(path)),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "find")]
pub enum TextTransform {
    Upper,
    Lower,
    Title,
    Trim,
    /// Regular-expression replace: (pattern, replacement).
    Replace(String, String),
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum ClipOp {
    /// Copy the clipboard text into a variable.
    Get { var: String },
    /// Put text on the clipboard (placeholders allowed).
    Set { text: String },
    /// Change the text on the clipboard.
    Transform { transform: TextTransform },
    Clear,
    /// Press Ctrl+C and wait for the clipboard to change.
    CopySelection {
        #[serde(default)]
        var: String,
    },
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "path")]
pub enum Sound {
    Beep,
    Info,
    Warning,
    Error,
    File(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKey {
    VolumeUp,
    VolumeDown,
    Mute,
    PlayPause,
    Next,
    Previous,
    Stop,
}

impl MediaKey {
    pub const ALL: [MediaKey; 7] = [
        MediaKey::VolumeUp,
        MediaKey::VolumeDown,
        MediaKey::Mute,
        MediaKey::PlayPause,
        MediaKey::Next,
        MediaKey::Previous,
        MediaKey::Stop,
    ];

    pub fn vk(self) -> u16 {
        match self {
            MediaKey::VolumeUp => 0xAF,
            MediaKey::VolumeDown => 0xAE,
            MediaKey::Mute => 0xAD,
            MediaKey::PlayPause => 0xB3,
            MediaKey::Next => 0xB0,
            MediaKey::Previous => 0xB1,
            MediaKey::Stop => 0xB2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaKey::VolumeUp => "Volume up",
            MediaKey::VolumeDown => "Volume down",
            MediaKey::Mute => "Mute / unmute",
            MediaKey::PlayPause => "Play / pause",
            MediaKey::Next => "Next track",
            MediaKey::Previous => "Previous track",
            MediaKey::Stop => "Stop playback",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAction {
    LockPc,
    DisplayOff,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TypeMethod {
    /// Typed character by character (works in every keyboard layout).
    #[default]
    Type,
    /// Put on the clipboard and pasted; the clipboard is restored afterwards.
    Paste,
}

/// One step of a macro. Blocks are flat: `If` … `Else` … `End`,
/// `Repeat` … `End`, `While` … `End`, so the list can be reordered by dragging.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "step")]
pub enum Step {
    TypeText {
        text: String,
        #[serde(default)]
        method: TypeMethod,
    },
    SendKeys {
        keys: String,
    },
    Key {
        key: Key,
        #[serde(default)]
        dir: KeyDir,
    },
    Open {
        target: String,
        #[serde(default)]
        args: String,
    },
    RunCommand {
        command: String,
        #[serde(default)]
        visible: bool,
        #[serde(default)]
        wait: bool,
        /// Where to put what the command printed (only when waiting).
        #[serde(default)]
        output_var: String,
    },
    Window {
        #[serde(default)]
        window: WindowMatch,
        op: WindowOp,
    },
    Mouse {
        action: MouseAction,
        pos: MousePos,
    },
    Wait {
        ms: u64,
    },
    WaitWindow {
        window: WindowMatch,
        state: WindowState,
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
    WaitPixel {
        x: i32,
        y: i32,
        color: String,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
    WaitImage {
        path: String,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        #[serde(default = "default_timeout")]
        timeout_ms: u64,
    },
    If {
        cond: Condition,
        #[serde(default)]
        not: bool,
    },
    Else,
    End,
    Repeat {
        count: u32,
    },
    While {
        cond: Condition,
        #[serde(default)]
        not: bool,
        #[serde(default = "default_max_loops")]
        max: u32,
    },
    Break,
    Clipboard {
        op: ClipOp,
    },
    SetVar {
        name: String,
        value: String,
    },
    Prompt {
        var: String,
        message: String,
        #[serde(default)]
        default: String,
    },
    Notify {
        title: String,
        text: String,
    },
    Message {
        title: String,
        text: String,
    },
    PlaySound {
        sound: Sound,
    },
    Media {
        key: MediaKey,
    },
    System {
        action: SystemAction,
    },
    RunMacro {
        name: String,
    },
    Script {
        code: String,
    },
    Comment {
        text: String,
    },
}

pub fn default_timeout() -> u64 {
    10_000
}

pub fn default_max_loops() -> u32 {
    1000
}

impl Step {
    /// Opens a block that needs an `End`.
    pub fn opens_block(&self) -> bool {
        matches!(self, Step::If { .. } | Step::Repeat { .. } | Step::While { .. })
    }

    /// Steps that start programs or run code, which imported macros must
    /// confirm before their first run.
    pub fn is_sensitive(&self) -> bool {
        matches!(
            self,
            Step::RunCommand { .. } | Step::Open { .. } | Step::Script { .. }
        )
    }

    /// A one-line summary for the step list.
    pub fn summary(&self) -> String {
        fn short(s: &str, n: usize) -> String {
            let one: String = s.replace(['\r', '\n'], " ⏎ ");
            if one.chars().count() > n {
                format!("{}…", one.chars().take(n).collect::<String>())
            } else {
                one
            }
        }
        match self {
            Step::TypeText { text, method } => match method {
                TypeMethod::Type => format!("Type \"{}\"", short(text, 60)),
                TypeMethod::Paste => format!("Paste \"{}\"", short(text, 60)),
            },
            Step::SendKeys { keys } => format!("Press {keys}"),
            Step::Key { key, dir } => match dir {
                KeyDir::Press => format!("Press {key}"),
                KeyDir::Down => format!("Hold {key} down"),
                KeyDir::Up => format!("Release {key}"),
            },
            Step::Open { target, args } => {
                if args.is_empty() {
                    format!("Open {}", short(target, 70))
                } else {
                    format!("Open {} {}", short(target, 50), short(args, 30))
                }
            }
            Step::RunCommand {
                command, visible, ..
            } => format!(
                "Run {}{}",
                short(command, 60),
                if *visible { "" } else { " (hidden)" }
            ),
            Step::Window { window, op } => format!("{}: {}", op.label(), window.describe()),
            Step::Mouse { action, pos } => {
                let what = match action {
                    MouseAction::Move => "Move the pointer".to_string(),
                    MouseAction::Click { button, count } => match count {
                        1 => format!("Click {}", button.label()),
                        2 => format!("Double-click {}", button.label()),
                        n => format!("Click {} {n} times", button.label()),
                    },
                    MouseAction::Down { button } => format!("Press {} button", button.label()),
                    MouseAction::Up { button } => format!("Release {} button", button.label()),
                    MouseAction::Drag { to, .. } => format!("Drag to {}", to.describe()),
                    MouseAction::Wheel { amount, horizontal } => format!(
                        "Scroll {} {} notch{}",
                        match (horizontal, *amount >= 0) {
                            (false, true) => "up",
                            (false, false) => "down",
                            (true, true) => "right",
                            (true, false) => "left",
                        },
                        amount.abs(),
                        if amount.abs() == 1 { "" } else { "es" }
                    ),
                };
                format!("{what} at {}", pos.describe())
            }
            Step::Wait { ms } => format!("Wait {}", format_ms(*ms)),
            Step::WaitWindow {
                window,
                state,
                timeout_ms,
            } => format!(
                "Wait until {} {} (up to {})",
                window.describe(),
                match state {
                    WindowState::Exists => "exists",
                    WindowState::Active => "is in front",
                    WindowState::Closed => "is closed",
                },
                format_ms(*timeout_ms)
            ),
            Step::WaitPixel {
                x,
                y,
                color,
                timeout_ms,
                ..
            } => format!(
                "Wait until pixel {x}, {y} is {color} (up to {})",
                format_ms(*timeout_ms)
            ),
            Step::WaitImage {
                path, timeout_ms, ..
            } => format!(
                "Wait for picture {} (up to {})",
                file_name(path),
                format_ms(*timeout_ms)
            ),
            Step::If { cond, not } => {
                format!("If {}{}", if *not { "NOT " } else { "" }, cond.describe())
            }
            Step::Else => "Else".into(),
            Step::End => "End".into(),
            Step::Repeat { count } => format!("Repeat {count} times"),
            Step::While { cond, not, .. } => {
                format!("While {}{}", if *not { "NOT " } else { "" }, cond.describe())
            }
            Step::Break => "Leave the loop".into(),
            Step::Clipboard { op } => match op {
                ClipOp::Get { var } => format!("Clipboard text into {{{var}}}"),
                ClipOp::Set { text } => format!("Set the clipboard to \"{}\"", short(text, 50)),
                ClipOp::Transform { transform } => match transform {
                    TextTransform::Upper => "Clipboard to UPPER CASE".into(),
                    TextTransform::Lower => "Clipboard to lower case".into(),
                    TextTransform::Title => "Clipboard to Title Case".into(),
                    TextTransform::Trim => "Trim spaces on the clipboard".into(),
                    TextTransform::Replace(a, b) => {
                        format!("Replace /{}/ with \"{}\" on the clipboard", short(a, 30), short(b, 20))
                    }
                },
                ClipOp::Clear => "Clear the clipboard".into(),
                ClipOp::CopySelection { var } => {
                    if var.is_empty() {
                        "Copy the selection".into()
                    } else {
                        format!("Copy the selection into {{{var}}}")
                    }
                }
            },
            Step::SetVar { name, value } => format!("Set {{{name}}} to \"{}\"", short(value, 50)),
            Step::Prompt { var, message, .. } => {
                format!("Ask \"{}\" into {{{var}}}", short(message, 50))
            }
            Step::Notify { title, .. } => format!("Show notification \"{}\"", short(title, 50)),
            Step::Message { title, .. } => format!("Show message \"{}\"", short(title, 50)),
            Step::PlaySound { sound } => match sound {
                Sound::Beep => "Beep".into(),
                Sound::Info => "Play the information sound".into(),
                Sound::Warning => "Play the warning sound".into(),
                Sound::Error => "Play the error sound".into(),
                Sound::File(p) => format!("Play {}", file_name(p)),
            },
            Step::Media { key } => key.label().to_string(),
            Step::System { action } => match action {
                SystemAction::LockPc => "Lock the PC".into(),
                SystemAction::DisplayOff => "Turn the screens off".into(),
            },
            Step::RunMacro { name } => format!("Run macro \"{name}\""),
            Step::Script { code } => {
                let lines = code.lines().count();
                format!("Script ({lines} line{})", if lines == 1 { "" } else { "s" })
            }
            Step::Comment { text } => format!("# {}", short(text, 70)),
        }
    }
}

pub fn format_ms(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

/// What starts a macro (besides the Run button and `--run`).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "on")]
pub enum Trigger {
    Hotkey { hotkey: Hotkey },
    AppStart { app: String },
    AppClose { app: String },
    AppFocus { app: String },
    /// At a clock time on chosen days. `days`: bit 0 = Monday … bit 6 = Sunday.
    Schedule { time: String, days: u8 },
    Every { minutes: u32 },
    Idle { seconds: u32 },
    UsbDrive,
    ClipboardChange,
    Login,
    NetworkConnect,
    FileCreated {
        folder: String,
        #[serde(default)]
        pattern: String,
    },
}

pub const ALL_DAYS: u8 = 0x7F;
pub const WEEKDAYS: u8 = 0x1F;

impl Trigger {
    pub fn describe(&self) -> String {
        match self {
            Trigger::Hotkey { hotkey } => hotkey.describe(),
            Trigger::AppStart { app } => format!("When {app} starts"),
            Trigger::AppClose { app } => format!("When {app} closes"),
            Trigger::AppFocus { app } => format!("When {app} comes to the front"),
            Trigger::Schedule { time, days } => format!("At {time} {}", describe_days(*days)),
            Trigger::Every { minutes } => {
                if *minutes == 1 {
                    "Every minute".into()
                } else {
                    format!("Every {minutes} minutes")
                }
            }
            Trigger::Idle { seconds } => {
                if seconds % 60 == 0 {
                    format!("After {} min without input", seconds / 60)
                } else {
                    format!("After {seconds} s without input")
                }
            }
            Trigger::UsbDrive => "When a USB drive is plugged in".into(),
            Trigger::ClipboardChange => "When the clipboard changes".into(),
            Trigger::Login => "When I sign in to Windows".into(),
            Trigger::NetworkConnect => "When the network connects".into(),
            Trigger::FileCreated { folder, pattern } => {
                if pattern.trim().is_empty() {
                    format!("When a file appears in {folder}")
                } else {
                    format!("When a file like {pattern} appears in {folder}")
                }
            }
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self {
            Trigger::Hotkey { .. } => "Hotkey",
            Trigger::AppStart { .. } => "App starts",
            Trigger::AppClose { .. } => "App closes",
            Trigger::AppFocus { .. } => "App in front",
            Trigger::Schedule { .. } => "Time of day",
            Trigger::Every { .. } => "Repeating",
            Trigger::Idle { .. } => "Idle",
            Trigger::UsbDrive => "USB drive",
            Trigger::ClipboardChange => "Clipboard",
            Trigger::Login => "Sign-in",
            Trigger::NetworkConnect => "Network",
            Trigger::FileCreated { .. } => "New file",
        }
    }
}

pub fn describe_days(days: u8) -> String {
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    match days & ALL_DAYS {
        ALL_DAYS => "every day".into(),
        WEEKDAYS => "on weekdays".into(),
        0x60 => "at weekends".into(),
        0 => "(no days chosen)".into(),
        d => format!(
            "on {}",
            (0..7)
                .filter(|i| d & (1 << i) != 0)
                .map(|i| NAMES[i])
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// What to do when a macro is started while it is still running.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Overlap {
    /// Ignore the new start.
    #[default]
    Ignore,
    /// Stop the running one and start again.
    Restart,
    /// Run both.
    Parallel,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Macro {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
    /// Where the hotkeys of this macro work.
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// Playback speed: 2.0 waits half as long.
    #[serde(default = "one_f")]
    pub speed: f32,
    /// How many times the whole macro runs.
    #[serde(default = "one")]
    pub repeat: u32,
    #[serde(default)]
    pub overlap: Overlap,
    /// False for macros imported from a file that start programs or run
    /// scripts, until the user confirms the first run.
    #[serde(default = "yes")]
    pub trusted: bool,
}

fn yes() -> bool {
    true
}

fn one_f() -> f32 {
    1.0
}

impl Macro {
    pub fn new(id: u64, name: &str) -> Macro {
        Macro {
            id,
            name: name.to_string(),
            folder: String::new(),
            enabled: true,
            notes: String::new(),
            triggers: Vec::new(),
            scope: Scope::default(),
            steps: Vec::new(),
            speed: 1.0,
            repeat: 1,
            overlap: Overlap::Ignore,
            trusted: true,
        }
    }

    pub fn hotkeys(&self) -> impl Iterator<Item = &Hotkey> {
        self.triggers.iter().filter_map(|t| match t {
            Trigger::Hotkey { hotkey } => Some(hotkey),
            _ => None,
        })
    }

    /// The commands, programs and scripts this macro would start.
    pub fn sensitive_summary(&self) -> Vec<String> {
        self.steps
            .iter()
            .filter(|s| s.is_sensitive())
            .map(|s| match s {
                Step::RunCommand { command, .. } => format!("Run: {command}"),
                Step::Open { target, args } => format!("Open: {target} {args}").trim().to_string(),
                Step::Script { code } => {
                    let lines: Vec<&str> = code.lines().filter(|l| !l.trim().is_empty()).collect();
                    let first: String = lines.first().unwrap_or(&"").chars().take(80).collect();
                    match lines.len() {
                        0 | 1 => format!("Script: {first}"),
                        n => format!("Script ({n} lines): {first}"),
                    }
                }
                other => other.summary(),
            })
            .collect()
    }

    pub fn needs_confirmation(&self) -> bool {
        !self.trusted && self.steps.iter().any(|s| s.is_sensitive())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExpandWhen {
    /// As soon as the last character of the abbreviation is typed.
    #[default]
    Immediately,
    /// After a space, Enter, Tab or punctuation; that character is kept.
    WordEnd,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Snippet {
    pub id: u64,
    /// What you type, e.g. `;addr`.
    pub abbr: String,
    /// What it becomes; may contain placeholders like `{date}` or `{cursor}`.
    pub text: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub when: ExpandWhen,
    /// `;addr` -> text, `;Addr` -> Text, `;ADDR` -> TEXT.
    #[serde(default = "yes")]
    pub match_case: bool,
    /// Also expand when the abbreviation follows other letters.
    #[serde(default)]
    pub inside_words: bool,
    #[serde(default)]
    pub method: TypeMethod,
    #[serde(default)]
    pub scope: Scope,
}

impl Snippet {
    /// The name in the log: its label, or the abbreviation. Never its text.
    pub fn log_name(&self) -> String {
        if self.label.trim().is_empty() {
            self.abbr.clone()
        } else {
            format!("{} ({})", self.label.trim(), self.abbr)
        }
    }

    pub fn new(id: u64, abbr: &str, text: &str) -> Snippet {
        Snippet {
            id,
            abbr: abbr.to_string(),
            text: text.to_string(),
            label: String::new(),
            folder: String::new(),
            enabled: true,
            when: ExpandWhen::Immediately,
            match_case: true,
            inside_words: false,
            method: TypeMethod::Type,
            scope: Scope::default(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "to", content = "keys")]
pub enum RemapTo {
    /// Another key (held as long as the original is held).
    Key(Key),
    /// A shortcut pressed once, such as `Ctrl+Shift+T`.
    Shortcut(String),
    /// Nothing: the key is switched off.
    Disabled,
}

/// What a remap starts from: one key ("CapsLock"), or a key pressed
/// together with modifiers ("Win+Shift+F23", which is what the Copilot key
/// sends). Saved as text, so files with a single key name still load.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RemapFrom {
    pub mods: u8,
    pub key: Key,
}

impl RemapFrom {
    /// The Copilot key: Windows receives it as Win+Shift+F23.
    pub const COPILOT: RemapFrom = RemapFrom {
        mods: MOD_WIN | MOD_SHIFT,
        key: Key::Vk(0x86),
    };

    pub const fn key(key: Key) -> RemapFrom {
        RemapFrom { mods: 0, key }
    }

    pub fn is_copilot(self) -> bool {
        self == RemapFrom::COPILOT
    }

    /// Whether this is a shortcut (modifiers + key) rather than one key.
    pub fn is_shortcut(self) -> bool {
        self.mods != 0
    }

    /// The text saved in files and shown in the key field: "Win+Shift+F23", "CapsLock".
    pub fn text(self) -> String {
        format_chord(&Chord::new(self.mods, self.key))
    }

    /// The name shown to people: "Copilot key" for Win+Shift+F23.
    pub fn describe(self) -> String {
        if self.is_copilot() {
            "Copilot key".into()
        } else {
            self.text()
        }
    }

    /// Parses "CapsLock", "Win+Shift+F23", "Ctrl+MouseX1" or "Copilot key".
    pub fn parse(text: &str) -> Result<RemapFrom, String> {
        let squeezed: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        if squeezed == "copilot" || squeezed == "copilotkey" {
            return Ok(RemapFrom::COPILOT);
        }
        let c = parse_chord(text)?;
        if c.prefix.is_some() {
            return Err("A remap starts from one key or a shortcut such as Win+Shift+F23, not from two keys joined with &.".into());
        }
        if c.key.is_wheel() {
            return Err("The mouse wheel cannot be remapped.".into());
        }
        if c.mods != 0 && c.key.modifier() != 0 {
            return Err("A shortcut to remap needs a key that is not Ctrl, Alt, Shift or Win, such as Win+Shift+F23.".into());
        }
        Ok(RemapFrom { mods: c.mods, key: c.key })
    }
}

impl From<Key> for RemapFrom {
    fn from(key: Key) -> RemapFrom {
        RemapFrom::key(key)
    }
}

impl fmt::Display for RemapFrom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.describe())
    }
}

impl Serialize for RemapFrom {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for RemapFrom {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        RemapFrom::parse(&s).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Remap {
    pub id: u64,
    pub from: RemapFrom,
    pub to: RemapTo,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub note: String,
}

impl Remap {
    /// The name in the log: the remap's own keys, "Copilot key → LCtrl".
    pub fn log_name(&self) -> String {
        format!("{} → {}", self.from.describe(), self.describe_to())
    }

    pub fn describe_to(&self) -> String {
        match &self.to {
            RemapTo::Key(k) => k.to_string(),
            RemapTo::Shortcut(s) => s.clone(),
            RemapTo::Disabled => "(switched off)".into(),
        }
    }
}

/// A named set of folders that are switched on together ("Work", "Games").
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// `None`: every folder. Otherwise only these folders ("" is the main folder).
    #[serde(default)]
    pub folders: Option<Vec<String>>,
}

impl Profile {
    pub fn includes(&self, folder: &str) -> bool {
        match &self.folders {
            None => true,
            Some(list) => list.iter().any(|f| f.trim().eq_ignore_ascii_case(folder.trim())),
        }
    }
}

/// Everything the user has made.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub macros: Vec<Macro>,
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    #[serde(default)]
    pub remaps: Vec<Remap>,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<Profile>,
    #[serde(default = "default_profile_name")]
    pub active_profile: String,
    #[serde(default = "first_id")]
    pub next_id: u64,
}

fn first_id() -> u64 {
    1
}

pub fn default_profile_name() -> String {
    "Everything".into()
}

fn default_profiles() -> Vec<Profile> {
    vec![Profile {
        name: default_profile_name(),
        folders: None,
    }]
}

impl Default for Library {
    fn default() -> Self {
        Library {
            macros: Vec::new(),
            snippets: Vec::new(),
            remaps: Vec::new(),
            profiles: default_profiles(),
            active_profile: default_profile_name(),
            next_id: 1,
        }
    }
}

impl Library {
    pub fn new_id(&mut self) -> u64 {
        let used = self
            .macros
            .iter()
            .map(|m| m.id)
            .chain(self.snippets.iter().map(|s| s.id))
            .chain(self.remaps.iter().map(|r| r.id))
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(used + 1);
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn profile(&self) -> Profile {
        self.profiles
            .iter()
            .find(|p| p.name == self.active_profile)
            .cloned()
            .unwrap_or(Profile {
                name: default_profile_name(),
                folders: None,
            })
    }

    /// Whether an item in `folder` is switched on by the active profile.
    pub fn folder_active(&self, folder: &str) -> bool {
        self.profile().includes(folder)
    }

    pub fn macro_by_name(&self, name: &str) -> Option<&Macro> {
        let n = name.trim();
        self.macros
            .iter()
            .find(|m| m.name == n)
            .or_else(|| self.macros.iter().find(|m| m.name.eq_ignore_ascii_case(n)))
    }

    pub fn macro_by_id(&self, id: u64) -> Option<&Macro> {
        self.macros.iter().find(|m| m.id == id)
    }

    /// The macro and every macro it runs ("Run another macro" steps,
    /// followed through the whole chain), each once.
    pub fn macro_and_callees<'a>(&'a self, m: &'a Macro) -> Vec<&'a Macro> {
        let mut out: Vec<&Macro> = vec![m];
        let mut i = 0;
        while i < out.len() {
            let names: Vec<&str> = out[i]
                .steps
                .iter()
                .filter_map(|s| match s {
                    Step::RunMacro { name } => Some(name.as_str()),
                    _ => None,
                })
                .collect();
            for n in names {
                if let Some(c) = self.macro_by_name(n) {
                    if !out.iter().any(|x| std::ptr::eq(*x, c)) {
                        out.push(c);
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// The imported, not yet confirmed macros that running `m` would start
    /// commands, programs or scripts from: `m` itself and any macro it runs.
    pub fn needing_confirmation<'a>(&'a self, m: &'a Macro) -> Vec<&'a Macro> {
        self.macro_and_callees(m)
            .into_iter()
            .filter(|x| x.needs_confirmation())
            .collect()
    }

    /// What running `m` would start, for the confirmation question; steps
    /// from other macros it runs are named after their macro.
    pub fn confirmation_summary(&self, m: &Macro) -> Vec<String> {
        let mut lines = Vec::new();
        for x in self.needing_confirmation(m) {
            for line in x.sensitive_summary() {
                if x.id == m.id {
                    lines.push(line);
                } else {
                    lines.push(format!("{line}  (in \"{}\")", x.name));
                }
            }
        }
        lines
    }

    /// Every folder name in use, sorted, the main folder ("") first.
    pub fn folders(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .macros
            .iter()
            .map(|m| m.folder.trim().to_string())
            .chain(self.snippets.iter().map(|s| s.folder.trim().to_string()))
            .collect();
        v.push(String::new());
        v.sort_by_key(|f| f.to_lowercase());
        v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        v
    }

    /// Macros that are on and in an active folder.
    pub fn active_macros(&self) -> impl Iterator<Item = &Macro> {
        let profile = self.profile();
        self.macros
            .iter()
            .filter(move |m| m.enabled && profile.includes(&m.folder))
    }

    pub fn active_snippets(&self) -> impl Iterator<Item = &Snippet> {
        let profile = self.profile();
        self.snippets
            .iter()
            .filter(move |s| s.enabled && profile.includes(&s.folder) && !s.abbr.is_empty())
    }

    pub fn active_remaps(&self) -> impl Iterator<Item = &Remap> {
        self.remaps.iter().filter(|r| r.enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_and_app_matching() {
        let word = AppInfo::new("WINWORD.EXE", "Report - Word");
        assert!(app_matches("winword.exe", &word));
        assert!(app_matches("winword", &word));
        assert!(app_matches("title:report", &word));
        assert!(app_matches("title:/^rep.*word$/", &word));
        assert!(!app_matches("notepad.exe", &word));
        assert!(!app_matches("title:", &word));
        assert!(!app_matches("", &word));
        assert!(Scope::everywhere().allows(&word));
        assert!(Scope::only(&["winword.exe"]).allows(&word));
        assert!(!Scope::only(&["notepad.exe"]).allows(&word));
        let not = Scope {
            mode: ScopeMode::NotIn,
            apps: vec!["winword.exe".into()],
        };
        assert!(!not.allows(&word));
        assert!(Scope::only(&["a"]).specificity() > not.specificity());
    }

    #[test]
    fn compares() {
        assert!(Compare::Equals.test("10", "10.0"));
        assert!(Compare::Equals.test("Hello", "hello"));
        assert!(Compare::Greater.test("10", "9"));
        assert!(!Compare::Greater.test("9", "10"));
        assert!(Compare::Less.test("2,5", "3"));
        assert!(Compare::Contains.test("Invoice 42", "invoice"));
        assert!(Compare::StartsWith.test("Invoice 42", "inv"));
        assert!(Compare::Matches.test("A-123", r"^[A-Z]-\d+$"));
        assert!(!Compare::Matches.test("A-123", r"(unclosed"));
        assert!(Compare::IsEmpty.test("  ", ""));
        assert!(Compare::NotEquals.test("a", "b"));
    }

    #[test]
    fn step_serde_round_trip_and_summaries() {
        let steps = vec![
            Step::TypeText {
                text: "Hello\nworld".into(),
                method: TypeMethod::Type,
            },
            Step::SendKeys {
                keys: "Ctrl+C".into(),
            },
            Step::Mouse {
                action: MouseAction::Click {
                    button: MouseButton::Left,
                    count: 2,
                },
                pos: MousePos::Window { x: 10, y: 20 },
            },
            Step::If {
                cond: Condition::Clipboard {
                    compare: Compare::Contains,
                    value: "x".into(),
                },
                not: true,
            },
            Step::Window {
                window: WindowMatch::Program("notepad.exe".into()),
                op: WindowOp::Snap { to: Snap::Left },
            },
            Step::Clipboard {
                op: ClipOp::Transform {
                    transform: TextTransform::Replace("a".into(), "b".into()),
                },
            },
            Step::PlaySound {
                sound: Sound::File("C:\\x.wav".into()),
            },
            Step::End,
        ];
        let json = serde_json::to_string(&steps).unwrap();
        let back: Vec<Step> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, steps);
        for s in &steps {
            assert!(!s.summary().is_empty());
        }
        assert!(steps[0].summary().contains('⏎'));
        assert_eq!(steps[2].summary(), "Double-click left at 10, 20 in the window");
    }

    #[test]
    fn library_ids_profiles_and_folders() {
        let mut lib = Library::default();
        let a = lib.new_id();
        let b = lib.new_id();
        assert!(b > a);
        let mut m = Macro::new(a, "One");
        m.folder = "Work".into();
        lib.macros.push(m);
        lib.macros.push(Macro::new(b, "Two"));
        let sid = lib.new_id();
        lib.snippets.push(Snippet::new(sid, ";x", "x"));
        assert_eq!(lib.folders(), vec!["".to_string(), "Work".to_string()]);
        assert_eq!(lib.active_macros().count(), 2);
        lib.profiles.push(Profile {
            name: "Home".into(),
            folders: Some(vec!["".into()]),
        });
        lib.active_profile = "Home".into();
        assert_eq!(lib.active_macros().count(), 1);
        assert!(lib.macro_by_name("one").is_some());
        // Ids keep growing even when an item was added with a high id.
        lib.remaps.push(Remap {
            id: 99,
            from: Key::Vk(0x14).into(),
            to: RemapTo::Disabled,
            enabled: true,
            scope: Scope::default(),
            note: String::new(),
        });
        assert_eq!(lib.new_id(), 100);
    }

    #[test]
    fn confirmation_for_untrusted_sensitive_macros() {
        let mut m = Macro::new(1, "x");
        m.trusted = false;
        m.steps.push(Step::Wait { ms: 5 });
        assert!(!m.needs_confirmation());
        m.steps.push(Step::RunCommand {
            command: "echo hi".into(),
            visible: false,
            wait: true,
            output_var: String::new(),
        });
        assert!(m.needs_confirmation());
        assert_eq!(m.sensitive_summary(), vec!["Run: echo hi".to_string()]);
        m.trusted = true;
        assert!(!m.needs_confirmation());
    }

    #[test]
    fn trigger_descriptions() {
        assert_eq!(
            Trigger::Schedule {
                time: "09:00".into(),
                days: WEEKDAYS
            }
            .describe(),
            "At 09:00 on weekdays"
        );
        assert_eq!(describe_days(0b101), "on Mon, Wed");
        assert_eq!(
            Trigger::Idle { seconds: 300 }.describe(),
            "After 5 min without input"
        );
        assert_eq!(format_ms(1500), "1.5 s");
        assert_eq!(format_ms(250), "250 ms");
    }

    #[test]
    fn remap_files_from_1_0_still_load() {
        // A library saved by MacroForge 1.0: "from" is one key name.
        let old = r#"{"remaps":[
            {"id":3,"from":"CapsLock","to":{"to":"key","keys":"Escape"},"enabled":true},
            {"id":4,"from":"MouseX1","to":{"to":"shortcut","keys":"Ctrl+C"}},
            {"id":5,"from":"Insert","to":{"to":"disabled"},"note":"x"},
            {"id":6,"from":"LShift","to":{"to":"key","keys":"Plus"}},
            {"id":7,"from":"Plus","to":{"to":"key","keys":"VK86"}}
        ],"next_id":8}"#;
        let lib: Library = serde_json::from_str(old).unwrap();
        assert_eq!(lib.remaps.len(), 5);
        assert_eq!(lib.remaps[0].from, RemapFrom::key(Key::Vk(0x14)));
        assert_eq!(lib.remaps[1].from, RemapFrom::key(Key::MouseX1));
        assert_eq!(lib.remaps[3].from, RemapFrom::key(Key::Vk(0xA0)));
        assert_eq!(lib.remaps[4].from, RemapFrom::key(Key::Vk(0xBB)));
        assert!(lib.remaps.iter().all(|r| !r.from.is_shortcut()));
        // Saved again, a single key is written exactly as before.
        let text = serde_json::to_string(&lib.remaps[0]).unwrap();
        assert!(text.contains(r#""from":"CapsLock""#), "{text}");
        let back: Library = serde_json::from_str(&serde_json::to_string(&lib).unwrap()).unwrap();
        assert_eq!(back, lib);
    }

    #[test]
    fn shortcut_sources_and_the_copilot_key() {
        let c = RemapFrom::parse("Win+Shift+F23").unwrap();
        assert!(c.is_copilot() && c.is_shortcut());
        assert_eq!(RemapFrom::parse("shift + win + f23").unwrap(), c);
        assert_eq!(RemapFrom::parse("Copilot key").unwrap(), c);
        assert_eq!(c.describe(), "Copilot key");
        assert_eq!(c.to_string(), "Copilot key");
        let r = Remap {
            id: 1,
            from: c,
            to: RemapTo::Key(Key::Vk(0xA2)),
            enabled: true,
            scope: Scope::default(),
            note: String::new(),
        };
        let text = serde_json::to_string(&r).unwrap();
        assert!(text.contains(r#""from":"Shift+Win+F23""#), "{text}");
        assert_eq!(serde_json::from_str::<Remap>(&text).unwrap(), r);
        assert_eq!(
            RemapFrom::parse("Ctrl+Alt+J").unwrap(),
            RemapFrom { mods: crate::keys::MOD_CTRL | crate::keys::MOD_ALT, key: Key::Vk(0x4A) }
        );
        // Not allowed as a source.
        assert!(RemapFrom::parse("CapsLock & J").is_err());
        assert!(RemapFrom::parse("Ctrl+LShift").is_err());
        assert!(RemapFrom::parse("WheelUp").is_err());
        assert!(RemapFrom::parse("Nope").is_err());
        assert!(serde_json::from_str::<Remap>(r#"{"id":1,"from":"Nope","to":{"to":"disabled"}}"#).is_err());
    }
}
