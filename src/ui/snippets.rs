//! The Text snippets page: abbreviations that turn into text as you type.

use super::app::{page_header, App};
use super::common::{self, field_label, line_edit, note, scope_editor};
use super::theme::{pal, regular, semibold, Icon};
use super::widgets;
use crate::model::*;
use eframe::egui::{self, vec2, CornerRadius, Id, Rect, RichText, Sense, Ui};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Default)]
pub struct SnippetsPage {
    pub selected: Option<u64>,
    search: String,
    confirm_delete: Option<u64>,
    apps: Vec<String>,
    apps_at: Option<Instant>,
}

impl SnippetsPage {
    pub fn select_first(&mut self, d: &crate::store::Data) {
        self.selected = d.library.snippets.first().map(|s| s.id);
    }
}

/// The text as it would be typed now (fill-in fields take their suggested values).
pub fn preview(lib: &Library, text: &str, now: chrono::NaiveDateTime) -> String {
    let snippet = |abbr: &str| crate::runner::snippet_text(lib, abbr);
    let mut fields = HashMap::new();
    for f in crate::template::fields(text, &snippet) {
        let v = if f.default.is_empty() { f.options.first().cloned().unwrap_or_default() } else { f.default.clone() };
        fields.insert(f.name.clone(), v);
    }
    let vars = HashMap::new();
    let env = crate::template::Env {
        now,
        clipboard: &|| "copied text".to_string(),
        vars: &vars,
        snippet: &snippet,
        fields: &fields,
        random_seed: 7,
    };
    let r = crate::template::render(text, &env);
    match r.cursor_back {
        Some(n) => {
            let chars: Vec<char> = r.text.chars().collect();
            let at = chars.len().saturating_sub(n);
            format!("{}|{}", chars[..at].iter().collect::<String>(), chars[at..].iter().collect::<String>())
        }
        None => r.text,
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    if app.snippets.apps_at.is_none_or(|t| t.elapsed().as_secs() > 5) {
        app.snippets.apps = common::running_apps(app.demo);
        app.snippets.apps_at = Some(Instant::now());
    }
    let picker = app.data.settings.picker_hotkey.clone();
    page_header(
        ui,
        "Text snippets",
        &format!("Type an abbreviation and it becomes the full text. {picker} opens a searchable list."),
        |ui| {
            if widgets::primary_button(ui, &Icon::ADD.with("New snippet"), true).clicked() {
                let id = app.data.library.new_id();
                let n = app.data.library.snippets.len() + 1;
                let mut abbr = format!(";new{n}");
                while app.data.library.snippets.iter().any(|s| s.abbr == abbr) {
                    abbr.push('x');
                }
                app.data.library.snippets.push(Snippet::new(id, &abbr, ""));
                app.snippets.selected = Some(id);
                app.changed();
            }
        },
    );
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(300.0, height), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(height);
            list(app, ui);
        });
        ui.add_space(widgets::GAP);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), height), egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("snippet-editor").auto_shrink([false, false]).show(ui, |ui| {
                editor(app, ui);
            });
        });
    });
    if let Some(id) = app.snippets.confirm_delete {
        let mut close = false;
        let modal = egui::Modal::new(Id::new("delete-snippet")).frame(widgets::modal_frame(ui.ctx())).show(ui.ctx(), |ui| {
            ui.set_width(360.0);
            ui.label(RichText::new("Delete this snippet?").font(semibold(18.0)));
            ui.add_space(10.0);
            widgets::button_row(ui, |ui| {
                if widgets::primary_button(ui, "Delete", true).clicked() {
                    app.data.library.snippets.retain(|s| s.id != id);
                    app.snippets.selected = app.data.library.snippets.first().map(|s| s.id);
                    app.changed();
                    close = true;
                }
                if widgets::ghost_button(ui, "Keep it").clicked() {
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            app.snippets.confirm_delete = None;
        }
    }
    let _ = p;
}

fn list(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    widgets::card(ui, |ui| {
        ui.set_min_height(ui.available_height() - 34.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(Icon::SEARCH.glyph()).color(p.faint));
            line_edit(ui, "snippet-search", &mut app.snippets.search, ui.available_width(), "Search snippets");
        });
        ui.add_space(4.0);
        let q = app.snippets.search.to_lowercase();
        let lib = &app.data.library;
        let mut folders: Vec<String> = lib.snippets.iter().map(|s| s.folder.trim().to_string()).collect();
        folders.sort_by_key(|f| (!f.is_empty(), f.to_lowercase()));
        folders.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("snippet-list").auto_shrink([false, false]).show(ui, |ui| {
            for folder in &folders {
                let items: Vec<&Snippet> = lib
                    .snippets
                    .iter()
                    .filter(|s| s.folder.trim().eq_ignore_ascii_case(folder))
                    .filter(|s| {
                        q.is_empty() || s.abbr.to_lowercase().contains(&q) || s.label.to_lowercase().contains(&q) || s.text.to_lowercase().contains(&q)
                    })
                    .collect();
                if items.is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(Icon::FOLDER.glyph()).size(12.0).color(p.faint));
                    ui.label(RichText::new(if folder.is_empty() { "Main" } else { folder }).font(semibold(12.5)).color(p.muted));
                    if !lib.folder_active(folder) {
                        widgets::badge(ui, "off in this profile", p.faint);
                    }
                });
                for s in items {
                    let sel = app.snippets.selected == Some(s.id);
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                    if sel {
                        ui.painter().rect_filled(rect, CornerRadius::same(8), p.selected);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(8), p.hover);
                    }
                    let on = s.enabled && lib.folder_active(&s.folder);
                    let top = Rect::from_min_max(rect.min + vec2(12.0, 5.0), egui::pos2(rect.right() - 8.0, rect.top() + 24.0));
                    let abbr_color = if on { p.accent } else { p.faint };
                    if super::bidi::needs_native(&s.abbr) {
                        super::bidi::paint(ui, top, &s.abbr, 14.0, true, abbr_color, false);
                    } else {
                        widgets::text_in(ui, top, &s.abbr, semibold(14.0), abbr_color);
                    }
                    let sub = if s.label.is_empty() { s.text.replace(['\r', '\n'], " ") } else { s.label.clone() };
                    let bottom = Rect::from_min_max(rect.min + vec2(12.0, 25.0), rect.max - vec2(8.0, 4.0));
                    if super::bidi::needs_native(&sub) {
                        super::bidi::paint(ui, bottom, &sub, 12.0, false, p.faint, false);
                    } else {
                        widgets::text_in(ui, bottom, &sub, regular(12.0), p.faint);
                    }
                    if resp.clicked() {
                        clicked = Some(s.id);
                    }
                }
            }
            if lib.snippets.is_empty() {
                widgets::empty_state(ui, Icon::SNIPPET, p.accent, "No snippets yet", "Make one for your address, signature or any text you type often.");
            }
        });
        if let Some(id) = clicked {
            app.snippets.selected = Some(id);
        }
    });
}

