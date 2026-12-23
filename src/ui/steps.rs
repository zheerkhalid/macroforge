//! The catalogue of steps and the editor for one step.

use super::common::{field_label, line_edit, note, window_match, CaptureTarget};
use super::theme::{pal, Icon, Palette};
use super::widgets;
use crate::keys::{key_name, parse_key, Key};
use crate::model::*;
use eframe::egui::{self, Color32, RichText, Ui};

pub struct Kind {
    pub label: &'static str,
    pub make: fn() -> Vec<Step>,
}

pub struct Group {
    pub title: &'static str,
    pub icon: Icon,
    pub kinds: &'static [Kind],
}

fn s(step: Step) -> Vec<Step> {
    vec![step]
}

pub const GROUPS: &[Group] = &[
    Group {
        title: "Keyboard and text",
        icon: Icon::KEYBOARD,
        kinds: &[
            Kind { label: "Type text", make: || s(Step::TypeText { text: String::new(), method: TypeMethod::Type }) },
            Kind { label: "Paste text", make: || s(Step::TypeText { text: String::new(), method: TypeMethod::Paste }) },
            Kind { label: "Press keys", make: || s(Step::SendKeys { keys: String::new() }) },
            Kind { label: "Hold or release a key", make: || s(Step::Key { key: Key::Vk(0x10), dir: KeyDir::Down }) },
        ],
    },
    Group {
        title: "Mouse",
        icon: Icon::MOUSE,
        kinds: &[
            Kind {
                label: "Click",
                make: || s(Step::Mouse { action: MouseAction::Click { button: MouseButton::Left, count: 1 }, pos: MousePos::Current }),
            },
            Kind { label: "Move the pointer", make: || s(Step::Mouse { action: MouseAction::Move, pos: MousePos::Window { x: 100, y: 100 } }) },
            Kind {
                label: "Drag",
                make: || {
                    s(Step::Mouse {
                        action: MouseAction::Drag { button: MouseButton::Left, to: MousePos::Offset { dx: 200, dy: 0 } },
                        pos: MousePos::Current,
                    })
                },
            },
            Kind { label: "Scroll", make: || s(Step::Mouse { action: MouseAction::Wheel { amount: -3, horizontal: false }, pos: MousePos::Current }) },
            Kind {
                label: "Click on a picture",
                make: || {
                    s(Step::Mouse {
                        action: MouseAction::Click { button: MouseButton::Left, count: 1 },
                        pos: MousePos::Image { path: String::new(), tolerance: 24, dx: 0, dy: 0 },
                    })
                },
            },
        ],
    },
    Group {
        title: "Windows and programs",
        icon: Icon::WINDOW,
        kinds: &[
            Kind { label: "Open a program, file or web page", make: || s(Step::Open { target: String::new(), args: String::new() }) },
            Kind {
                label: "Run a command",
                make: || s(Step::RunCommand { command: String::new(), visible: false, wait: true, output_var: String::new() }),
            },
            Kind { label: "Window: bring to front", make: || s(Step::Window { window: WindowMatch::Title(String::new()), op: WindowOp::Activate }) },
            Kind { label: "Window: snap, move or resize", make: || s(Step::Window { window: WindowMatch::Active, op: WindowOp::Snap { to: Snap::Left } }) },
            Kind { label: "Window: minimise, maximise, close", make: || s(Step::Window { window: WindowMatch::Active, op: WindowOp::Minimize }) },
            Kind { label: "Window: always on top", make: || s(Step::Window { window: WindowMatch::Active, op: WindowOp::AlwaysOnTop { set: Toggle::Toggle } }) },
        ],
    },
    Group {
        title: "Waiting",
        icon: Icon::CLOCK,
        kinds: &[
            Kind { label: "Wait", make: || s(Step::Wait { ms: 500 }) },
            Kind {
                label: "Wait for a window",
                make: || s(Step::WaitWindow { window: WindowMatch::Title(String::new()), state: WindowState::Active, timeout_ms: 10_000 }),
            },
            Kind {
                label: "Wait for a colour",
                make: || s(Step::WaitPixel { x: 0, y: 0, color: "#FFFFFF".into(), tolerance: 24, timeout_ms: 10_000 }),
            },
            Kind { label: "Wait for a picture", make: || s(Step::WaitImage { path: String::new(), tolerance: 24, timeout_ms: 10_000 }) },
        ],
    },
    Group {
        title: "Decisions and loops",
        icon: Icon::BOLT,
        kinds: &[
            Kind {
                label: "If … End",
                make: || vec![Step::If { cond: Condition::WindowActive { window: WindowMatch::Program(String::new()) }, not: false }, Step::End],
            },
            Kind {
                label: "If … Else … End",
                make: || {
                    vec![
                        Step::If { cond: Condition::Clipboard { compare: Compare::Contains, value: String::new() }, not: false },
                        Step::Else,
                        Step::End,
                    ]
                },
            },
            Kind { label: "Repeat … End", make: || vec![Step::Repeat { count: 3 }, Step::End] },
            Kind {
                label: "While … End",
                make: || vec![Step::While { cond: Condition::WindowExists { window: WindowMatch::Title(String::new()) }, not: false, max: 1000 }, Step::End],
            },
            Kind { label: "Leave the loop", make: || s(Step::Break) },
            Kind { label: "Run another macro", make: || s(Step::RunMacro { name: String::new() }) },
        ],
    },
    Group {
        title: "Clipboard and variables",
        icon: Icon::COPY,
        kinds: &[
            Kind { label: "Copy the selection", make: || s(Step::Clipboard { op: ClipOp::CopySelection { var: "selection".into() } }) },
            Kind { label: "Clipboard into a variable", make: || s(Step::Clipboard { op: ClipOp::Get { var: "clip".into() } }) },
            Kind { label: "Set the clipboard", make: || s(Step::Clipboard { op: ClipOp::Set { text: String::new() } }) },
            Kind { label: "Change the clipboard text", make: || s(Step::Clipboard { op: ClipOp::Transform { transform: TextTransform::Trim } }) },
            Kind { label: "Set a variable", make: || s(Step::SetVar { name: "name".into(), value: String::new() }) },
            Kind { label: "Ask for a value", make: || s(Step::Prompt { var: "answer".into(), message: "Type a value".into(), default: String::new() }) },
        ],
    },
    Group {
        title: "Feedback and system",
        icon: Icon::INFO,
        kinds: &[
            Kind { label: "Show a notification", make: || s(Step::Notify { title: "MacroForge".into(), text: String::new() }) },
            Kind { label: "Show a message", make: || s(Step::Message { title: "MacroForge".into(), text: String::new() }) },
            Kind { label: "Play a sound", make: || s(Step::PlaySound { sound: Sound::Beep }) },
            Kind { label: "Media or volume key", make: || s(Step::Media { key: MediaKey::PlayPause }) },
            Kind { label: "Lock the PC", make: || s(Step::System { action: SystemAction::LockPc }) },
            Kind { label: "Turn the screens off", make: || s(Step::System { action: SystemAction::DisplayOff }) },
        ],
    },
    Group {
        title: "Script and notes",
        icon: Icon::CODE,
        kinds: &[
            Kind {
                label: "Script",
                make: || s(Step::Script { code: "// The same actions as the steps, as functions.\nlet text = clipboard();\ntype_text(text.to_upper());".into() }),
            },
            Kind { label: "Comment", make: || s(Step::Comment { text: String::new() }) },
        ],
    },
];

