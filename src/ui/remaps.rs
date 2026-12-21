//! The Key remapping page, and the import from PowerToys Keyboard Manager.

use super::app::{page_header, App};
use super::common::{self, field_label, line_edit, note, scope_editor, CaptureTarget};
use super::theme::{pal, semibold, Icon};
use super::widgets;
use crate::keys::{key_name, parse_key, Key};
use crate::model::*;
use crate::powertoys;
use eframe::egui::{self, RichText, Ui};
use std::collections::HashMap;
use std::time::Instant;

/// The import preview.
pub struct ImportState {
    /// Where the configuration came from (shown to the user).
    pub source: String,
    pub items: Vec<powertoys::Item>,
    pub chosen: Vec<bool>,
    /// Already in MacroForge (left out).
    pub already: Vec<bool>,
    pub error: Option<String>,
    pub powertoys_running: bool,
}

#[derive(Default)]
pub struct RemapsPage {
    apps: Vec<String>,
    apps_at: Option<Instant>,
    open_scope: Option<u64>,
    /// Text being typed into a key field, by (remap id, field).
    editing: HashMap<(u64, u8), String>,
    pub import: Option<ImportState>,
}

/// Keys offered in the "from" menu.
const FROM_CHOICES: &[(&str, &str)] = &[
    ("Copilot key (Win+Shift+F23)", "Copilot key"),
    ("CapsLock", "CapsLock"),
    ("Menu key", "Menu"),
    ("Insert", "Insert"),
    ("Right Alt", "RAlt"),
    ("Right Ctrl", "RCtrl"),
    ("ScrollLock", "ScrollLock"),
    ("Pause", "Pause"),
    ("Mouse back button", "MouseX1"),
    ("Mouse forward button", "MouseX2"),
];

/// Keys offered in the "to" menu.
const TO_CHOICES: &[(&str, &str)] = &[
    ("Left Ctrl", "LCtrl"),
    ("Right Ctrl", "RCtrl"),
    ("Left Alt", "LAlt"),
    ("Left Shift", "LShift"),
    ("Left Win", "LWin"),
    ("Esc", "Escape"),
    ("Backspace", "Backspace"),
    ("Delete", "Delete"),
    ("Home", "Home"),
    ("End", "End"),
    ("F13", "F13"),
    ("Play / pause", "MediaPlayPause"),
];

/// A friendly name for a target key ("Left Ctrl" for LCtrl).
fn key_label(k: Key) -> String {
    TO_CHOICES
        .iter()
        .find(|(_, n)| parse_key(n) == Some(k))
        .map(|(l, _)| l.to_string())
        .unwrap_or_else(|| key_name(k))
}

/// A key field that keeps what is being typed until it makes sense.
fn text_field(ui: &mut Ui, editing: &mut HashMap<(u64, u8), String>, slot: (u64, u8), shown: String, width: f32) -> (Option<String>, bool) {
    let mut text = editing.get(&slot).cloned().unwrap_or(shown);
    let r = ui.add(egui::TextEdit::singleline(&mut text).id_salt(("remapkey", slot)).desired_width(width));
    let mut out = None;
    if r.changed() {
        out = Some(text.clone());
        editing.insert(slot, text);
    } else if !r.has_focus() {
        editing.remove(&slot);
    }
    (out, editing.contains_key(&slot))
}

fn from_field(ui: &mut Ui, editing: &mut HashMap<(u64, u8), String>, rid: u64, from: &mut RemapFrom) -> (bool, Option<String>) {
    let (typed, busy) = text_field(ui, editing, (rid, 0), from.describe(), 140.0);
    let mut changed = false;
    let mut error = None;
    if let Some(t) = typed {
        match RemapFrom::parse(&t) {
            Ok(f) => {
                changed = *from != f;
                *from = f;
            }
            Err(e) => error = Some(e),
        }
    } else if busy {
        if let Some(t) = editing.get(&(rid, 0)) {
            error = RemapFrom::parse(t).err();
        }
    }
    let menu = ui.menu_button(Icon::CHEVRON_DOWN.glyph(), |ui| {
        ui.set_min_width(220.0);
        for (label, text) in FROM_CHOICES {
            if ui.button(*label).clicked() {
                if let Ok(f) = RemapFrom::parse(text) {
                    *from = f;
                    changed = true;
                    editing.remove(&(rid, 0));
                }
                ui.close_menu();
            }
        }
    });
    menu.response.on_hover_text("Choose a key: the Copilot key, CapsLock, the Menu key …");
    (changed, error)
}

