//! Pieces shared by several pages: shortcut fields and key capture, where
//! something applies (scope), window choosers and right-to-left aware text.

use super::app::App;
use super::theme::{pal, pal_ctx, semibold, Icon};
use super::widgets;
use crate::keys::{parse_chord, parse_key, parse_sequence, Hotkey};
use crate::model::{RemapFrom, RemapTo, Scope, ScopeMode, Step, Trigger, WindowMatch};
use crate::win::hook::CaptureKind;
use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};

/// Where a captured shortcut goes.
#[derive(Clone, Debug, PartialEq)]
pub enum CaptureTarget {
    Trigger { macro_id: u64, index: usize },
    StepKeys { macro_id: u64, index: usize },
    StepKey { macro_id: u64, index: usize },
    RemapFrom(u64),
    RemapToKey(u64),
    RemapToShortcut(u64),
    Panic,
    Picker,
    Toggle,
}

impl CaptureTarget {
    pub fn kind(&self) -> CaptureKind {
        match self {
            CaptureTarget::RemapToKey(_) | CaptureTarget::StepKey { .. } => CaptureKind::Key,
            _ => CaptureKind::Chord,
        }
    }
}

pub struct Capture {
    pub target: CaptureTarget,
}

pub fn apply_capture(app: &mut App, target: &CaptureTarget, text: &str) {
    let lib = &mut app.data.library;
    let s = &mut app.data.settings;
    match target {
        CaptureTarget::Trigger { macro_id, index } => {
            if let Some(Trigger::Hotkey { hotkey }) = lib
                .macros
                .iter_mut()
                .find(|m| m.id == *macro_id)
                .and_then(|m| m.triggers.get_mut(*index))
            {
                hotkey.keys = text.to_string();
            }
        }
        CaptureTarget::StepKeys { macro_id, index } => {
            if let Some(Step::SendKeys { keys }) = lib
                .macros
                .iter_mut()
                .find(|m| m.id == *macro_id)
                .and_then(|m| m.steps.get_mut(*index))
            {
                if keys.trim().is_empty() {
                    *keys = text.to_string();
                } else {
                    keys.push_str(", ");
                    keys.push_str(text);
                }
            }
        }
        CaptureTarget::StepKey { macro_id, index } => {
            if let (Some(Step::Key { key, .. }), Some(k)) = (
                lib.macros
                    .iter_mut()
                    .find(|m| m.id == *macro_id)
                    .and_then(|m| m.steps.get_mut(*index)),
                parse_key(text),
            ) {
                *key = k;
            }
        }
        CaptureTarget::RemapFrom(id) => {
            if let (Some(r), Ok(f)) = (lib.remaps.iter_mut().find(|r| r.id == *id), RemapFrom::parse(text)) {
                r.from = f;
            }
        }
        CaptureTarget::RemapToKey(id) => {
            if let (Some(r), Some(k)) = (lib.remaps.iter_mut().find(|r| r.id == *id), parse_key(text)) {
                r.to = RemapTo::Key(k);
            }
        }
        CaptureTarget::RemapToShortcut(id) => {
            if let Some(r) = lib.remaps.iter_mut().find(|r| r.id == *id) {
                r.to = RemapTo::Shortcut(text.to_string());
            }
        }
        CaptureTarget::Panic => {
            if parse_chord(text).is_ok() {
                s.panic_key = text.to_string();
            }
        }
        CaptureTarget::Picker => s.picker_hotkey = text.to_string(),
        CaptureTarget::Toggle => s.toggle_hotkey = text.to_string(),
    }
}

