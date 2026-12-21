//! The Run log page: what is running now and what ran.

use super::app::{page_header, App};
use super::theme::{pal, semibold, Icon};
use super::widgets;
use crate::engine::{lock, Cmd};
use crate::model::format_ms;
use crate::runlog::{Filter, Kind, Outcome};
use eframe::egui::{self, RichText, Ui};

#[derive(Default)]
pub struct LogPage {
    only_problems: bool,
    pub filter: Filter,
    open: Option<usize>,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    let mut clear = false;
    page_header(ui, "Run log", "Which macros, snippets and remaps ran, what started them and how they ended", |ui| {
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
                    if let Some(i) = widgets::segmented(ui, &["Any result", "Problems"], if app.logview.only_problems { 1 } else { 0 }) {
                        app.logview.only_problems = i == 1;
                    }
                    ui.add_space(8.0);
                    let labels: Vec<&str> = Filter::ALL.iter().map(|f| f.label()).collect();
                    let current = Filter::ALL.iter().position(|f| *f == app.logview.filter).unwrap_or(0);
                    if let Some(i) = widgets::segmented(ui, &labels, current) {
                        app.logview.filter = Filter::ALL[i];
                    }
                },
            );
            if entries.is_empty() {
                widgets::empty_state(ui, Icon::HISTORY, p.accent, "Nothing has run yet", "Macros, snippets and remaps show up here with what started them and how they ended.");
            } else if !entries.iter().any(|e| app.logview.filter.shows(e, app.logview.only_problems)) {
                widgets::empty_state(ui, Icon::HISTORY, p.accent, "Nothing to show", "Nothing in the log matches this filter.");
            }
            egui::Grid::new("log-grid").num_columns(5).striped(true).spacing([14.0, 8.0]).show(ui, |ui| {
                for h in ["When", "Name", "Started by", "Result", "Took"] {
                    ui.label(RichText::new(h).font(semibold(12.5)).color(p.muted));
                }
                ui.end_row();
                for (i, e) in entries.iter().enumerate() {
                    if !app.logview.filter.shows(e, app.logview.only_problems) {
                        continue;
                    }
                    ui.label(RichText::new(e.when()).size(12.5).color(p.muted));
                    let title = e.title();
                    ui.horizontal(|ui| {
                        if e.kind != Kind::Macro {
                            ui.label(RichText::new(e.kind.label()).size(11.0).color(p.faint));
                        }
                        if super::bidi::needs_native(&title) {
                            super::bidi::label(ui, &title, 13.5, true, p.text);
                        } else {
                            ui.label(RichText::new(&title).font(semibold(13.5)));
                        }
                    });
                    ui.label(RichText::new(&e.trigger).size(12.5).color(p.muted));
                    let (color, icon) = match e.outcome {
                        Outcome::Done => (p.good, Icon::DONE),
                        Outcome::Stopped => (p.warn, Icon::STOP),
                        Outcome::Failed(_) => (p.danger, Icon::ERROR),
                        Outcome::Skipped(_) => (p.faint, Icon::INFO),
                    };
                    let label = e.outcome.label();
                    // Long reasons are cut so that the Took column stays in view; the whole text is in the tooltip.
                    let short: String = if label.chars().count() > 46 {
                        label.chars().take(45).chain(std::iter::once('…')).collect()
                    } else {
                        label.clone()
                    };
                    let resp = ui.label(RichText::new(icon.with(&short)).size(12.5).color(color));
                    let resp = if short != label { resp.on_hover_text(&label) } else { resp };
                    let _ = resp;
                    ui.horizontal(|ui| {
                        let took = if e.kind == Kind::Macro { format_ms(e.ms) } else { "—".into() };
                        ui.label(RichText::new(took).size(12.5).color(p.muted));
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
        widgets::hint(
            ui,
            "Only names and results are kept, never what was typed: a snippet by its name, a remap by its own keys. Uses less than a minute apart are counted in one line. Turn the log, or remap use, off in Settings.",
        );
        ui.add_space(24.0);
    });
    if let Some(id) = stop {
        app.send(Cmd::StopRun(id));
    }
}