pub fn icon(step: &Step) -> Icon {
    match step {
        Step::TypeText { .. } => Icon::TEXT,
        Step::SendKeys { .. } | Step::Key { .. } => Icon::KEYBOARD,
        Step::Mouse { .. } => Icon::MOUSE,
        Step::Open { .. } | Step::RunCommand { .. } => Icon::OPEN_WINDOW,
        Step::Window { .. } => Icon::WINDOW,
        Step::Wait { .. } | Step::WaitWindow { .. } | Step::WaitPixel { .. } | Step::WaitImage { .. } => Icon::CLOCK,
        Step::If { .. } | Step::Else | Step::End | Step::Repeat { .. } | Step::While { .. } | Step::Break => Icon::BOLT,
        Step::RunMacro { .. } => Icon::PLAY,
        Step::Clipboard { .. } | Step::SetVar { .. } | Step::Prompt { .. } => Icon::COPY,
        Step::Notify { .. } | Step::Message { .. } => Icon::INFO,
        Step::PlaySound { .. } | Step::Media { .. } => Icon::VOLUME,
        Step::System { .. } => Icon::POWER,
        Step::Script { .. } => Icon::CODE,
        Step::Comment { .. } => Icon::EDIT,
    }
}

pub fn color(step: &Step, p: &Palette) -> Color32 {
    match step {
        Step::If { .. } | Step::Else | Step::End | Step::Repeat { .. } | Step::While { .. } | Step::Break => p.info,
        Step::RunCommand { .. } | Step::Open { .. } | Step::Script { .. } => p.warn,
        Step::Comment { .. } => p.faint,
        _ => p.accent,
    }
}

/// What the step editor asks of the page.
pub enum Request {
    None,
    Capture(CaptureTarget),
}

pub struct EditCtx<'a> {
    pub macro_id: u64,
    pub index: usize,
    pub macro_names: &'a [String],
}

fn num<T: egui::emath::Numeric>(ui: &mut Ui, v: &mut T, range: std::ops::RangeInclusive<T>, suffix: &str) -> bool {
    ui.add(egui::DragValue::new(v).range(range).suffix(suffix.to_string())).changed()
}

fn ms_field(ui: &mut Ui, label: &str, ms: &mut u64) -> bool {
    ui.horizontal(|ui| {
        field_label(ui, label);
        let mut secs = *ms as f64 / 1000.0;
        let r = ui.add(egui::DragValue::new(&mut secs).range(0.0..=86_400.0).speed(0.05).max_decimals(3).suffix(" s"));
        if r.changed() {
            *ms = (secs * 1000.0).round() as u64;
        }
        r.changed()
    })
    .inner
}

