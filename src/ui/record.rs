//! The Recorder page: record keys and clicks, then keep them as a macro.

use super::app::{page_header, App, Tab};
use super::common::{field_label, line_edit, note};
use super::theme::{pal, regular, semibold, Icon};
use super::widgets;
use crate::engine::{lock, Cmd};
use crate::model::Macro;
use eframe::egui::{self, vec2, Align2, CornerRadius, RichText, Sense, Ui};

pub struct RecordPage {
    name: String,
    speed: f32,
    repeat: u32,
    minimize: bool,
}

impl Default for RecordPage {
    fn default() -> Self {
        RecordPage {
            name: "Recorded macro".into(),
            speed: 1.0,
            repeat: 1,
            minimize: true,
        }
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    let (recording, since, result, events) = {
        let r = lock(&app.shared.recorder);
        (r.recording, r.since, r.result.clone(), r.events)
    };
    let stop_key = app.data.settings.panic_key.clone();
    page_header(ui, "Recorder", "Do it once; MacroForge writes the steps", |_| {});
    egui::ScrollArea::vertical().id_salt("recorder").auto_shrink([false, false]).show(ui, |ui| {
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, resp) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::click());
                let fill = if recording { p.danger } else { p.danger.gamma_multiply(if resp.hovered() { 0.9 } else { 0.75 }) };
                ui.painter().circle_filled(rect.center(), 40.0, fill.gamma_multiply(0.18));
                if recording {
                    ui.painter().rect_filled(egui::Rect::from_center_size(rect.center(), vec2(26.0, 26.0)), CornerRadius::same(5), p.danger);
                } else {
                    ui.painter().circle_filled(rect.center(), 18.0, fill);
                }
                let clicked = resp.on_hover_text(if recording { "Stop recording" } else { "Start recording" }).clicked();
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    if recording {
                        let secs = since.map(|s| s.elapsed().as_secs()).unwrap_or(0);
                        ui.label(RichText::new(format!("Recording  {}:{:02}", secs / 60, secs % 60)).font(semibold(22.0)).color(p.danger));
                        ui.label(RichText::new(format!("Do what the macro should do. Press {stop_key} (or Pause) to stop, or click the button.")).color(p.muted));
                    } else {
                        ui.label(RichText::new("Ready to record").font(semibold(22.0)));
                        ui.label(RichText::new(format!("Click the red button, then work as usual. {stop_key} stops the recording.")).color(p.muted));
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let mut moves = app.data.settings.record_mouse_moves;
                        if widgets::checkbox(ui, &mut moves, "Record mouse movement").changed() {
                            app.data.settings.record_mouse_moves = moves;
                            app.changed();
                        }
                        let mut timing = app.data.settings.record_timing;
                        if widgets::checkbox(ui, &mut timing, "Keep the pauses").changed() {
                            app.data.settings.record_timing = timing;
                            app.changed();
                        }
                        widgets::checkbox(ui, &mut app.record.minimize, "Hide this window while recording");
                    });
                });
                if clicked {
                    if recording {
                        app.send(Cmd::StopRecording);
                    } else {
                        app.send(Cmd::StartRecording);
                        if app.record.minimize && !app.demo {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                    }
                }
            });
        });
        ui.add_space(widgets::GAP);
        note(
            ui,
            Icon::LOCK,
            p.good,
            "Keys are only kept while the recorder runs, and the recording stays on this PC. Passwords you type while recording end up in the steps: check them before saving.",
        );
        ui.add_space(widgets::GAP);
        if let Some(steps) = result {
            widgets::card(ui, |ui| {
                widgets::section_icon(ui, Icon::LIST, &format!("Recorded: {} steps from {} events", steps.len(), events));
                if steps.is_empty() {
                    widgets::hint(ui, "Nothing was recorded.");
                }
                egui::ScrollArea::vertical().id_salt("rec-steps").max_height(300.0).show(ui, |ui| {
                    for (i, s) in steps.iter().enumerate() {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                        ui.painter().text(rect.left_center() + vec2(22.0, 0.0), Align2::RIGHT_CENTER, format!("{}", i + 1), regular(11.5), p.faint);
                        ui.painter().text(
                            rect.left_center() + vec2(40.0, 0.0),
                            Align2::CENTER_CENTER,
                            super::steps::icon(s).glyph(),
                            regular(13.0),
                            super::steps::color(s, &p),
                        );
                        let tr = egui::Rect::from_min_max(rect.min + vec2(56.0, 0.0), rect.max);
                        widgets::text_in(ui, tr, &s.summary(), regular(13.5), p.text);
                    }
                });
                ui.add_space(8.0);
                widgets::divider(ui);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    field_label(ui, "Name");
                    line_edit(ui, "rec-name", &mut app.record.name, 260.0, "Recorded macro");
                    field_label(ui, "Speed");
                    ui.add(egui::Slider::new(&mut app.record.speed, 0.25..=8.0).logarithmic(true).max_decimals(2).suffix("×"));
                    field_label(ui, "Play");
                    ui.add(egui::DragValue::new(&mut app.record.repeat).range(0..=100_000).suffix(" times"));
                });
                widgets::hint(ui, "After saving you can edit every step, add a hotkey, and remove what you do not need. 0 times means until the stop key.");
                ui.add_space(6.0);
                widgets::button_row(ui, |ui| {
                    if widgets::primary_button(ui, &Icon::SAVE.with("Save as a macro"), !steps.is_empty()).clicked() {
                        let id = app.data.library.new_id();
                        let name = super::macros::unique_name(&app.data.library, app.record.name.trim());
                        let mut m = Macro::new(id, if name.is_empty() { "Recorded macro" } else { &name });
                        m.steps = steps.clone();
                        m.speed = app.record.speed;
                        m.repeat = app.record.repeat;
                        m.notes = "Recorded".into();
                        app.data.library.macros.push(m);
                        app.macros.selected = Some(id);
                        app.macros.step = None;
                        lock(&app.shared.recorder).result = None;
                        app.changed();
                        app.tab = Tab::Macros;
                        app.toast("Saved. Give it a hotkey under Starts when.", false);
                    }
                    if widgets::ghost_button(ui, "Discard").clicked() {
                        lock(&app.shared.recorder).result = None;
                    }
                });
            });
        }
    });
}
