//! The Key remapping page.

use super::app::{page_header, App};
use super::common::{self, field_label, line_edit, note, scope_editor, CaptureTarget};
use super::theme::{pal, semibold, Icon};
use super::widgets;
use crate::keys::{key_name, parse_key, Key};
use crate::model::*;
use eframe::egui::{self, RichText, Ui};
use std::time::Instant;

#[derive(Default)]
pub struct RemapsPage {
    apps: Vec<String>,
    apps_at: Option<Instant>,
    open_scope: Option<u64>,
}

fn key_box(ui: &mut Ui, id: impl std::hash::Hash, key: &mut Key) -> bool {
    let mut name = key_name(*key);
    let r = ui.add(egui::TextEdit::singleline(&mut name).id_salt(id).desired_width(120.0));
    if r.changed() {
        if let Some(k) = parse_key(&name) {
            *key = k;
            return true;
        }
    }
    false
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    if app.remaps.apps_at.is_none_or(|t| t.elapsed().as_secs() > 5) {
        app.remaps.apps = common::running_apps(app.demo);
        app.remaps.apps_at = Some(Instant::now());
    }
    page_header(ui, "Key remapping", "Make a key act as another key or a shortcut, or switch it off", |ui| {
        if widgets::primary_button(ui, &Icon::ADD.with("New remap"), true).clicked() {
            let id = app.data.library.new_id();
            app.data.library.remaps.push(Remap {
                id,
                from: Key::Vk(0x14),
                to: RemapTo::Key(Key::Vk(0x1B)),
                enabled: true,
                scope: Scope::default(),
                note: String::new(),
            });
            app.changed();
        }
    });
    let apps = app.remaps.apps.clone();
    let elevated = app.shared.elevated;
    let mut changed = false;
    let mut capture = None;
    let mut remove = None;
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
        if app.data.library.remaps.is_empty() {
            widgets::card(ui, |ui| {
                widgets::empty_state(ui, Icon::SWAP, p.accent, "No remaps", "For example: CapsLock as Esc, the Menu key as Ctrl, or Insert switched off.");
            });
        }
        for r in app.data.library.remaps.iter_mut() {
            let rid = r.id;
            widgets::card(ui, |ui| {
                ui.horizontal(|ui| {
                    field_label(ui, "Key");
                    changed |= key_box(ui, ("from", rid), &mut r.from);
                    if widgets::small_button(ui, Icon::KEYBOARD.glyph()).on_hover_text("Press the key").clicked() {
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
                            changed |= key_box(ui, ("to", rid), k);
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
                if let RemapTo::Shortcut(s) = &r.to {
                    if let Err(e) = crate::keys::parse_send(s) {
                        ui.label(RichText::new(e).size(12.0).color(p.danger));
                    }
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
        widgets::hint(ui, "Remapped keys still work as hotkeys: map CapsLock to F13 and use F13 in your macros.");
        widgets::hint(ui, &format!("The stop key ({}) is never remapped.", app.data.settings.panic_key));
    });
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
}