fn text_area(ui: &mut Ui, id: impl std::hash::Hash, text: &mut String, rows: usize, code: bool) -> bool {
    let mut e = egui::TextEdit::multiline(text).id_salt(id).desired_width(f32::INFINITY).desired_rows(rows);
    if code {
        e = e.code_editor();
    }
    ui.add(e).changed()
}

/// Shows text with right-to-left letters the way Windows draws it (the box above cannot).
fn rtl_preview(ui: &mut Ui, text: &str) {
    if super::bidi::needs_native(text) {
        let p = pal(ui);
        field_label(ui, "Shown as");
        for line in text.lines().take(6) {
            super::common::text_label(ui, line, 14.0, false, p.text);
        }
    }
}

fn insert_menu(ui: &mut Ui, id: impl std::hash::Hash, text: &mut String) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(200.0)
        .selected_text("Insert a placeholder")
        .show_ui(ui, |ui| {
            for (label, token) in crate::template::INSERTABLE {
                if ui.selectable_label(false, *label).clicked() {
                    text.push_str(token);
                    changed = true;
                }
            }
        });
    changed
}

fn button_combo(ui: &mut Ui, id: impl std::hash::Hash, b: &mut MouseButton) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).width(110.0).selected_text(b.label()).show_ui(ui, |ui| {
        for x in [MouseButton::Left, MouseButton::Right, MouseButton::Middle, MouseButton::X1, MouseButton::X2] {
            changed |= ui.selectable_value(b, x, x.label()).changed();
        }
    });
    changed
}

pub fn pos_editor(ui: &mut Ui, id: &str, pos: &mut MousePos) -> bool {
    let mut changed = false;
    let labels = ["Where the pointer is", "Screen position", "Position in the window", "Offset from the pointer", "On a picture"];
    let cur = match pos {
        MousePos::Current => 0,
        MousePos::Screen { .. } => 1,
        MousePos::Window { .. } => 2,
        MousePos::Offset { .. } => 3,
        MousePos::Image { .. } => 4,
    };
    let mut sel = cur;
    egui::ComboBox::from_id_salt(("pos", id)).width(210.0).selected_text(labels[cur]).show_ui(ui, |ui| {
        for (i, l) in labels.iter().enumerate() {
            ui.selectable_value(&mut sel, i, *l);
        }
    });
    if sel != cur {
        *pos = match sel {
            0 => MousePos::Current,
            1 => MousePos::Screen { x: 0, y: 0 },
            2 => MousePos::Window { x: 0, y: 0 },
            3 => MousePos::Offset { dx: 0, dy: 0 },
            _ => MousePos::Image { path: String::new(), tolerance: 24, dx: 0, dy: 0 },
        };
        changed = true;
    }
    match pos {
        MousePos::Current => {}
        MousePos::Screen { x, y } | MousePos::Window { x, y } => {
            ui.horizontal(|ui| {
                field_label(ui, "x");
                changed |= num(ui, x, -20000..=20000, " px");
                field_label(ui, "y");
                changed |= num(ui, y, -20000..=20000, " px");
            });
        }
        MousePos::Offset { dx, dy } => {
            ui.horizontal(|ui| {
                field_label(ui, "right");
                changed |= num(ui, dx, -20000..=20000, " px");
                field_label(ui, "down");
                changed |= num(ui, dy, -20000..=20000, " px");
            });
        }
        MousePos::Image { path, tolerance, dx, dy } => {
            changed |= image_path(ui, ("img", id), path);
            ui.horizontal(|ui| {
                field_label(ui, "Tolerance");
                changed |= num(ui, tolerance, 0..=255, "");
                field_label(ui, "then move");
                changed |= num(ui, dx, -2000..=2000, " px right");
                changed |= num(ui, dy, -2000..=2000, " px down");
            });
        }
    }
    changed
}

fn image_path(ui: &mut Ui, id: impl std::hash::Hash + Copy, path: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        changed |= ui
            .add(egui::TextEdit::singleline(path).id_salt(id).desired_width(ui.available_width() - 110.0).hint_text("A PNG of the button or icon"))
            .changed();
        if widgets::small_button(ui, "Choose…").clicked() {
            if let Some(f) = rfd::FileDialog::new().add_filter("Pictures", &["png", "bmp"]).pick_file() {
                *path = f.display().to_string();
                changed = true;
            }
        }
    });
    changed
}

