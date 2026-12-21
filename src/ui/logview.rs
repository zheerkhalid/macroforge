//! The Run log page: what is running now and what ran.

use super::app::{page_header, App};
use super::theme::{pal, semibold, Icon};
use super::widgets;
use crate::engine::{lock, Cmd};
use crate::model::format_ms;
use crate::runlog::Outcome;
use eframe::egui::{self, RichText, Ui};

#[derive(Default)]
pub struct LogPage {
    only_problems: bool,
    open: Option<usize>,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    let mut clear = false;
    page_header(ui, "Run log", "Which macros ran, what started them and how they ended", |ui| {
        if widgets::ghost_button(ui, &Icon::DELETE.with("Clear")).clicked() {
            clear = true;
        }
        if widgets::ghost_button(ui, &Icon::FOLDER.with("Open the log file")).clicked() && !app.demo {
            let _ = crate::win::shell_open(&app.shared.data_dir.join("runs.log").display().to_string(), "", None);
        }
    });
    if clear {
        app.send(Cmd::ClearLog);
    }
    let running: Vec<(u64, String, String, u64)> = lock(&app.shared.running)
        .iter()
        .map(|r| (r.run_id, r.name.clone(), r.trigger.clone(), r.started.elapsed().as_millis() as u64))
        .collect();
    let entries: Vec<crate::runlog::Entry> = lock(&app.shared.log).entries.iter().cloned().collect();
    let mut stop = None;
    egui::ScrollArea::vertical().id_salt("log").auto_shrink([false, false]).show(ui, |ui| {
        if !running.is_empty() {
            widgets::card(ui, |ui| {
                widgets::section_icon(ui, Icon::PLAY, "Running now");
                for (run_id, name, trigger, ms) in &running {
                    widgets::split_row(
                        ui,
                        34.0,
                        |ui| {
                            ui.label(RichText::new(name).font(semibold(14.0)));
                            ui.label(RichText::new(format!("{trigger}  ·  {}", format_ms(*ms))).color(p.muted));
                        },
                        |ui| {
                            if widgets::small_button(ui, &Icon::STOP.with("Stop")).clicked() {
                                stop = Some(*run_id);
                            }
                        },
                    );
                }
            });
            ui.add_space(widgets::GAP);
        }
        widgets::card(ui, |ui| {
            widgets::split_row(
                ui,
                30.0,
                |ui| widgets::section_icon(ui, Icon::HISTORY, &format!("Recent runs ({})", entries.len())),
                |ui| {
                    if let Some(i) = widgets::segmented(ui, &["All", "Problems"], if app.logview.only_problems { 1 } else { 0 }) {
                        app.logview.only_problems = i == 1;
                    }
                },
            );
            if entries.is_empty() {
                widgets::empty_state(ui, Icon::HISTORY, p.accent, "Nothing has run yet", "Runs show up here with what started them and how they ended.");
            }
            egui::Grid::new("log-grid").num_columns(5).striped(true).spacing([16.0, 8.0]).show(ui, |ui| {
                for h in ["When", "Macro", "Started by", "Result", "Took"] {
                    ui.label(RichText::new(h).font(semibold(12.5)).color(p.muted));
                }
                ui.end_row();
                for (i, e) in entries.iter().enumerate() {
                    let problem = matches!(e.outcome, Outcome::Failed(_) | Outcome::Skipped(_));
                    if app.logview.only_problems && !problem {
                        continue;
                    }
                    ui.label(RichText::new(e.time.strftime("%d %b %H:%M:%S").to_string()).size(12.5).color(p.muted));
                    if super::bidi::needs_native(&e.name) {
                        super::bidi::label(ui, &e.name, 13.5, true, p.text);
                    } else {
                        ui.label(RichText::new(&e.name).font(semibold(13.5)));
                    }
                    ui.label(RichText::new(&e.trigger).size(12.5).color(p.muted));
                    let (color, icon) = match e.outcome {
                        Outcome::Done => (p.good, Icon::DONE),
                        Outcome::Stopped => (p.warn, Icon::STOP),
                        Outcome::Failed(_) => (p.danger, Icon::ERROR),
                        Outcome::Skipped(_) => (p.faint, Icon::INFO),
                    };
                    let label = e.outcome.label();
                    let short: String = label.chars().take(70).collect();
                    let resp = ui.label(RichText::new(icon.with(&short)).size(12.5).color(color));
                    let resp = if label.len() > short.len() { resp.on_hover_text(&label) } else { resp };
                    let _ = resp;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format_ms(e.ms)).size(12.5).color(p.muted));
                        if !e.output.is_empty() && widgets::small_button(ui, "Output").clicked() {
                            app.logview.open = if app.logview.open == Some(i) { None } else { Some(i) };
                        }
                    });
                    ui.end_row();
                    if app.logview.open == Some(i) {
                        ui.label("");
                        ui.vertical(|ui| {
                            for l in &e.output {
                                ui.label(RichText::new(l).monospace().size(12.5));
                            }
                        });
                        ui.end_row();
                    }
                }
            });
        });
        ui.add_space(8.0);
        widgets::hint(ui, "Only macro names and results are kept, never what was typed. Turn the log off in Settings.");
        ui.add_space(24.0);
    });
    if let Some(id) = stop {
        app.send(Cmd::StopRun(id));
    }
}