fn editor(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    let Some(idx) = app.snippets.selected.and_then(|id| app.data.library.snippets.iter().position(|s| s.id == id)) else {
        widgets::card(ui, |ui| {
            widgets::empty_state(ui, Icon::SNIPPET, p.accent, "Choose a snippet", "Or make a new one.");
        });
        return;
    };
    let now = if app.demo { crate::demo::now() } else { chrono::Local::now().naive_local() };
    let lib_copy = app.data.library.clone();
    let apps = app.snippets.apps.clone();
    let mut changed = false;
    let mut delete = false;
    let s = &mut app.data.library.snippets[idx];
    let sid = s.id;
    let clash = lib_copy.snippets.iter().any(|o| o.id != sid && o.enabled && s.enabled && o.abbr == s.abbr);
    let prefix = lib_copy
        .snippets
        .iter()
        .find(|o| o.id != sid && o.enabled && s.enabled && !s.abbr.is_empty() && o.abbr.len() < s.abbr.len() && s.abbr.starts_with(&o.abbr) && o.when == ExpandWhen::Immediately)
        .map(|o| o.abbr.clone());

    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            field_label(ui, "Abbreviation");
            changed |= line_edit(ui, ("abbr", sid), &mut s.abbr, 150.0, ";addr");
            field_label(ui, "Name");
            changed |= line_edit(ui, ("label", sid), &mut s.label, (ui.available_width() - 160.0).max(120.0), "Home address");
            widgets::button_row(ui, |ui| {
                if widgets::icon_button(ui, Icon::DELETE, "Delete this snippet").clicked() {
                    delete = true;
                }
                if widgets::toggle(ui, s.enabled, true).on_hover_text("Switch this snippet on or off").clicked() {
                    s.enabled = !s.enabled;
                    changed = true;
                }
            });
        });
        if clash {
            ui.label(RichText::new(Icon::WARNING.with("Another snippet uses the same abbreviation.")).size(12.5).color(p.danger));
        }
        if let Some(o) = prefix {
            ui.label(
                RichText::new(Icon::WARNING.with(&format!("\"{o}\" expands first, so this one never will. Make one expand at the end of a word instead.")))
                    .size(12.5)
                    .color(p.warn),
            );
        }
        ui.horizontal(|ui| {
            field_label(ui, "Folder");
            changed |= ui.add(egui::TextEdit::singleline(&mut s.folder).id_salt(("sf", sid)).desired_width(160.0).hint_text("Main")).changed();
        });
    });
    ui.add_space(widgets::GAP);
    widgets::card(ui, |ui| {
        widgets::split_row(
            ui,
            30.0,
            |ui| widgets::section_icon(ui, Icon::TEXT, "Becomes"),
            |ui| {
                egui::ComboBox::from_id_salt(("ins", sid)).width(210.0).selected_text("Insert a placeholder").show_ui(ui, |ui| {
                    for (label, token) in crate::template::INSERTABLE {
                        if ui.selectable_label(false, *label).clicked() {
                            s.text.push_str(token);
                            changed = true;
                        }
                    }
                });
            },
        );
        changed |= ui
            .add(egui::TextEdit::multiline(&mut s.text).id_salt(("st", sid)).desired_width(f32::INFINITY).desired_rows(6))
            .changed();
        ui.add_space(6.0);
        field_label(ui, "Preview");
        let shown = preview(&lib_copy, &s.text, now);
        egui::Frame::new().fill(p.hover).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in shown.lines().take(10) {
                if super::bidi::needs_native(line) {
                    super::bidi::label(ui, line, 14.0, false, p.text);
                } else {
                    ui.label(RichText::new(line).size(14.0));
                }
            }
            if shown.is_empty() {
                ui.label(RichText::new("(empty)").color(p.faint));
            }
        });
        widgets::hint(
            ui,
            "{field:Name} and {choice:Name=A|B} ask before typing. {cursor} leaves the caret there. {snippet:;abbr} puts another snippet inside. | in the preview marks the caret.",
        );
    });
    ui.add_space(widgets::GAP);
    widgets::card(ui, |ui| {
        widgets::section_icon(ui, Icon::SETTINGS, "How it expands");
        widgets::setting_row_w(ui, "Expand", "", 380.0, |ui| {
            let cur = if s.when == ExpandWhen::Immediately { 1 } else { 0 };
            if let Some(i) = widgets::segmented(ui, &["At the end of a word", "As soon as typed"], cur) {
                s.when = if i == 1 { ExpandWhen::Immediately } else { ExpandWhen::WordEnd };
                changed = true;
            }
        });
        widgets::setting_row_w(ui, "Put it in by", "Pasting is faster for long text; the clipboard is restored.", 380.0, |ui| {
            let cur = if s.method == TypeMethod::Paste { 1 } else { 0 };
            if let Some(i) = widgets::segmented(ui, &["Pasting", "Typing"], 1 - cur) {
                s.method = if i == 0 { TypeMethod::Paste } else { TypeMethod::Type };
                changed = true;
            }
        });
        widgets::setting_row(ui, "Match the case", ";Addr gives Text, ;ADDR gives TEXT", |ui| {
            if widgets::toggle(ui, s.match_case, true).clicked() {
                s.match_case = !s.match_case;
                changed = true;
            }
        });
        widgets::setting_row(ui, "Also inside words", "Off: only after a space or at the start", |ui| {
            if widgets::toggle(ui, s.inside_words, true).clicked() {
                s.inside_words = !s.inside_words;
                changed = true;
            }
        });
        ui.add_space(4.0);
        field_label(ui, "Works");
        changed |= scope_editor(ui, &format!("sscope-{sid}"), &mut s.scope, &apps);
    });
    ui.add_space(widgets::GAP);
    note(
        ui,
        Icon::INFO,
        p.info,
        "Snippets work in every keyboard layout, Kurdish and Arabic included: MacroForge reads the characters you type, not the keys, and types the result as text. They do not work in windows that run as administrator unless MacroForge does too.",
    );
    ui.add_space(24.0);
    if changed {
        app.changed();
    }
    if delete {
        app.snippets.confirm_delete = Some(sid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_fills_fields_and_marks_the_caret() {
        let mut lib = Library::default();
        lib.snippets.push(Snippet::new(1, ";sig", "Alex"));
        let now = crate::demo::now();
        assert_eq!(preview(&lib, "Hi {field:Name=Sam}, {snippet:;sig}", now), "Hi Sam, Alex");
        assert_eq!(preview(&lib, "<b>{cursor}</b>", now), "<b>|</b>");
        assert_eq!(preview(&lib, "{choice:T=10:00|14:00}", now), "10:00");
    }
}