pub fn cond_editor(ui: &mut Ui, id: &str, cond: &mut Condition, not: Option<&mut bool>) -> bool {
    let mut changed = false;
    let labels = ["A window exists", "A window is in front", "The clipboard", "A variable", "A pixel has a colour", "A picture is on screen", "A file exists"];
    let cur = match cond {
        Condition::WindowExists { .. } => 0,
        Condition::WindowActive { .. } => 1,
        Condition::Clipboard { .. } => 2,
        Condition::Variable { .. } => 3,
        Condition::PixelIs { .. } => 4,
        Condition::ImageOnScreen { .. } => 5,
        Condition::FileExists { .. } => 6,
    };
    let mut sel = cur;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(("cond", id)).width(200.0).selected_text(labels[cur]).show_ui(ui, |ui| {
            for (i, l) in labels.iter().enumerate() {
                ui.selectable_value(&mut sel, i, *l);
            }
        });
        if let Some(not) = not {
            changed |= widgets::checkbox(ui, not, "Not (the opposite)").changed();
        }
    });
    if sel != cur {
        *cond = match sel {
            0 => Condition::WindowExists { window: WindowMatch::Title(String::new()) },
            1 => Condition::WindowActive { window: WindowMatch::Program(String::new()) },
            2 => Condition::Clipboard { compare: Compare::Contains, value: String::new() },
            3 => Condition::Variable { name: "name".into(), compare: Compare::Equals, value: String::new() },
            4 => Condition::PixelIs { x: 0, y: 0, color: "#FFFFFF".into(), tolerance: 24 },
            5 => Condition::ImageOnScreen { path: String::new(), tolerance: 24 },
            _ => Condition::FileExists { path: String::new() },
        };
        changed = true;
    }
    let compare_ui = |ui: &mut Ui, c: &mut Compare, value: &mut String| -> bool {
        let mut ch = false;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt(("cmp", id)).width(140.0).selected_text(c.label()).show_ui(ui, |ui| {
                for x in Compare::ALL {
                    ch |= ui.selectable_value(c, x, x.label()).changed();
                }
            });
            if *c != Compare::IsEmpty {
                ch |= line_edit(ui, ("cmpv", id), value, ui.available_width().min(300.0), "value");
            }
        });
        ch
    };
    match cond {
        Condition::WindowExists { window } | Condition::WindowActive { window } => changed |= window_match(ui, id, window),
        Condition::Clipboard { compare, value } => changed |= compare_ui(ui, compare, value),
        Condition::Variable { name, compare, value } => {
            ui.horizontal(|ui| {
                field_label(ui, "Variable");
                changed |= ui.add(egui::TextEdit::singleline(name).id_salt(("cv", id)).desired_width(140.0)).changed();
            });
            changed |= compare_ui(ui, compare, value);
        }
        Condition::PixelIs { x, y, color, tolerance } => {
            ui.horizontal(|ui| {
                field_label(ui, "x");
                changed |= num(ui, x, -20000..=20000, "");
                field_label(ui, "y");
                changed |= num(ui, y, -20000..=20000, "");
                changed |= color_field(ui, ("pc", id), color);
                field_label(ui, "tolerance");
                changed |= num(ui, tolerance, 0..=255, "");
            });
        }
        Condition::ImageOnScreen { path, tolerance } => {
            changed |= image_path(ui, ("ci", id), path);
            ui.horizontal(|ui| {
                field_label(ui, "Tolerance");
                changed |= num(ui, tolerance, 0..=255, "");
            });
        }
        Condition::FileExists { path } => {
            changed |= ui.add(egui::TextEdit::singleline(path).id_salt(("cf", id)).desired_width(f32::INFINITY).hint_text("C:\\path\\file.txt")).changed();
        }
    }
    changed
}

fn color_field(ui: &mut Ui, id: impl std::hash::Hash, color: &mut String) -> bool {
    let changed = ui.add(egui::TextEdit::singleline(color).id_salt(id).desired_width(80.0).hint_text("#RRGGBB")).changed();
    if let Some(c) = crate::backend::parse_color(color) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 4, Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    }
    changed
}