/// The dialog shown while MacroForge waits for a shortcut.
pub fn capture_overlay(app: &mut App, ctx: &egui::Context) {
    if app.capture.is_none() {
        return;
    }
    let p = pal_ctx(ctx);
    let mut cancel = false;
    let key_only = app.capture.as_ref().map(|c| c.target.kind() == CaptureKind::Key).unwrap_or(false);
    let remap_from = app.capture.as_ref().is_some_and(|c| matches!(c.target, CaptureTarget::RemapFrom(_)));
    egui::Modal::new(egui::Id::new("capture"))
        .frame(widgets::modal_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(Icon::KEYBOARD.glyph()).size(34.0).color(p.accent));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(if key_only {
                        "Press the key"
                    } else if remap_from {
                        "Press the key or shortcut"
                    } else {
                        "Press the shortcut"
                    })
                    .font(semibold(19.0)),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(if key_only {
                        "Any key or mouse button (except the left and right buttons)."
                    } else if remap_from {
                        "One key, or a key with Ctrl, Alt, Shift or Win. The Copilot key works too: Windows receives it as Win+Shift+F23."
                    } else {
                        "Hold the modifiers (Ctrl, Alt, Shift, Win) and press a key, or press a modifier alone. Mouse side buttons and the wheel work too."
                    })
                    .color(p.muted),
                );
                ui.add_space(6.0);
                ui.label(RichText::new("Esc cancels").size(12.0).color(p.faint));
                ui.add_space(10.0);
                if widgets::ghost_button(ui, "Cancel").clicked() {
                    cancel = true;
                }
            });
        });
    if cancel {
        app.cancel_capture();
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
}

pub enum FieldAction {
    None,
    Capture,
}

/// A shortcut text box with a "Press keys" button. Shows what is wrong with
/// the text, if anything.
pub fn hotkey_field(ui: &mut Ui, id: &str, text: &mut String, width: f32, sequence: bool) -> (bool, FieldAction) {
    let p = pal(ui);
    let mut changed = false;
    let mut action = FieldAction::None;
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(text)
                .id_salt(id)
                .desired_width(width)
                .hint_text(if sequence { "e.g. Ctrl+Alt+N or Ctrl+K, Ctrl+C" } else { "e.g. Ctrl+Alt+N" }),
        );
        changed |= r.changed();
        if widgets::small_button(ui, &Icon::KEYBOARD.with("Press keys"))
            .on_hover_text("Press the shortcut instead of typing it")
            .clicked()
        {
            action = FieldAction::Capture;
        }
    });
    if !text.trim().is_empty() {
        let err = if sequence {
            parse_sequence(text).err()
        } else {
            parse_chord(text).err()
        };
        if let Some(e) = err {
            ui.label(RichText::new(e).size(12.0).color(p.danger));
        }
    }
    (changed, action)
}

/// What a hotkey trigger is pressed like: press, double tap or hold.
pub fn press_kind(ui: &mut Ui, h: &mut Hotkey) -> bool {
    use crate::keys::PressKind;
    let mut changed = false;
    let current = match h.press {
        PressKind::Press => 0,
        PressKind::DoubleTap => 1,
        PressKind::Hold { .. } => 2,
    };
    ui.horizontal(|ui| {
        if let Some(i) = widgets::segmented(ui, &["Press", "Double tap", "Hold"], current) {
            h.press = match i {
                0 => PressKind::Press,
                1 => PressKind::DoubleTap,
                _ => PressKind::Hold { ms: 500 },
            };
            changed = true;
        }
        if let PressKind::Hold { ms } = &mut h.press {
            changed |= ui
                .add(egui::DragValue::new(ms).range(150..=5000).speed(10).suffix(" ms"))
                .changed();
        }
        changed |= widgets::checkbox(ui, &mut h.pass_through, "Also send the keys to the app")
            .on_hover_text("Normally the shortcut is swallowed; with this the app sees it too.")
            .changed();
    });
    changed
}

