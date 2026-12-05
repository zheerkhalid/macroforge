//! The Macros page: the list of macros and the editor (triggers, steps, options).

use super::app::{page_header, App};
use super::common::{self, field_label, hotkey_field, line_edit, note, press_kind, scope_editor, CaptureTarget, FieldAction};
use super::steps;
use super::theme::{pal, regular, semibold, Icon};
use super::widgets;
use crate::engine::{lock, Cmd};
use crate::keys::Hotkey;
use crate::model::*;
use eframe::egui::{self, vec2, Align2, CornerRadius, Id, Rect, RichText, Sense, Stroke, Ui, UiBuilder};
use std::time::Instant;

#[derive(Default)]
pub struct MacrosPage {
    pub selected: Option<u64>,
    pub step: Option<usize>,
    /// Scroll the editor to the steps (screenshots of the step editor).
    pub scroll_steps: bool,
    search: String,
    confirm_delete: Option<u64>,
    apps: Vec<String>,
    apps_at: Option<Instant>,
}

impl MacrosPage {
    pub fn select_first(&mut self, d: &crate::store::Data) {
        self.selected = d.library.macros.first().map(|m| m.id);
    }
}

/// The steps that move together when `i` is dragged: a block opener with
/// everything up to its End.
pub fn block_range(steps: &[Step], i: usize) -> std::ops::Range<usize> {
    if !steps[i].opens_block() {
        return i..i + 1;
    }
    let mut depth = 0usize;
    for (j, s) in steps.iter().enumerate().skip(i) {
        if s.opens_block() {
            depth += 1;
        } else if matches!(s, Step::End) {
            depth -= 1;
            if depth == 0 {
                return i..j + 1;
            }
        }
    }
    i..steps.len()
}

/// Moves the step (or block) at `from` so that it starts before `to`
/// (an index in the list before the move). Returns the new index.
pub fn move_block(steps: &mut Vec<Step>, from: usize, to: usize) -> Option<usize> {
    let r = block_range(steps, from);
    if to >= r.start && to <= r.end {
        return None;
    }
    let block: Vec<Step> = steps.drain(r.clone()).collect();
    let at = if to > r.end { to - block.len() } else { to };
    for (k, s) in block.into_iter().enumerate() {
        steps.insert(at + k, s);
    }
    Some(at)
}

/// Removes a step; for a block opener also its Else and End (the steps inside stay).
pub fn delete_step(steps: &mut Vec<Step>, i: usize) {
    if steps[i].opens_block() {
        let r = block_range(steps, i);
        let mut depth = 0usize;
        let mut remove = vec![i];
        for j in r.clone().skip(1) {
            match &steps[j] {
                s if s.opens_block() => depth += 1,
                Step::End if depth == 0 => remove.push(j),
                Step::End => depth -= 1,
                Step::Else if depth == 0 => remove.push(j),
                _ => {}
            }
        }
        for j in remove.into_iter().rev() {
            if j < steps.len() {
                steps.remove(j);
            }
        }
    } else {
        steps.remove(i);
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    if app.macros.apps_at.is_none_or(|t| t.elapsed().as_secs() > 5) {
        app.macros.apps = common::running_apps(app.demo);
        app.macros.apps_at = Some(Instant::now());
    }
    page_header(ui, "Macros", "Steps that run on a hotkey, at a time, or when something happens", |ui| {
        if widgets::primary_button(ui, &Icon::ADD.with("New macro"), true).clicked() {
            let id = app.data.library.new_id();
            let mut m = Macro::new(id, &unique_name(&app.data.library, "New macro"));
            m.triggers.push(Trigger::Hotkey { hotkey: Hotkey::new("") });
            app.data.library.macros.push(m);
            app.macros.selected = Some(id);
            app.macros.step = None;
            app.changed();
        }
        if widgets::ghost_button(ui, &Icon::RECORD.with("Record one")).clicked() {
            app.tab = super::app::Tab::Recorder;
        }
    });

    let height = ui.available_height();
    let list_w = 300.0;
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(list_w, height), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(height);
            list(app, ui);
        });
        ui.add_space(widgets::GAP);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), height), egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("macro-editor").auto_shrink([false, false]).show(ui, |ui| {
                editor(app, ui);
            });
        });
    });

    if let Some(id) = app.macros.confirm_delete {
        let name = app.data.library.macro_by_id(id).map(|m| m.name.clone()).unwrap_or_default();
        let mut close = false;
        let modal = egui::Modal::new(Id::new("delete-macro")).frame(widgets::modal_frame(ui.ctx())).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new("Delete this macro?").font(semibold(18.0)));
            ui.label(RichText::new(format!("\"{name}\" and its steps will be removed.")).color(p.muted));
            ui.add_space(10.0);
            widgets::button_row(ui, |ui| {
                if widgets::primary_button(ui, "Delete", true).clicked() {
                    app.data.library.macros.retain(|m| m.id != id);
                    app.macros.selected = app.data.library.macros.first().map(|m| m.id);
                    app.macros.step = None;
                    app.changed();
                    close = true;
                }
                if widgets::ghost_button(ui, "Keep it").clicked() {
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            app.macros.confirm_delete = None;
        }
    }
}