fn to_key_field(ui: &mut Ui, editing: &mut HashMap<(u64, u8), String>, rid: u64, key: &mut Key) -> bool {
    let (typed, _) = text_field(ui, editing, (rid, 1), key_label(*key), 110.0);
    let mut changed = false;
    if let Some(t) = typed {
        let k = parse_key(&t).or_else(|| TO_CHOICES.iter().find(|(l, _)| l.eq_ignore_ascii_case(t.trim())).and_then(|(_, n)| parse_key(n)));
        if let Some(k) = k {
            changed = *key != k;
            *key = k;
        }
    }
    let menu = ui.menu_button(Icon::CHEVRON_DOWN.glyph(), |ui| {
        ui.set_min_width(160.0);
        for (label, text) in TO_CHOICES {
            if ui.button(*label).clicked() {
                if let Some(k) = parse_key(text) {
                    *key = k;
                    changed = true;
                    editing.remove(&(rid, 1));
                }
                ui.close_menu();
            }
        }
    });
    menu.response.on_hover_text("Choose a key");
    changed
}

fn new_remap(app: &mut App, from: RemapFrom, to: RemapTo) {
    let id = app.data.library.new_id();
    app.data.library.remaps.push(Remap {
        id,
        from,
        to,
        enabled: true,
        scope: Scope::default(),
        note: String::new(),
    });
    app.changed();
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    if app.remaps.apps_at.is_none_or(|t| t.elapsed().as_secs() > 5) {
        app.remaps.apps = common::running_apps(app.demo);
        app.remaps.apps_at = Some(Instant::now());
    }
    let mut open_import = false;
    page_header(ui, "Key remapping", "Make a key or a shortcut act as another key or a shortcut, or switch it off", |ui| {
        if widgets::primary_button(ui, &Icon::ADD.with("New remap"), true).clicked() {
            let id = app.data.library.new_id();
            app.data.library.remaps.push(Remap {
                id,
                from: Key::Vk(0x14).into(),
                to: RemapTo::Key(Key::Vk(0x1B)),
                enabled: true,
                scope: Scope::default(),
                note: String::new(),
            });
            app.changed();
        }
        if widgets::ghost_button(ui, &Icon::IMPORT.with("Import from PowerToys…")).on_hover_text("Bring over the remaps of PowerToys Keyboard Manager").clicked() {
            open_import = true;
        }
    });
    if open_import {
        open_powertoys_import(app);
    }
    let apps = app.remaps.apps.clone();
    let elevated = app.shared.elevated;
    let mut changed = false;
    let mut capture = None;
    let mut remove = None;
    let mut add_copilot = None;
    let has_copilot = app.data.library.remaps.iter().any(|r| r.from.is_copilot());
    egui::ScrollArea::vertical().id_salt("remaps").auto_shrink([false, false]).show(ui, |ui| {
        note(
            ui,
            Icon::SHIELD,
            p.info,
            &format!(
                "Remapping works through a keyboard hook while MacroForge runs: no driver, no restart, and nothing changes when you quit. Windows does not let it act in windows that run as administrator{}, and never on the sign-in, lock and UAC screens.",
                if elevated { " (MacroForge runs as administrator now, so those work)" } else { " unless MacroForge runs as administrator too" }
            ),
        );
        ui.add_space(widgets::GAP);
        if !has_copilot {
            widgets::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(Icon::KEYBOARD.glyph()).size(18.0).color(p.accent));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("A Copilot key where Ctrl used to be?").font(semibold(14.5)));
                        widgets::hint(ui, "Windows receives the Copilot key as Win+Shift+F23. MacroForge can turn it back into a Ctrl key that you can hold, for Ctrl+C, Ctrl+click and the rest.");
                    });
                    widgets::button_row(ui, |ui| {
                        if widgets::ghost_button(ui, "Make it Right Ctrl").clicked() {
                            add_copilot = Some(Key::Vk(0xA3));
                        }
                        if widgets::ghost_button(ui, "Make it Left Ctrl").clicked() {
                            add_copilot = Some(Key::Vk(0xA2));
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
        if app.data.library.remaps.is_empty() {
            widgets::card(ui, |ui| {
                widgets::empty_state(ui, Icon::SWAP, p.accent, "No remaps", "For example: the Copilot key as Ctrl, CapsLock as Esc, or Insert switched off.");
            });
        }
        let editing = &mut app.remaps.editing;
        for r in app.data.library.remaps.iter_mut() {
            let rid = r.id;
            let mut from_error = None;
            widgets::card(ui, |ui| {
                ui.horizontal(|ui| {
                    field_label(ui, "Key");
                    let (c, err) = from_field(ui, editing, rid, &mut r.from);
                    changed |= c;
                    from_error = err;
                    if widgets::small_button(ui, Icon::KEYBOARD.glyph()).on_hover_text("Press the key or shortcut (the Copilot key works too)").clicked() {
                        capture = Some(CaptureTarget::RemapFrom(rid));
                    }
                    ui.label(RichText::new(Icon::CHEVRON_RIGHT.glyph()).color(p.accent));
                    let cur = match r.to {
                        RemapTo::Key(_) => 0,
                        RemapTo::Shortcut(_) => 1,
                        RemapTo::Disabled => 2,
                    };
                    if let Some(i) = widgets::segmented(ui, &["Key", "Shortcut", "Off"], cur) {
                        r.to = match i {
                            0 => RemapTo::Key(Key::Vk(0x1B)),
                            1 => RemapTo::Shortcut("Ctrl+C".into()),
                            _ => RemapTo::Disabled,
                        };
                        changed = true;
                    }
                    match &mut r.to {
                        RemapTo::Key(k) => {
                            changed |= to_key_field(ui, editing, rid, k);
                            if widgets::small_button(ui, Icon::KEYBOARD.glyph()).on_hover_text("Press the key").clicked() {
                                capture = Some(CaptureTarget::RemapToKey(rid));
                            }
                        }
                        RemapTo::Shortcut(s) => {
                            changed |= ui.add(egui::TextEdit::singleline(s).id_salt(("tos", rid)).desired_width(150.0)).changed();
                            if widgets::small_button(ui, Icon::KEYBOARD.glyph()).on_hover_text("Press the shortcut").clicked() {
                                capture = Some(CaptureTarget::RemapToShortcut(rid));
                            }
                        }
                        RemapTo::Disabled => {
                            ui.label(RichText::new("does nothing").color(p.muted));
                        }
                    }
                    widgets::button_row(ui, |ui| {
                        if widgets::icon_button(ui, Icon::DELETE, "Delete this remap").clicked() {
                            remove = Some(rid);
                        }
                        if widgets::toggle(ui, r.enabled, true).on_hover_text("On or off").clicked() {
                            r.enabled = !r.enabled;
                            changed = true;
                        }
                    });
                });
                if let Some(e) = &from_error {
                    ui.label(RichText::new(e).size(12.0).color(p.danger));
                }
                if let RemapTo::Shortcut(s) = &r.to {
                    if let Err(e) = crate::keys::parse_send(s) {
                        ui.label(RichText::new(e).size(12.0).color(p.danger));
                    }
                }
                if r.from.is_copilot() {
                    let held = match r.to {
                        RemapTo::Key(k) => format!(" {} is held as long as you hold the key, so shortcuts and clicks with it work.", key_label(k)),
                        _ => String::new(),
                    };
                    widgets::hint(ui, &format!("Windows receives the Copilot key as Win+Shift+F23. MacroForge lets go of that Win and Shift for the apps, so the Start menu stays shut and Copilot does not open.{held}"));
                } else if r.from.is_shortcut() {
                    widgets::hint(ui, "A shortcut as the source: its modifiers are let go of for the apps while the new key is held. It also works with other modifiers held.");
                }
                ui.horizontal(|ui| {
                    field_label(ui, "Note");
                    changed |= line_edit(ui, ("note", rid), &mut r.note, (ui.available_width() - 300.0).max(120.0), "");
                    let open = app.remaps.open_scope == Some(rid);
                    let mut label = format!("Works: {}", r.scope.describe());
                    if label.chars().count() > 34 {
                        label = format!("{}…", label.chars().take(33).collect::<String>());
                    }
                    if ui.add(egui::Button::new(RichText::new(label).size(12.5).color(p.muted)).frame(false)).clicked() {
                        app.remaps.open_scope = if open { None } else { Some(rid) };
                    }
                });
                if app.remaps.open_scope == Some(rid) {
                    changed |= scope_editor(ui, &format!("rscope-{rid}"), &mut r.scope, &apps);
                }
            });
            ui.add_space(8.0);
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Good to know").font(semibold(14.0)));
        widgets::hint(ui, "A key remapped to a key is held as long as you hold the original, so it works for games and for Shift-like keys. A shortcut is pressed once.");
        widgets::hint(ui, "The source can be a shortcut too, such as Win+Shift+F23 (the Copilot key): pick it from the list or press it.");
        widgets::hint(ui, "Remapped keys still work as hotkeys: map CapsLock to F13 and use F13 in your macros.");
        widgets::hint(ui, &format!("The stop key ({}) is never remapped.", app.data.settings.panic_key));
    });
    if let Some(k) = add_copilot {
        new_remap(app, RemapFrom::COPILOT, RemapTo::Key(k));
    }
    if let Some(id) = remove {
        app.data.library.remaps.retain(|r| r.id != id);
        changed = true;
    }
    if changed {
        app.changed();
    }
    if let Some(t) = capture {
        app.start_capture(t);
    }
    import_dialog(app, ui.ctx());
}

/// Reads PowerToys' active Keyboard Manager configuration (in the demo, a
/// sample) and opens the preview.
pub fn open_powertoys_import(app: &mut App) {
    let (source, text, running) = if app.demo {
        (
            r"%LOCALAPPDATA%\Microsoft\PowerToys\Keyboard Manager\default.json (demo sample)".to_string(),
            Ok(powertoys::DEMO_CONFIG.to_string()),
            true,
        )
    } else {
        let running = powertoys::is_running(&crate::win::system::processes());
        match powertoys::config_folder() {
            Some(folder) => match powertoys::read_active(&folder) {
                Ok((file, text)) => (
                    format!(
                        r"PowerToys Keyboard Manager, configuration “{}”",
                        file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                    ),
                    Ok(text),
                    running,
                ),
                Err(e) => (String::new(), Err(e), running),
            },
            None => (String::new(), Err("The local app data folder is not known.".to_string()), running),
        }
    };
    set_import(app, source, text, running);
}

fn set_import(app: &mut App, source: String, text: Result<String, String>, running: bool) {
    let parsed = text.and_then(|t| powertoys::parse(&t));
    let state = match parsed {
        Ok(mut items) => {
            // What can be imported first, then what is already there, then
            // what is not supported.
            let rank = |i: &powertoys::Item| {
                if !i.supported() {
                    2
                } else if powertoys::already_there(i, &app.data.library) {
                    1
                } else {
                    0
                }
            };
            items.sort_by_key(rank);
            let already: Vec<bool> = items.iter().map(|i| powertoys::already_there(i, &app.data.library)).collect();
            let chosen = items.iter().zip(&already).map(|(i, a)| i.supported() && !a).collect();
            ImportState {
                source,
                items,
                chosen,
                already,
                error: None,
                powertoys_running: running,
            }
        }
        Err(e) => ImportState {
            source,
            items: Vec::new(),
            chosen: Vec::new(),
            already: Vec::new(),
            error: Some(e),
            powertoys_running: running,
        },
    };
    app.remaps.import = Some(state);
}

fn import_dialog(app: &mut App, ctx: &egui::Context) {
    let Some(st) = app.remaps.import.as_mut() else {
        return;
    };
    let p = super::theme::pal_ctx(ctx);
    let mut close = false;
    let mut import = false;
    let mut other_file = false;
    let demo = app.demo;
    egui::Modal::new(egui::Id::new("pt-import"))
        .frame(widgets::modal_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(760.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(Icon::IMPORT.glyph()).size(24.0).color(p.accent));
                ui.vertical(|ui| {
                    ui.label(RichText::new("Import from PowerToys Keyboard Manager").font(semibold(19.0)));
                    if !st.source.is_empty() {
                        ui.label(RichText::new(&st.source).size(12.5).color(p.muted));
                    }
                });
            });
            ui.add_space(8.0);
            if let Some(e) = &st.error {
                note(ui, Icon::WARNING, p.danger, e);
            } else if st.items.is_empty() {
                note(ui, Icon::INFO, p.info, "Keyboard Manager has no remaps in this configuration.");
            } else {
                let ok = st.items.iter().zip(&st.already).filter(|(i, a)| i.supported() && !**a).count();
                let there = st.already.iter().filter(|a| **a).count();
                let bad = st.items.iter().filter(|i| !i.supported()).count();
                let mut summary = format!("{} remap{} found: {ok} can be imported", st.items.len(), if st.items.len() == 1 { "" } else { "s" });
                if there > 0 {
                    summary.push_str(&format!(", {there} already in MacroForge"));
                }
                if bad > 0 {
                    summary.push_str(&format!(", {bad} not supported (at the end, in red)"));
                }
                ui.label(RichText::new(summary).font(semibold(14.0)));
                widgets::hint(ui, "Nothing is changed in PowerToys: its files are only read. Choose what to bring over.");
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(430.0).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, item) in st.items.iter().enumerate() {
                        let already = st.already.get(i).copied().unwrap_or(false);
                        if i > 0 {
                            widgets::divider(ui);
                        }
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            let enabled = item.supported() && !already;
                            ui.add_enabled_ui(enabled, |ui| {
                                widgets::checkbox(ui, &mut st.chosen[i], "");
                            });
                            ui.label(RichText::new(&item.from).font(semibold(14.0)));
                            ui.label(RichText::new(Icon::CHEVRON_RIGHT.glyph()).color(p.accent));
                            ui.label(RichText::new(&item.to).font(semibold(14.0)));
                            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 24.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let (label, color) = if already {
                                    ("Already in MacroForge", p.faint)
                                } else if item.supported() {
                                    (item.kind(), p.good)
                                } else {
                                    ("Not supported", p.danger)
                                };
                                widgets::badge(ui, label, color);
                                ui.label(RichText::new(&item.scope).size(12.5).color(p.muted));
                                ui.label(RichText::new(item.section).size(12.5).color(p.faint));
                            });
                        });
                        let mut lines: Vec<(String, egui::Color32)> = Vec::new();
                        if let Err(reason) = &item.action {
                            lines.push((format!("{} {reason}", Icon::WARNING.glyph()), p.danger));
                        }
                        for n in &item.notes {
                            lines.push((format!("• {n}"), p.muted));
                        }
                        if !lines.is_empty() {
                            egui::Frame::new().inner_margin(egui::Margin { left: 30, right: 0, top: 0, bottom: 2 }).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                for (text, color) in lines {
                                    ui.label(RichText::new(text).size(12.5).color(color));
                                }
                            });
                        }
                        ui.add_space(3.0);
                    }
                });
            }
            ui.add_space(8.0);
            let text = if st.powertoys_running {
                "PowerToys is running. Once these are imported, switch the same remaps off in PowerToys Keyboard Manager (or switch Keyboard Manager off), or both programs will act on the same keys at once."
            } else {
                "If you use PowerToys, switch the same remaps off in its Keyboard Manager, or both programs will act on the same keys at once."
            };
            note(ui, Icon::WARNING, if st.powertoys_running { p.warn } else { p.info }, text);
            ui.add_space(8.0);
            let n = st.chosen.iter().filter(|c| **c).count();
            widgets::button_row(ui, |ui| {
                let label = format!("Import {n} item{}", if n == 1 { "" } else { "s" });
                if widgets::primary_button(ui, &label, n > 0).clicked() {
                    import = true;
                }
                if widgets::ghost_button(ui, "Cancel").clicked() {
                    close = true;
                }
                if widgets::ghost_button_enabled(ui, &Icon::FOLDER.with("Another file…"), !demo)
                    .on_hover_text("Read a Keyboard Manager configuration file saved somewhere else")
                    .clicked()
                {
                    other_file = true;
                }
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if other_file {
        let running = st.powertoys_running;
        if let Some(path) = rfd::FileDialog::new().add_filter("Keyboard Manager configuration", &["json"]).pick_file() {
            let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let text = std::fs::read_to_string(&path).map_err(|e| format!("Could not read the file: {e}"));
            set_import(app, name, text, running);
        }
        return;
    }
    if import {
        let report = powertoys::apply(&st.items, &st.chosen, &mut app.data.library);
        let running = st.powertoys_running;
        app.remaps.import = None;
        app.changed();
        let mut text = report.summary();
        if running && report.remaps + report.macros > 0 {
            text.push_str(" Switch them off in PowerToys Keyboard Manager now.");
        }
        app.toast(text, false);
    } else if close {
        app.remaps.import = None;
    }
}
