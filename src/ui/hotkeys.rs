//! The Hotkeys page: every shortcut in one place, and the conflicts.

use super::app::{page_header, App, Tab};
use super::theme::{pal, semibold, Icon};
use super::widgets;
use crate::conflicts::{self, Conflict, Kind};
use crate::engine::Shared;
use crate::keys::PressKind;
use crate::model::{Scope, Trigger};
use crate::store::Data;
use eframe::egui::{self, RichText, Ui};

#[derive(Default)]
pub struct HotkeysPage {
    cache: Option<(u64, Vec<Conflict>)>,
    search: String,
}

impl HotkeysPage {
    pub fn conflicts(&mut self, data: &Data, gen: u64, shared: &Shared) -> &[Conflict] {
        if self.cache.as_ref().map(|c| c.0) != Some(gen) {
            let demo = shared.demo;
            let taken = move |c: &crate::keys::Chord| !demo && crate::win::registered_elsewhere(c);
            let list = conflicts::find(&data.library, &data.settings, &taken);
            self.cache = Some((gen, list));
        }
        &self.cache.as_ref().map(|c| c.1.as_slice()).unwrap_or(&[])
    }

    pub fn conflict_count(&mut self, data: &Data, gen: u64, shared: &Shared) -> usize {
        self.conflicts(data, gen, shared).len()
    }
}