pub fn unique_name(lib: &Library, base: &str) -> String {
    if lib.macro_by_name(base).is_none() {
        return base.to_string();
    }
    (2..).map(|n| format!("{base} ({n})")).find(|n| lib.macro_by_name(n).is_none()).unwrap_or_default()
}

fn list(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    widgets::card(ui, |ui| {
        ui.set_min_height(ui.available_height() - 34.0);
        let search = &mut app.macros.search;
        ui.horizontal(|ui| {
            ui.label(RichText::new(Icon::SEARCH.glyph()).color(p.faint));
            line_edit(ui, "macro-search", search, ui.available_width(), "Search macros");
        });
        ui.add_space(4.0);
        let q = app.macros.search.to_lowercase();
        let running: Vec<u64> = lock(&app.shared.running).iter().map(|r| r.macro_id).collect();
        let lib = &app.data.library;
        let mut folders = lib.folders();
        if folders.is_empty() {
            folders.push(String::new());
        }
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("macro-list").auto_shrink([false, false]).show(ui, |ui| {
            for folder in &folders {
                let items: Vec<&Macro> = lib
                    .macros
                    .iter()
                    .filter(|m| m.folder.trim().eq_ignore_ascii_case(folder))
                    .filter(|m| q.is_empty() || m.name.to_lowercase().contains(&q) || m.folder.to_lowercase().contains(&q))
                    .collect();
                if items.is_empty() {
                    continue;
                }
                let active = lib.folder_active(folder);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(Icon::FOLDER.glyph()).size(12.0).color(p.faint));
                    ui.label(RichText::new(if folder.is_empty() { "Main" } else { folder }).font(semibold(12.5)).color(p.muted));
                    if !active {
                        widgets::badge(ui, "off in this profile", p.faint);
                    }
                });
                for m in items {
                    let sel = app.macros.selected == Some(m.id);
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                    if sel {
                        ui.painter().rect_filled(rect, CornerRadius::same(8), p.selected);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(8), p.hover);
                    }
                    let on = m.enabled && active;
                    let dot = if running.contains(&m.id) {
                        p.info
                    } else if on {
                        p.good
                    } else {
                        p.faint
                    };
                    ui.painter().circle_filled(rect.left_center() + vec2(12.0, -8.0), 4.0, dot);
                    let text_rect = Rect::from_min_max(rect.min + vec2(24.0, 5.0), rect.max - vec2(8.0, 24.0));
                    if super::bidi::needs_native(&m.name) {
                        super::bidi::paint(ui, text_rect, &m.name, 14.0, true, if on { p.text } else { p.muted }, false);
                    } else {
                        widgets::text_in(ui, text_rect, &m.name, semibold(14.0), if on { p.text } else { p.muted });
                    }
                    let sub = match m.triggers.first() {
                        Some(t) if m.triggers.len() > 1 => format!("{}  +{}", t.describe(), m.triggers.len() - 1),
                        Some(t) => t.describe(),
                        None => "Run from the list or the tray".into(),
                    };
                    let sub_rect = Rect::from_min_max(rect.min + vec2(24.0, 25.0), rect.max - vec2(8.0, 4.0));
                    widgets::text_in(ui, sub_rect, &format!("{}  ·  {} step{}", sub, m.steps.len(), if m.steps.len() == 1 { "" } else { "s" }), regular(12.0), p.faint);
                    if resp.clicked() {
                        clicked = Some(m.id);
                    }
                }
            }
            if lib.macros.is_empty() {
                widgets::empty_state(ui, Icon::BOLT, p.accent, "No macros yet", "Make one with New macro, or record what you do.");
            }
        });
        if let Some(id) = clicked {
            if app.macros.selected != Some(id) {
                app.macros.step = None;
            }
            app.macros.selected = Some(id);
        }
    });
}