/// Where something works: everywhere, only in some apps, or everywhere except some.
pub fn scope_editor(ui: &mut Ui, id: &str, scope: &mut Scope, running: &[String]) -> bool {
    let p = pal(ui);
    let mut changed = false;
    let current = match scope.mode {
        ScopeMode::Everywhere => 0,
        ScopeMode::OnlyIn => 1,
        ScopeMode::NotIn => 2,
    };
    if let Some(i) = widgets::segmented(ui, &["Everywhere", "Only in", "Everywhere except"], current) {
        scope.mode = [ScopeMode::Everywhere, ScopeMode::OnlyIn, ScopeMode::NotIn][i];
        changed = true;
    }
    if scope.mode != ScopeMode::Everywhere {
        let mut text = scope.apps.join(", ");
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id_salt(("apps", id))
                    .desired_width((ui.available_width() - 190.0).max(160.0))
                    .hint_text("notepad.exe, title:Invoice"),
            );
            if r.changed() {
                scope.apps = text.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                changed = true;
            }
            egui::ComboBox::from_id_salt(("add-app", id))
                .width(170.0)
                .selected_text("Add a running app")
                .show_ui(ui, |ui| {
                    for a in running {
                        if ui.selectable_label(false, a).clicked() && !scope.apps.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                            scope.apps.push(a.clone());
                            changed = true;
                        }
                    }
                });
        });
        ui.label(
            RichText::new("Program names (notepad.exe), or title: and part of a window title. title:/…/ is a regular expression.")
                .size(12.0)
                .color(p.muted),
        );
    }
    changed
}

/// Chooses a window: the one in front, by title, by program, or by a pattern.
pub fn window_match(ui: &mut Ui, id: &str, w: &mut WindowMatch) -> bool {
    let mut changed = false;
    let (mut kind, mut value) = match w {
        WindowMatch::Active => (0, String::new()),
        WindowMatch::Title(t) => (1, t.clone()),
        WindowMatch::Program(t) => (2, t.clone()),
        WindowMatch::TitleRegex(t) => (3, t.clone()),
    };
    ui.horizontal(|ui| {
        let labels = ["The window in front", "Title contains", "Program", "Title matches pattern"];
        egui::ComboBox::from_id_salt(("wm", id))
            .width(190.0)
            .selected_text(labels[kind])
            .show_ui(ui, |ui| {
                for (i, l) in labels.iter().enumerate() {
                    changed |= ui.selectable_value(&mut kind, i, *l).changed();
                }
            });
        if kind != 0 {
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut value)
                        .id_salt(("wmv", id))
                        .desired_width(ui.available_width().min(320.0))
                        .hint_text(match kind {
                            1 => "Untitled - Notepad",
                            2 => "notepad.exe",
                            _ => "^Invoice \\d+",
                        }),
                )
                .changed();
        }
    });
    if changed {
        *w = match kind {
            0 => WindowMatch::Active,
            1 => WindowMatch::Title(value),
            2 => WindowMatch::Program(value),
            _ => WindowMatch::TitleRegex(value),
        };
    }
    changed
}

/// A one-line text box that shows Kurdish and Arabic properly.
pub fn line_edit(ui: &mut Ui, id: impl std::hash::Hash, text: &mut String, width: f32, hint: &str) -> bool {
    let p = pal(ui);
    let hint = hint.to_string();
    let out = super::bidi::show_edit(ui, text, 14.0, p.text, |e| e.id_salt(id).desired_width(width).hint_text(hint));
    out.response.changed()
}

/// A label that shows Kurdish and Arabic properly.
pub fn text_label(ui: &mut Ui, text: &str, size: f32, bold: bool, color: Color32) -> egui::Response {
    super::bidi::label(ui, text, size, bold, color)
}

/// A small titled block inside a card.
pub fn field_label(ui: &mut Ui, text: &str) {
    let p = pal(ui);
    ui.label(RichText::new(text).size(12.5).color(p.muted));
}

/// A tinted note box (warnings and explanations).
pub fn note(ui: &mut Ui, icon: Icon, color: Color32, text: &str) {
    let p = pal(ui);
    Frame::new()
        .fill(color.gamma_multiply(0.10))
        .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon.glyph()).color(color));
                ui.add(egui::Label::new(RichText::new(text).size(13.0).color(p.text)).wrap());
            });
        });
}

/// Program names of the windows that are open now (for "add a running app").
pub fn running_apps(demo: bool) -> Vec<String> {
    if demo {
        return ["chrome.exe", "code.exe", "excel.exe", "explorer.exe", "notepad.exe", "outlook.exe", "skyforge.exe", "winword.exe"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    }
    let mut v: Vec<String> = crate::win::windows::windows().into_iter().map(|w| w.exe.to_lowercase()).filter(|e| !e.is_empty()).collect();
    v.sort();
    v.dedup();
    v
}