struct Row {
    keys: String,
    what: String,
    kind: String,
    scope: String,
    on: bool,
    macro_id: Option<u64>,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    page_header(ui, "Hotkeys", "Every shortcut MacroForge listens for, and what clashes", |_| {});
    let list: Vec<Conflict> = app.hotkeys.conflicts(&app.data, app.gen, &app.shared).to_vec();
    let s = &app.data.settings;
    let lib = &app.data.library;
    let mut rows = vec![Row {
        keys: s.panic_key.clone(),
        what: "Stop every macro and the recorder".into(),
        kind: "Stop key".into(),
        scope: "Everywhere, always".into(),
        on: true,
        macro_id: None,
    }];
    if s.pause_stops {
        rows.push(Row {
            keys: "Pause".into(),
            what: "Stop every macro and the recorder".into(),
            kind: "Stop key".into(),
            scope: "Everywhere, always".into(),
            on: true,
            macro_id: None,
        });
    }
    if !s.picker_hotkey.trim().is_empty() {
        rows.push(Row {
            keys: s.picker_hotkey.clone(),
            what: "Open the snippet picker".into(),
            kind: "MacroForge".into(),
            scope: "Everywhere".into(),
            on: s.enabled && s.snippets_on,
            macro_id: None,
        });
    }
    if !s.toggle_hotkey.trim().is_empty() {
        rows.push(Row {
            keys: s.toggle_hotkey.clone(),
            what: "Switch MacroForge on or off".into(),
            kind: "MacroForge".into(),
            scope: "Everywhere".into(),
            on: true,
            macro_id: None,
        });
    }
    for m in &lib.macros {
        for t in &m.triggers {
            if let Trigger::Hotkey { hotkey } = t {
                if hotkey.keys.trim().is_empty() {
                    continue;
                }
                rows.push(Row {
                    keys: hotkey.describe(),
                    what: m.name.clone(),
                    kind: match hotkey.press {
                        PressKind::Press => "Macro".into(),
                        PressKind::DoubleTap => "Macro (double tap)".into(),
                        PressKind::Hold { ms } => format!("Macro (hold {ms} ms)"),
                    },
                    scope: m.scope.describe(),
                    on: s.enabled && s.hotkeys_on && m.enabled && lib.folder_active(&m.folder),
                    macro_id: Some(m.id),
                });
            }
        }
    }
    for r in &lib.remaps {
        rows.push(Row {
            keys: crate::keys::key_name(r.from),
            what: format!("Acts as {}", r.describe_to()),
            kind: "Remap".into(),
            scope: r.scope.describe(),
            on: s.enabled && s.remaps_on && r.enabled && lib.folder_active(""),
            macro_id: None,
        });
    }
    let _ = Scope::default();
    let mut open_macro = None;
    egui::ScrollArea::vertical().id_salt("hotkeys").auto_shrink([false, false]).show(ui, |ui| {
        widgets::card(ui, |ui| {
            if list.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(Icon::DONE.glyph()).size(18.0).color(p.good));
                    ui.label(RichText::new("No conflicts").font(semibold(15.0)));
                });
                widgets::hint(ui, "None of your hotkeys clash with each other, with Windows shortcuts, or with other running programs.");
            } else {
                widgets::section_icon(ui, Icon::WARNING, &format!("{} conflict{}", list.len(), if list.len() == 1 { "" } else { "s" }));
                for c in &list {
                    ui.add_space(4.0);
                    let color = match c.kind {
                        Kind::Duplicate | Kind::Reserved(_) => p.danger,
                        Kind::Windows(_) | Kind::OtherProgram => p.warn,
                    };
                    ui.horizontal(|ui| {
                        widgets::badge(
                            ui,
                            match c.kind {
                                Kind::Duplicate => "Same keys",
                                Kind::Windows(_) => "Windows shortcut",
                                Kind::OtherProgram => "Another program",
                                Kind::Reserved(_) => "Reserved",
                            },
                            color,
                        );
                        ui.add(egui::Label::new(c.describe()).wrap());
                    });
                }
                ui.add_space(4.0);
                widgets::hint(
                    ui,
                    "A hotkey on the same keys as a Windows shortcut takes it over while MacroForge runs. Shortcuts another program registered may stop working there. Use per-app hotkeys (Hotkeys work: Only in) to share keys between apps.",
                );
            }
        });
        ui.add_space(widgets::GAP);
        widgets::card(ui, |ui| {
            widgets::split_row(
                ui,
                30.0,
                |ui| widgets::section_icon(ui, Icon::KEYBOARD, &format!("All shortcuts ({})", rows.len())),
                |ui| {
                    super::common::line_edit(ui, "hk-search", &mut app.hotkeys.search, 220.0, "Search");
                },
            );
            let q = app.hotkeys.search.to_lowercase();
            egui::Grid::new("hk-grid").num_columns(4).striped(true).spacing([18.0, 8.0]).min_col_width(80.0).show(ui, |ui| {
                for h in ["Keys", "Does", "Kind", "Works"] {
                    ui.label(RichText::new(h).font(semibold(12.5)).color(p.muted));
                }
                ui.end_row();
                for r in rows.iter().filter(|r| q.is_empty() || r.keys.to_lowercase().contains(&q) || r.what.to_lowercase().contains(&q)) {
                    let color = if r.on { p.text } else { p.faint };
                    ui.label(RichText::new(&r.keys).font(semibold(13.5)).color(if r.on { p.accent } else { p.faint }));
                    let resp = if super::bidi::needs_native(&r.what) {
                        super::bidi::label(ui, &r.what, 13.5, false, color)
                    } else {
                        ui.label(RichText::new(&r.what).color(color))
                    };
                    if let Some(id) = r.macro_id {
                        if resp.interact(egui::Sense::click()).on_hover_text("Open the macro").clicked() {
                            open_macro = Some(id);
                        }
                    }
                    ui.label(RichText::new(&r.kind).size(12.5).color(p.muted));
                    ui.label(RichText::new(&r.scope).size(12.5).color(p.muted));
                    ui.end_row();
                }
            });
        });
        ui.add_space(widgets::GAP);
        widgets::card(ui, |ui| {
            egui::CollapsingHeader::new(RichText::new("Shortcuts Windows already uses").font(semibold(14.5))).id_salt("win-sc").show(ui, |ui| {
                widgets::hint(ui, "MacroForge warns when a hotkey takes one of these over. Win+L and Ctrl+Alt+Del always stay with Windows.");
                egui::Grid::new("win-grid").num_columns(4).spacing([18.0, 4.0]).show(ui, |ui| {
                    for (i, (k, what)) in crate::keys::WINDOWS_SHORTCUTS.iter().enumerate() {
                        ui.label(RichText::new(*k).font(semibold(13.0)));
                        ui.label(RichText::new(*what).size(12.5).color(p.muted));
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            });
        });
        ui.add_space(24.0);
    });
    if let Some(id) = open_macro {
        app.macros.selected = Some(id);
        app.macros.step = None;
        app.tab = Tab::Macros;
    }
}