fn editor(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    let Some(idx) = app.macros.selected.and_then(|id| app.data.library.macros.iter().position(|m| m.id == id)) else {
        widgets::card(ui, |ui| {
            widgets::empty_state(ui, Icon::BOLT, p.accent, "Choose a macro", "Or make a new one. A macro is a list of steps, started by a hotkey or a trigger.");
        });
        return;
    };
    let macro_names: Vec<String> = app.data.library.macros.iter().filter(|m| m.id != app.macros.selected.unwrap_or(0)).map(|m| m.name.clone()).collect();
    let folders = app.data.library.folders();
    let apps = app.macros.apps.clone();
    let running: Vec<(u64, u64)> = lock(&app.shared.running).iter().map(|r| (r.run_id, r.macro_id)).collect();
    let mut changed = false;
    let mut capture: Option<CaptureTarget> = None;
    let mut action: Option<&'static str> = None;
    let page = &mut app.macros;
    let m = &mut app.data.library.macros[idx];
    let mid = m.id;

    // Basics.
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            changed |= line_edit(ui, ("name", mid), &mut m.name, (ui.available_width() - 330.0).max(200.0), "Name");
            widgets::button_row(ui, |ui| {
                if widgets::icon_button(ui, Icon::DELETE, "Delete this macro").clicked() {
                    action = Some("delete");
                }
                if widgets::icon_button(ui, Icon::EXPORT, "Export this macro to a file").clicked() {
                    action = Some("export");
                }
                if widgets::icon_button(ui, Icon::COPY, "Duplicate").clicked() {
                    action = Some("duplicate");
                }
                let is_running = running.iter().any(|(_, id)| *id == mid);
                if is_running {
                    if widgets::ghost_button(ui, &Icon::STOP.with("Stop")).clicked() {
                        action = Some("stop");
                    }
                } else if widgets::primary_button(ui, &Icon::PLAY.with("Run now"), true)
                    .on_hover_text("Runs it now. To run it in another app, use its hotkey or the tray menu there.")
                    .clicked()
                {
                    action = Some("run");
                }
                let on = m.enabled;
                if widgets::toggle(ui, on, true).on_hover_text("Switch this macro on or off").clicked() {
                    m.enabled = !on;
                    changed = true;
                }
            });
        });
        ui.horizontal(|ui| {
            field_label(ui, "Folder");
            changed |= ui
                .add(egui::TextEdit::singleline(&mut m.folder).id_salt(("folder", mid)).desired_width(160.0).hint_text("Main"))
                .changed();
            egui::ComboBox::from_id_salt(("folders", mid)).width(24.0).selected_text("").show_ui(ui, |ui| {
                for f in &folders {
                    if ui.selectable_label(false, if f.is_empty() { "Main" } else { f }).clicked() {
                        m.folder = f.clone();
                        changed = true;
                    }
                }
            });
            field_label(ui, "Notes");
            changed |= line_edit(ui, ("notes", mid), &mut m.notes, ui.available_width(), "What it is for");
        });
        if m.needs_confirmation() {
            ui.add_space(4.0);
            note(
                ui,
                Icon::SHIELD,
                p.warn,
                &format!(
                    "Imported from a file. Before its first run MacroForge shows what it starts and asks you: {}",
                    m.sensitive_summary().join("; ")
                ),
            );
            if widgets::small_button(ui, "I have checked it: trust it").clicked() {
                m.trusted = true;
                changed = true;
            }
        }
    });
    ui.add_space(widgets::GAP);

    // Triggers.
    widgets::card(ui, |ui| {
        widgets::split_row(
            ui,
            30.0,
            |ui| widgets::section_icon(ui, Icon::BOLT, "Starts when"),
            |ui| {
                ui.menu_button(Icon::ADD.with("Add a trigger"), |ui| {
                    let options: [(&str, Trigger); 12] = [
                        ("A hotkey is pressed", Trigger::Hotkey { hotkey: Hotkey::new("") }),
                        ("An app starts", Trigger::AppStart { app: String::new() }),
                        ("An app closes", Trigger::AppClose { app: String::new() }),
                        ("An app comes to the front", Trigger::AppFocus { app: String::new() }),
                        ("At a time of day", Trigger::Schedule { time: "09:00".into(), days: WEEKDAYS }),
                        ("Every few minutes", Trigger::Every { minutes: 30 }),
                        ("After a while without input", Trigger::Idle { seconds: 300 }),
                        ("A USB drive is plugged in", Trigger::UsbDrive),
                        ("The clipboard changes", Trigger::ClipboardChange),
                        ("MacroForge starts with Windows", Trigger::Login),
                        ("The network connects", Trigger::NetworkConnect),
                        ("A new file appears in a folder", Trigger::FileCreated { folder: String::new(), pattern: String::new() }),
                    ];
                    for (label, t) in options {
                        if ui.button(label).clicked() {
                            m.triggers.push(t);
                            changed = true;
                            ui.close_menu();
                        }
                    }
                });
            },
        );
        if m.triggers.is_empty() {
            widgets::hint(ui, "No trigger: run it from this page, the tray menu, another macro, or MacroForge.exe --run \"name\".");
        }
        let mut remove = None;
        for (i, t) in m.triggers.iter_mut().enumerate() {
            ui.add_space(4.0);
            widgets::divider(ui);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t.kind_label()).font(semibold(13.5)).color(p.accent));
                widgets::button_row(ui, |ui| {
                    if widgets::icon_button(ui, Icon::CLOSE, "Remove this trigger").clicked() {
                        remove = Some(i);
                    }
                });
            });
            match t {
                Trigger::Hotkey { hotkey } => {
                    let (c, a) = hotkey_field(ui, &format!("hk-{mid}-{i}"), &mut hotkey.keys, 260.0, true);
                    changed |= c;
                    if let FieldAction::Capture = a {
                        capture = Some(CaptureTarget::Trigger { macro_id: mid, index: i });
                    }
                    changed |= press_kind(ui, hotkey);
                }
                Trigger::AppStart { app } | Trigger::AppClose { app } | Trigger::AppFocus { app } => {
                    ui.horizontal(|ui| {
                        changed |= ui.add(egui::TextEdit::singleline(app).id_salt(("tapp", mid, i)).desired_width(220.0).hint_text("notepad.exe")).changed();
                        egui::ComboBox::from_id_salt(("tapps", mid, i)).width(170.0).selected_text("Choose a running app").show_ui(ui, |ui| {
                            for a in &apps {
                                if ui.selectable_label(false, a).clicked() {
                                    *app = a.clone();
                                    changed = true;
                                }
                            }
                        });
                    });
                    widgets::hint(ui, "In the steps, {app} and {title} are the program and the window title.");
                }
                Trigger::Schedule { time, days } => {
                    ui.horizontal(|ui| {
                        field_label(ui, "At");
                        changed |= ui.add(egui::TextEdit::singleline(time).id_salt(("tt", mid, i)).desired_width(70.0).hint_text("09:00")).changed();
                        for (b, name) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].iter().enumerate() {
                            let on = *days & (1 << b) != 0;
                            if widgets::chip(ui, name, on).clicked() {
                                *days ^= 1 << b;
                                changed = true;
                            }
                        }
                    });
                    if crate::triggers::parse_time(time).is_none() {
                        ui.label(RichText::new("Write the time as HH:MM (24-hour).").size(12.0).color(p.danger));
                    }
                }
                Trigger::Every { minutes } => {
                    ui.horizontal(|ui| {
                        field_label(ui, "Every");
                        changed |= ui.add(egui::DragValue::new(minutes).range(1..=10_080).suffix(" minutes")).changed();
                    });
                }
                Trigger::Idle { seconds } => {
                    ui.horizontal(|ui| {
                        field_label(ui, "After");
                        let mut min = (*seconds as f32 / 60.0).max(0.5);
                        if ui.add(egui::DragValue::new(&mut min).range(0.5..=1440.0).speed(0.1).max_decimals(1).suffix(" minutes")).changed() {
                            *seconds = (min * 60.0).round() as u32;
                            changed = true;
                        }
                        field_label(ui, "without keyboard or mouse input (once per absence)");
                    });
                }
                Trigger::UsbDrive => widgets::hint(ui, "When a drive is plugged in. {drive} is its letter, e.g. E:."),
                Trigger::ClipboardChange => widgets::hint(ui, "When something new is copied (not by this or another macro). {clipboard} is the text."),
                Trigger::Login => widgets::hint(ui, "Once, when MacroForge starts with Windows (turn that on in Settings)."),
                Trigger::NetworkConnect => widgets::hint(ui, "When the PC goes from offline to online."),
                Trigger::FileCreated { folder, pattern } => {
                    ui.horizontal(|ui| {
                        changed |= ui
                            .add(egui::TextEdit::singleline(folder).id_salt(("ff", mid, i)).desired_width(ui.available_width() - 260.0).hint_text("%USERPROFILE%\\Downloads"))
                            .changed();
                        if widgets::small_button(ui, "Choose…").clicked() {
                            if let Some(f) = rfd::FileDialog::new().pick_folder() {
                                *folder = f.display().to_string();
                                changed = true;
                            }
                        }
                        field_label(ui, "named");
                        changed |= ui.add(egui::TextEdit::singleline(pattern).id_salt(("fp", mid, i)).desired_width(110.0).hint_text("*.pdf")).changed();
                    });
                    widgets::hint(ui, "Checked every two seconds. {file} is the full path, {filename} the name.");
                }
            }
        }
        if let Some(i) = remove {
            m.triggers.remove(i);
            changed = true;
        }
        if m.hotkeys().next().is_some() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                field_label(ui, "Hotkeys work");
            });
            changed |= scope_editor(ui, &format!("scope-{mid}"), &mut m.scope, &apps);
        }
    });
    ui.add_space(widgets::GAP);

    // Steps.
    let mut request = steps::Request::None;
    if page.scroll_steps {
        ui.scroll_to_cursor(Some(egui::Align::Min));
        page.scroll_steps = false;
    }
    widgets::card(ui, |ui| {
        let title = format!("Steps ({})", m.steps.len());
        widgets::split_row(
            ui,
            30.0,
            |ui| widgets::section_icon(ui, Icon::LIST, &title),
            |ui| {
                ui.menu_button(Icon::ADD.with("Add a step"), |ui| {
                    for g in steps::GROUPS {
                        ui.menu_button(g.icon.with(g.title), |ui| {
                            for k in g.kinds {
                                if ui.button(k.label).clicked() {
                                    let new = (k.make)();
                                    let at = match page.step {
                                        Some(i) if i < m.steps.len() => i + 1,
                                        _ => m.steps.len(),
                                    };
                                    for (j, s) in new.into_iter().enumerate() {
                                        m.steps.insert(at + j, s);
                                    }
                                    page.step = Some(at);
                                    changed = true;
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                });
            },
        );
        if m.steps.is_empty() {
            widgets::empty_state(ui, Icon::LIST, p.accent, "No steps yet", "Add steps with the button above. Drag them by the handle to change the order.");
        }
        changed |= step_list(ui, m, page);
        if let Some(i) = page.step.filter(|i| *i < m.steps.len()) {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(p.hover)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let s = &m.steps[i];
                        ui.label(RichText::new(steps::icon(s).glyph()).color(steps::color(s, &p)));
                        ui.label(RichText::new(format!("Step {}", i + 1)).font(semibold(14.0)));
                    });
                    let cx = steps::EditCtx { macro_id: mid, index: i, macro_names: &macro_names };
                    let (c, r) = steps::editor(ui, &mut m.steps[i], &cx);
                    changed |= c;
                    request = r;
                });
        }
    });
    if let steps::Request::Capture(t) = request {
        capture = Some(t);
    }
    ui.add_space(widgets::GAP);

    // Options.
    widgets::card(ui, |ui| {
        widgets::section_icon(ui, Icon::SETTINGS, "When it runs");
        widgets::setting_row(ui, "Speed", "2× halves every wait; recorded macros keep their timing.", |ui| {
            let mut sp = m.speed;
            if ui.add(egui::Slider::new(&mut sp, 0.25..=8.0).logarithmic(true).max_decimals(2).suffix("×")).changed() {
                m.speed = sp;
                changed = true;
            }
        });
        widgets::setting_row(ui, "Run the steps", "0 means: again and again until you press the stop key.", |ui| {
            changed |= ui.add(egui::DragValue::new(&mut m.repeat).range(0..=1_000_000).suffix(" times")).changed();
        });
        widgets::setting_row_w(ui, "If it is started while still running", "", 360.0, |ui| {
            let cur = match m.overlap {
                Overlap::Ignore => 0,
                Overlap::Restart => 1,
                Overlap::Parallel => 2,
            };
            if let Some(i) = widgets::segmented(ui, &["Parallel", "Restart", "Ignore"], 2 - cur) {
                m.overlap = [Overlap::Parallel, Overlap::Restart, Overlap::Ignore][i];
                changed = true;
            }
        });
        let problems = crate::runner::check_macro(m);
        if !problems.is_empty() {
            ui.add_space(6.0);
            for (step, msg) in problems.iter().take(6) {
                let text = match step {
                    Some(s) => format!("Step {}: {msg}", s + 1),
                    None => msg.clone(),
                };
                ui.label(RichText::new(Icon::WARNING.with(&text)).size(12.5).color(p.danger));
            }
        }
    });
    ui.add_space(24.0);

    if changed {
        app.changed();
    }
    if let Some(t) = capture {
        app.start_capture(t);
    }
    match action {
        Some("run") => {
            let id = mid;
            app.send(Cmd::Run { id, trigger: "Run button".into() });
            app.toast("Running", false);
        }
        Some("stop") => {
            for (run_id, id) in running {
                if id == mid {
                    app.send(Cmd::StopRun(run_id));
                }
            }
        }
        Some("duplicate") => {
            let mut copy = app.data.library.macros[idx].clone();
            copy.id = app.data.library.new_id();
            copy.name = unique_name(&app.data.library, &copy.name);
            copy.triggers.retain(|t| !matches!(t, Trigger::Hotkey { .. }));
            let id = copy.id;
            app.data.library.macros.insert(idx + 1, copy);
            app.macros.selected = Some(id);
            app.changed();
            app.toast("Duplicated (without its hotkeys)", false);
        }
        Some("export") => {
            let name = app.data.library.macros[idx].name.clone();
            let text = crate::store::export(&app.data.library, Some(&[mid]));
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name(format!("{}.macroforge.json", sanitize(&name)))
                .add_filter("MacroForge", &["json"])
                .save_file()
            {
                match std::fs::write(&path, text) {
                    Ok(()) => app.toast(format!("Exported to {}", path.display()), false),
                    Err(e) => app.toast(format!("Could not write the file: {e}"), true),
                }
            }
        }
        Some("delete") => app.macros.confirm_delete = Some(mid),
        _ => {}
    }
}