/// The editor for one step. Returns whether it changed, and a request for the page.
pub fn editor(ui: &mut Ui, step: &mut Step, cx: &EditCtx) -> (bool, Request) {
    let p = pal(ui);
    let id = format!("{}-{}", cx.macro_id, cx.index);
    let mut changed = false;
    let mut request = Request::None;
    match step {
        Step::TypeText { text, method } => {
            ui.horizontal(|ui| {
                let cur = if *method == TypeMethod::Type { 0 } else { 1 };
                if let Some(i) = widgets::segmented(ui, &["Type it", "Paste it"], cur) {
                    *method = if i == 0 { TypeMethod::Type } else { TypeMethod::Paste };
                    changed = true;
                }
                changed |= insert_menu(ui, ("ins", &id), text);
            });
            changed |= text_area(ui, ("tt", &id), text, 4, false);
            rtl_preview(ui, text);
            widgets::hint(
                ui,
                "Typing works in every keyboard layout, Kurdish and Arabic included. Pasting is faster for long text; the clipboard is put back afterwards.",
            );
        }
        Step::SendKeys { keys } => {
            ui.horizontal(|ui| {
                changed |= ui
                    .add(egui::TextEdit::singleline(keys).id_salt(("sk", &id)).desired_width(ui.available_width() - 130.0).hint_text("Ctrl+A, Tab*3, Shift down, Enter"))
                    .changed();
                if widgets::small_button(ui, &Icon::KEYBOARD.with("Press keys")).clicked() {
                    request = Request::Capture(CaptureTarget::StepKeys { macro_id: cx.macro_id, index: cx.index });
                }
            });
            widgets::hint(ui, "Separate presses with commas. Key*3 presses three times; \"Shift down\" and \"Shift up\" hold and release.");
        }
        Step::Key { key, dir } => {
            ui.horizontal(|ui| {
                // What is typed stays as it is while it is not a key yet ("En" of "Enter").
                let typing = egui::Id::new(("key-typing", &id));
                let held: Option<String> = ui.data(|d| d.get_temp(typing));
                let mut name = held.clone().unwrap_or_else(|| key_name(*key));
                let r = ui.add(egui::TextEdit::singleline(&mut name).id_salt(("k", &id)).desired_width(140.0));
                if r.changed() {
                    if let Some(k) = parse_key(&name) {
                        changed |= *key != k;
                        *key = k;
                    }
                    ui.data_mut(|d| d.insert_temp(typing, name.clone()));
                } else if held.is_some() && !r.has_focus() {
                    ui.data_mut(|d| d.remove::<String>(typing));
                }
                if widgets::small_button(ui, &Icon::KEYBOARD.with("Press the key")).clicked() {
                    request = Request::Capture(CaptureTarget::StepKey { macro_id: cx.macro_id, index: cx.index });
                }
                let cur = match dir {
                    KeyDir::Press => 0,
                    KeyDir::Down => 1,
                    KeyDir::Up => 2,
                };
                if let Some(i) = widgets::segmented(ui, &["Press", "Hold down", "Release"], cur) {
                    *dir = [KeyDir::Press, KeyDir::Down, KeyDir::Up][i];
                    changed = true;
                }
            });
            widgets::hint(ui, "Keys still held when the macro ends are released for you.");
        }
        Step::Open { target, args } => {
            field_label(ui, "Program, file, folder or web address");
            ui.horizontal(|ui| {
                changed |= ui
                    .add(egui::TextEdit::singleline(target).id_salt(("o", &id)).desired_width(ui.available_width() - 190.0).hint_text("notepad.exe, C:\\Reports, https://…"))
                    .changed();
                if widgets::small_button(ui, "File…").clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_file() {
                        *target = f.display().to_string();
                        changed = true;
                    }
                }
                if widgets::small_button(ui, "Folder…").clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_folder() {
                        *target = f.display().to_string();
                        changed = true;
                    }
                }
            });
            field_label(ui, "Arguments (optional)");
            changed |= ui.add(egui::TextEdit::singleline(args).id_salt(("oa", &id)).desired_width(f32::INFINITY)).changed();
            widgets::hint(ui, "%USERPROFILE% and other environment variables work, and so do placeholders like {clipboard}.");
        }
        Step::RunCommand { command, visible, wait, output_var } => {
            field_label(ui, "Command (run by cmd.exe)");
            changed |= text_area(ui, ("rc", &id), command, 2, true);
            ui.horizontal(|ui| {
                changed |= widgets::checkbox(ui, visible, "Show the console window").changed();
                changed |= widgets::checkbox(ui, wait, "Wait until it finishes").changed();
            });
            if *wait && !*visible {
                ui.horizontal(|ui| {
                    field_label(ui, "Put what it prints into variable");
                    changed |= ui.add(egui::TextEdit::singleline(output_var).id_salt(("ov", &id)).desired_width(140.0).hint_text("output")).changed();
                });
            }
            note(
                ui,
                Icon::SHIELD,
                p.warn,
                "Commands can change anything your account can. Macros imported from a file ask before their first run.",
            );
        }
        Step::Window { window, op } => {
            changed |= window_match(ui, &id, window);
            let labels = ["Bring to front", "Minimise", "Maximise", "Restore", "Close", "Always on top", "Move and resize", "Snap"];
            let cur = match op {
                WindowOp::Activate => 0,
                WindowOp::Minimize => 1,
                WindowOp::Maximize => 2,
                WindowOp::Restore => 3,
                WindowOp::Close => 4,
                WindowOp::AlwaysOnTop { .. } => 5,
                WindowOp::Move { .. } => 6,
                WindowOp::Snap { .. } => 7,
            };
            let mut sel = cur;
            ui.horizontal(|ui| {
                field_label(ui, "Action");
                egui::ComboBox::from_id_salt(("wop", &id)).width(170.0).selected_text(labels[cur]).show_ui(ui, |ui| {
                    for (i, l) in labels.iter().enumerate() {
                        ui.selectable_value(&mut sel, i, *l);
                    }
                });
            });
            if sel != cur {
                *op = match sel {
                    0 => WindowOp::Activate,
                    1 => WindowOp::Minimize,
                    2 => WindowOp::Maximize,
                    3 => WindowOp::Restore,
                    4 => WindowOp::Close,
                    5 => WindowOp::AlwaysOnTop { set: Toggle::Toggle },
                    6 => WindowOp::Move { x: 100, y: 100, width: 1000, height: 700 },
                    _ => WindowOp::Snap { to: Snap::Left },
                };
                changed = true;
            }
            match op {
                WindowOp::AlwaysOnTop { set } => {
                    let cur = match set {
                        Toggle::On => 0,
                        Toggle::Off => 1,
                        Toggle::Toggle => 2,
                    };
                    if let Some(i) = widgets::segmented(ui, &["On", "Off", "Switch"], cur) {
                        *set = [Toggle::On, Toggle::Off, Toggle::Toggle][i];
                        changed = true;
                    }
                }
                WindowOp::Move { x, y, width, height } => {
                    ui.horizontal(|ui| {
                        field_label(ui, "x");
                        changed |= num(ui, x, -20000..=20000, "");
                        field_label(ui, "y");
                        changed |= num(ui, y, -20000..=20000, "");
                        field_label(ui, "width");
                        changed |= num(ui, width, 50..=20000, "");
                        field_label(ui, "height");
                        changed |= num(ui, height, 50..=20000, "");
                    });
                }
                WindowOp::Snap { to } => {
                    ui.horizontal_wrapped(|ui| {
                        for s in Snap::ALL {
                            if widgets::chip(ui, s.label(), *to == s).clicked() {
                                *to = s;
                                changed = true;
                            }
                        }
                    });
                }
                _ => {}
            }
        }
        Step::Mouse { action, pos } => {
            let labels = ["Click", "Move", "Press button", "Release button", "Drag", "Scroll"];
            let cur = match action {
                MouseAction::Click { .. } => 0,
                MouseAction::Move => 1,
                MouseAction::Down { .. } => 2,
                MouseAction::Up { .. } => 3,
                MouseAction::Drag { .. } => 4,
                MouseAction::Wheel { .. } => 5,
            };
            let mut sel = cur;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("ma", &id)).width(150.0).selected_text(labels[cur]).show_ui(ui, |ui| {
                    for (i, l) in labels.iter().enumerate() {
                        ui.selectable_value(&mut sel, i, *l);
                    }
                });
                match action {
                    MouseAction::Click { button, count } => {
                        changed |= button_combo(ui, ("mb", &id), button);
                        field_label(ui, "times");
                        changed |= num(ui, count, 1..=10, "");
                    }
                    MouseAction::Down { button } | MouseAction::Up { button } | MouseAction::Drag { button, .. } => {
                        changed |= button_combo(ui, ("mb", &id), button);
                    }
                    MouseAction::Wheel { amount, horizontal } => {
                        changed |= num(ui, amount, -50..=50, " notches");
                        changed |= widgets::checkbox(ui, horizontal, "Sideways").changed();
                    }
                    MouseAction::Move => {}
                }
            });
            if sel != cur {
                *action = match sel {
                    0 => MouseAction::Click { button: MouseButton::Left, count: 1 },
                    1 => MouseAction::Move,
                    2 => MouseAction::Down { button: MouseButton::Left },
                    3 => MouseAction::Up { button: MouseButton::Left },
                    4 => MouseAction::Drag { button: MouseButton::Left, to: MousePos::Offset { dx: 200, dy: 0 } },
                    _ => MouseAction::Wheel { amount: -3, horizontal: false },
                };
                changed = true;
            }
            field_label(ui, if matches!(action, MouseAction::Drag { .. }) { "From" } else { "Where" });
            changed |= pos_editor(ui, &id, pos);
            if let MouseAction::Drag { to, .. } = action {
                field_label(ui, "To");
                changed |= pos_editor(ui, &format!("{id}-to"), to);
            }
            if matches!(pos, MousePos::Window { .. }) {
                widgets::hint(ui, "Measured from the top-left corner of the window in front, so it works wherever the window is.");
            }
        }
        Step::Wait { ms } => {
            changed |= ms_field(ui, "Wait for", ms);
            widgets::hint(ui, "The macro's speed setting makes waits shorter or longer. The stop key ends a wait at once.");
        }
        Step::WaitWindow { window, state, timeout_ms } => {
            changed |= window_match(ui, &id, window);
            ui.horizontal(|ui| {
                let cur = match state {
                    WindowState::Exists => 0,
                    WindowState::Active => 1,
                    WindowState::Closed => 2,
                };
                if let Some(i) = widgets::segmented(ui, &["Exists", "Is in front", "Is closed"], cur) {
                    *state = [WindowState::Exists, WindowState::Active, WindowState::Closed][i];
                    changed = true;
                }
            });
            changed |= ms_field(ui, "Give up after", timeout_ms);
        }
        Step::WaitPixel { x, y, color, tolerance, timeout_ms } => {
            ui.horizontal(|ui| {
                field_label(ui, "x");
                changed |= num(ui, x, -20000..=20000, "");
                field_label(ui, "y");
                changed |= num(ui, y, -20000..=20000, "");
                changed |= color_field(ui, ("wpc", &id), color);
                field_label(ui, "tolerance");
                changed |= num(ui, tolerance, 0..=255, "");
            });
            changed |= ms_field(ui, "Give up after", timeout_ms);
        }
        Step::WaitImage { path, tolerance, timeout_ms } => {
            changed |= image_path(ui, ("wi", &id), path);
            ui.horizontal(|ui| {
                field_label(ui, "Tolerance");
                changed |= num(ui, tolerance, 0..=255, "");
            });
            changed |= ms_field(ui, "Give up after", timeout_ms);
            widgets::hint(ui, "Take the picture at the same display scale; MacroForge looks for it pixel by pixel.");
        }
        Step::If { cond, not } => changed |= cond_editor(ui, &id, cond, Some(not)),
        Step::While { cond, not, max } => {
            changed |= cond_editor(ui, &id, cond, Some(not));
            ui.horizontal(|ui| {
                field_label(ui, "Stop after");
                changed |= num(ui, max, 1..=1_000_000, " rounds at most");
            });
        }
        Step::Repeat { count } => {
            ui.horizontal(|ui| {
                field_label(ui, "Repeat the steps up to End");
                changed |= num(ui, count, 1..=100_000, " times");
            });
            widgets::hint(ui, "Inside, {loop} is the round number (1, 2, 3 …).");
        }
        Step::Else => widgets::hint(ui, "The steps from here to End run when the If did not match."),
        Step::End => widgets::hint(ui, "Closes the If, Repeat or While above."),
        Step::Break => widgets::hint(ui, "Leaves the Repeat or While it is in."),
        Step::Clipboard { op } => {
            let labels = ["Copy the selection", "Clipboard into a variable", "Set the clipboard", "Change the text", "Clear the clipboard"];
            let cur = match op {
                ClipOp::CopySelection { .. } => 0,
                ClipOp::Get { .. } => 1,
                ClipOp::Set { .. } => 2,
                ClipOp::Transform { .. } => 3,
                ClipOp::Clear => 4,
            };
            let mut sel = cur;
            egui::ComboBox::from_id_salt(("cop", &id)).width(220.0).selected_text(labels[cur]).show_ui(ui, |ui| {
                for (i, l) in labels.iter().enumerate() {
                    ui.selectable_value(&mut sel, i, *l);
                }
            });
            if sel != cur {
                *op = match sel {
                    0 => ClipOp::CopySelection { var: "selection".into() },
                    1 => ClipOp::Get { var: "clip".into() },
                    2 => ClipOp::Set { text: String::new() },
                    3 => ClipOp::Transform { transform: TextTransform::Upper },
                    _ => ClipOp::Clear,
                };
                changed = true;
            }
            match op {
                ClipOp::CopySelection { var } | ClipOp::Get { var } => {
                    ui.horizontal(|ui| {
                        field_label(ui, "Variable");
                        changed |= ui.add(egui::TextEdit::singleline(var).id_salt(("cv", &id)).desired_width(160.0)).changed();
                    });
                }
                ClipOp::Set { text } => {
                    changed |= insert_menu(ui, ("cins", &id), text);
                    changed |= text_area(ui, ("cs", &id), text, 3, false);
                    rtl_preview(ui, text);
                }
                ClipOp::Transform { transform } => {
                    let labels = ["UPPER CASE", "lower case", "Title Case", "Trim spaces", "Replace (pattern)"];
                    let cur = match transform {
                        TextTransform::Upper => 0,
                        TextTransform::Lower => 1,
                        TextTransform::Title => 2,
                        TextTransform::Trim => 3,
                        TextTransform::Replace(..) => 4,
                    };
                    if let Some(i) = widgets::segmented(ui, &labels, cur) {
                        *transform = match i {
                            0 => TextTransform::Upper,
                            1 => TextTransform::Lower,
                            2 => TextTransform::Title,
                            3 => TextTransform::Trim,
                            _ => TextTransform::Replace(String::new(), String::new()),
                        };
                        changed = true;
                    }
                    if let TextTransform::Replace(a, b) = transform {
                        ui.horizontal(|ui| {
                            field_label(ui, "Find");
                            changed |= ui.add(egui::TextEdit::singleline(a).id_salt(("ra", &id)).desired_width(220.0).hint_text("\\s+")).changed();
                            field_label(ui, "replace with");
                            changed |= ui.add(egui::TextEdit::singleline(b).id_salt(("rb", &id)).desired_width(160.0).hint_text("$1")).changed();
                        });
                    }
                }
                ClipOp::Clear => {}
            }
        }
        Step::SetVar { name, value } => {
            ui.horizontal(|ui| {
                field_label(ui, "Variable");
                changed |= ui.add(egui::TextEdit::singleline(name).id_salt(("sv", &id)).desired_width(140.0)).changed();
                field_label(ui, "value");
                changed |= line_edit(ui, ("svv", &id), value, ui.available_width(), "text, {placeholders}, or =1+2");
            });
            widgets::hint(ui, "Use it later as {name}. Start the value with = to calculate, e.g. ={count} + 1.");
        }
        Step::Prompt { var, message, default } => {
            ui.horizontal(|ui| {
                field_label(ui, "Question");
                changed |= line_edit(ui, ("pm", &id), message, ui.available_width(), "");
            });
            ui.horizontal(|ui| {
                field_label(ui, "Into variable");
                changed |= ui.add(egui::TextEdit::singleline(var).id_salt(("pv", &id)).desired_width(140.0)).changed();
                field_label(ui, "suggested answer");
                changed |= line_edit(ui, ("pd", &id), default, ui.available_width(), "");
            });
            widgets::hint(ui, "Cancelling the question stops the macro.");
        }
        Step::Notify { title, text } | Step::Message { title, text } => {
            ui.horizontal(|ui| {
                field_label(ui, "Title");
                changed |= line_edit(ui, ("nt", &id), title, ui.available_width(), "");
            });
            changed |= text_area(ui, ("nx", &id), text, 2, false);
            rtl_preview(ui, text);
        }
        Step::PlaySound { sound } => {
            let labels = ["Beep", "Information", "Warning", "Error", "A sound file"];
            let cur = match sound {
                Sound::Beep => 0,
                Sound::Info => 1,
                Sound::Warning => 2,
                Sound::Error => 3,
                Sound::File(_) => 4,
            };
            if let Some(i) = widgets::segmented(ui, &labels, cur) {
                *sound = match i {
                    0 => Sound::Beep,
                    1 => Sound::Info,
                    2 => Sound::Warning,
                    3 => Sound::Error,
                    _ => Sound::File(String::new()),
                };
                changed = true;
            }
            if let Sound::File(path) = sound {
                ui.horizontal(|ui| {
                    changed |= ui.add(egui::TextEdit::singleline(path).id_salt(("sf", &id)).desired_width(ui.available_width() - 100.0).hint_text("C:\\Sounds\\done.wav")).changed();
                    if widgets::small_button(ui, "Choose…").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("Sounds", &["wav"]).pick_file() {
                            *path = f.display().to_string();
                            changed = true;
                        }
                    }
                });
            }
        }
        Step::Media { key } => {
            ui.horizontal_wrapped(|ui| {
                for k in MediaKey::ALL {
                    if widgets::chip(ui, k.label(), *key == k).clicked() {
                        *key = k;
                        changed = true;
                    }
                }
            });
        }
        Step::System { action } => {
            let cur = if *action == SystemAction::LockPc { 0 } else { 1 };
            if let Some(i) = widgets::segmented(ui, &["Lock the PC", "Turn the screens off"], cur) {
                *action = if i == 0 { SystemAction::LockPc } else { SystemAction::DisplayOff };
                changed = true;
            }
            widgets::hint(ui, "Nothing is closed or lost; moving the mouse wakes the screens.");
        }
        Step::RunMacro { name } => {
            egui::ComboBox::from_id_salt(("rm", &id))
                .width(280.0)
                .selected_text(if name.is_empty() { "Choose a macro" } else { name.as_str() })
                .show_ui(ui, |ui| {
                    for n in cx.macro_names {
                        changed |= ui.selectable_value(name, n.clone(), n).changed();
                    }
                });
            widgets::hint(ui, "Runs it here, with the same variables, then carries on.");
        }
        Step::Script { code } => {
            changed |= text_area(ui, ("sc", &id), code, 12, true);
            match crate::script::check_syntax(code) {
                Ok(()) => {
                    ui.label(RichText::new(Icon::CHECK.with("The script reads correctly")).size(12.5).color(p.good));
                }
                Err(e) => {
                    ui.label(RichText::new(Icon::ERROR.with(&e)).size(12.5).color(p.danger));
                }
            }
            egui::CollapsingHeader::new("Functions you can use").id_salt(("api", &id)).show(ui, |ui| {
                egui::Grid::new(("apig", &id)).num_columns(2).spacing([14.0, 4.0]).show(ui, |ui| {
                    for (sig, what) in crate::script::API {
                        ui.label(RichText::new(*sig).monospace().size(12.5).color(p.accent));
                        ui.label(RichText::new(*what).size(12.5).color(p.muted));
                        ui.end_row();
                    }
                });
            });
            widgets::hint(ui, "Scripts use a small, safe language: no files, no network, and a limit on how long they run. get_var and set_var share variables with the steps.");
        }
        Step::Comment { text } => {
            changed |= line_edit(ui, ("cm", &id), text, ui.available_width(), "A note for yourself; does nothing");
        }
    }
    if let Some(problem) = crate::runner::check_step(step) {
        ui.label(RichText::new(Icon::WARNING.with(&problem)).size(12.5).color(p.danger));
    }
    (changed, request)
}