fn sanitize(name: &str) -> String {
    name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect()
}

/// The list of steps with drag handles. Returns whether the list changed.
fn step_list(ui: &mut Ui, m: &mut Macro, page: &mut MacrosPage) -> bool {
    let p = pal(ui);
    let mut changed = false;
    let indents = crate::runner::indents(&m.steps);
    let problems: Vec<usize> = crate::runner::check_macro(m).into_iter().filter_map(|(s, _)| s).collect();
    let mut rows: Vec<Rect> = Vec::with_capacity(m.steps.len());
    let mut select = None;
    let mut op: Option<(&str, usize)> = None;
    let dragging = egui::DragAndDrop::payload::<usize>(ui.ctx());
    for (i, s) in m.steps.iter().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        rows.push(rect);
        let sel = page.step == Some(i);
        if sel {
            ui.painter().rect_filled(rect, CornerRadius::same(7), p.selected);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(7), p.hover);
        }
        if dragging.as_deref() == Some(&i) {
            ui.painter().rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, p.accent), egui::StrokeKind::Inside);
        }
        // The handle.
        let grip = Rect::from_min_size(rect.min, vec2(26.0, rect.height()));
        ui.scope_builder(UiBuilder::new().max_rect(grip), |ui| {
            ui.dnd_drag_source(Id::new(("step-drag", m.id, i)), i, |ui| {
                let (r, _) = ui.allocate_exact_size(grip.size(), Sense::hover());
                ui.painter().text(r.center(), Align2::CENTER_CENTER, Icon::GRIP.glyph(), regular(13.0), p.faint);
            })
            .response
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text("Drag to move (a block moves with its End)");
        });
        let x = rect.left() + 28.0 + indents[i] as f32 * 22.0;
        ui.painter().text(
            egui::pos2(x + 20.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("{}", i + 1),
            regular(11.5),
            p.faint,
        );
        let c = steps::color(s, &p);
        ui.painter().text(egui::pos2(x + 34.0, rect.center().y), Align2::CENTER_CENTER, steps::icon(s).glyph(), regular(14.0), c);
        let text_rect = Rect::from_min_max(egui::pos2(x + 48.0, rect.top()), egui::pos2(rect.right() - if sel { 110.0 } else { 8.0 }, rect.bottom()));
        let summary = s.summary();
        let color = if problems.contains(&i) {
            p.danger
        } else if matches!(s, Step::Comment { .. }) {
            p.faint
        } else {
            p.text
        };
        let font = if s.opens_block() || matches!(s, Step::Else | Step::End) { semibold(13.5) } else { regular(13.5) };
        if super::bidi::needs_native(&summary) {
            super::bidi::paint(ui, text_rect, &summary, 13.5, false, color, false);
        } else {
            widgets::text_in(ui, text_rect, &summary, font, color);
        }
        if sel {
            let btns = Rect::from_min_max(egui::pos2(rect.right() - 108.0, rect.top()), rect.max);
            ui.scope_builder(UiBuilder::new().max_rect(btns).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if widgets::icon_button(ui, Icon::DELETE, "Delete the step").clicked() {
                    op = Some(("delete", i));
                }
                if widgets::icon_button(ui, Icon::COPY, "Duplicate the step").clicked() {
                    op = Some(("dup", i));
                }
                if widgets::icon_button_enabled(ui, Icon::DOWN, "Move down", i + 1 < m.steps.len()).clicked() {
                    op = Some(("down", i));
                }
            });
        }
        if resp.clicked() {
            select = Some(i);
        }
    }
    // Dropping.
    if let Some(src) = dragging.as_deref().copied() {
        if let Some(pos) = ui.ctx().pointer_hover_pos() {
            if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
                if pos.x >= first.left() && pos.x <= first.right() && pos.y >= first.top() - 20.0 && pos.y <= last.bottom() + 20.0 {
                    let target = rows.iter().filter(|r| r.center().y < pos.y).count();
                    let y = if target == 0 { first.top() } else { rows[target - 1].bottom() };
                    ui.painter().hline(first.x_range(), y, Stroke::new(2.0_f32, p.accent));
                    if ui.input(|i| i.pointer.any_released()) {
                        if let Some(at) = move_block(&mut m.steps, src, target) {
                            page.step = Some(at);
                            changed = true;
                        }
                        egui::DragAndDrop::clear_payload(ui.ctx());
                    }
                }
            }
        }
    }
    if let Some(i) = select {
        page.step = if page.step == Some(i) { None } else { Some(i) };
    }
    match op {
        Some(("delete", i)) => {
            delete_step(&mut m.steps, i);
            page.step = if m.steps.is_empty() { None } else { Some(i.min(m.steps.len() - 1)) };
            changed = true;
        }
        Some(("dup", i)) => {
            let r = block_range(&m.steps, i);
            let block: Vec<Step> = m.steps[r.clone()].to_vec();
            for (k, s) in block.into_iter().enumerate() {
                m.steps.insert(r.end + k, s);
            }
            page.step = Some(r.end);
            changed = true;
        }
        Some(("down", i)) => {
            let r = block_range(&m.steps, i);
            if r.end < m.steps.len() {
                let next = block_range(&m.steps, r.end);
                if let Some(at) = move_block(&mut m.steps, i, next.end) {
                    page.step = Some(at);
                    changed = true;
                }
            }
        }
        _ => {}
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[Step]) -> Vec<String> {
        v.iter().map(|s| s.summary()).collect()
    }

    #[test]
    fn blocks_move_and_delete_together() {
        let mut v = vec![
            Step::Wait { ms: 1 },
            Step::Repeat { count: 2 },
            Step::Wait { ms: 2 },
            Step::End,
            Step::Wait { ms: 3 },
        ];
        assert_eq!(block_range(&v, 1), 1..4);
        assert_eq!(block_range(&v, 0), 0..1);
        // Move the block to the end.
        assert_eq!(move_block(&mut v, 1, 5), Some(2));
        assert_eq!(names(&v)[2], "Repeat 2 times");
        assert_eq!(names(&v)[4], "End");
        // Moving into itself does nothing.
        assert_eq!(move_block(&mut v, 2, 3), None);
        // Move a single step to the top.
        assert_eq!(move_block(&mut v, 1, 0), Some(0));
        assert!(crate::runner::compile(&v).is_ok());
        // Deleting the opener keeps the inside.
        let i = v.iter().position(|s| matches!(s, Step::Repeat { .. })).unwrap();
        delete_step(&mut v, i);
        assert!(!v.iter().any(|s| matches!(s, Step::End | Step::Repeat { .. })));
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn if_else_delete_removes_else_too() {
        let mut v = vec![
            Step::If { cond: Condition::FileExists { path: "x".into() }, not: false },
            Step::Wait { ms: 1 },
            Step::Else,
            Step::Wait { ms: 2 },
            Step::End,
        ];
        delete_step(&mut v, 0);
        assert_eq!(v.len(), 2);
    }
}
