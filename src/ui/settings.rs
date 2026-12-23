//! The Settings page.

use super::app::{page_header, App};
use super::common::{hotkey_field, line_edit, note, CaptureTarget, FieldAction};
use super::theme::{pal, semibold, Icon};
use super::widgets;
use crate::model::Profile;
use crate::store::ThemeChoice;
use eframe::egui::{self, RichText, Ui};

#[derive(Default)]
pub struct SettingsPage {
    new_profile: String,
}

fn switch(ui: &mut Ui, value: &mut bool, changed: &mut bool) {
    if widgets::toggle(ui, *value, true).clicked() {
        *value = !*value;
        *changed = true;
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = pal(ui);
    let mut changed = false;
    let mut capture = None;
    let mut about = false;
    page_header(ui, "Settings", "Switches, keys, profiles, import and export", |ui| {
        if widgets::ghost_button(ui, &Icon::INFO.with("About")).clicked() {
            about = true;
        }
    });
    let folders = app.data.library.folders();
    egui::ScrollArea::vertical().id_salt("settings").auto_shrink([false, false]).show(ui, |ui| {
        let s = &mut app.data.settings;
        widgets::card(ui, |ui| {
            widgets::section_icon(ui, Icon::POWER, "What is on");
            widgets::setting_row(ui, "MacroForge", "The master switch. Also in the tray menu.", |ui| switch(ui, &mut s.enabled, &mut changed));
            widgets::setting_row(ui, "Hotkeys", "Macros started by keys and mouse buttons", |ui| switch(ui, &mut s.hotkeys_on, &mut changed));
            widgets::setting_row(ui, "Text snippets", "Abbreviations that expand as you type", |ui| switch(ui, &mut s.snippets_on, &mut changed));
            widgets::setting_row(ui, "Key remapping", "", |ui| switch(ui, &mut s.remaps_on, &mut changed));
            widgets::setting_row(ui, "Triggers", "Apps, times, idle, USB drives, the clipboard, the network and folders", |ui| {
                switch(ui, &mut s.triggers_on, &mut changed)
            });
        });
        ui.add_space(widgets::GAP);
        widgets::card(ui, |ui| {
            widgets::section_icon(ui, Icon::KEYBOARD, "MacroForge's own keys");
            ui.label(RichText::new("Stop key").font(semibold(14.0)));
            widgets::hint(ui, "Stops every running macro and the recorder. It always works, even when MacroForge is paused, and is never remapped.");
            let (c, a) = hotkey_field(ui, "panic", &mut s.panic_key, 220.0, false);
            changed |= c;
            if let FieldAction::Capture = a {
                capture = Some(CaptureTarget::Panic);
            }
            if crate::keys::parse_chord(&s.panic_key).is_err() {
                ui.label(RichText::new("Until this is valid, Ctrl+Alt+Esc and Pause stop macros.").size(12.0).color(p.warn));
            }
            widgets::setting_row(ui, "The Pause key stops macros too", "", |ui| switch(ui, &mut s.pause_stops, &mut changed));
            ui.add_space(6.0);
            ui.label(RichText::new("Snippet picker").font(semibold(14.0)));
            widgets::hint(ui, "Opens a searchable list of your snippets wherever you are typing. Leave empty for none.");
            let (c, a) = hotkey_field(ui, "picker", &mut s.picker_hotkey, 220.0, true);
            changed |= c;
            if let FieldAction::Capture = a {
                capture = Some(CaptureTarget::Picker);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("On / off").font(semibold(14.0)));
            widgets::hint(ui, "Switches MacroForge on and off from anywhere, e.g. before a game. Leave empty for none.");
            let (c, a) = hotkey_field(ui, "toggle", &mut s.toggle_hotkey, 220.0, false);
            changed |= c;
            if let FieldAction::Capture = a {
                capture = Some(CaptureTarget::Toggle);
            }
        });
        ui.add_space(widgets::GAP);
        widgets::card(ui, |ui| {
            widgets::section_icon(ui, Icon::SETTINGS, "General");
            widgets::setting_row_w(ui, "Theme", "", 300.0, |ui| {
                let cur = match s.theme {
                    ThemeChoice::System => 2,
                    ThemeChoice::Light => 1,
                    ThemeChoice::Dark => 0,
                };
                if let Some(i) = widgets::segmented(ui, &["Dark", "Light", "Like Windows"], cur) {
                    s.theme = [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::System][i];
                    changed = true;
                }
            });
            widgets::setting_row(ui, "Start with Windows", "In the notification area, without opening this window", |ui| {
                switch(ui, &mut s.start_with_windows, &mut changed)
            });
            widgets::setting_row(ui, "Closing the window keeps MacroForge running", "In the notification area; quit from its menu", |ui| {
                switch(ui, &mut s.close_to_tray, &mut changed)
            });
            widgets::setting_row(ui, "Tell me when a macro fails", "A notification with the step and the reason", |ui| switch(ui, &mut s.notify_errors, &mut changed));
            widgets::setting_row(ui, "Keep a run log", "Macros and snippets by name and result, never typed text", |ui| switch(ui, &mut s.log_runs, &mut changed));
            let log_runs = s.log_runs;
            widgets::setting_row(ui, "Log remap use", "Which remap was pressed and how often, never other keys", |ui| {
                if widgets::toggle(ui, s.log_remaps && log_runs, log_runs).clicked() {
                    s.log_remaps = !s.log_remaps;
                    changed = true;
                }
            });
        });
        ui.add_space(widgets::GAP);

        // Profiles.
        let lib = &mut app.data.library;
        widgets::card(ui, |ui| {
            widgets::section_icon(ui, Icon::FOLDER, "Profiles");
            widgets::hint(ui, "A profile switches folders of macros and snippets on together (remaps are always on), e.g. Work or Gaming. Choose the active one at the top of the window or in the tray menu.");
            let mut remove = None;
            for (i, prof) in lib.profiles.iter_mut().enumerate() {
                ui.add_space(4.0);
                widgets::divider(ui);
                ui.add_space(4.0);
                let active = lib.active_profile == prof.name;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&prof.name).font(semibold(14.0)));
                    if active {
                        widgets::badge(ui, "active", p.good);
                    }
                    if i > 0 {
                        widgets::button_row(ui, |ui| {
                            if widgets::icon_button(ui, Icon::DELETE, "Delete this profile").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                });
                match &mut prof.folders {
                    None => widgets::hint(ui, "Every folder."),
                    Some(list) => {
                        ui.horizontal_wrapped(|ui| {
                            for f in &folders {
                                let on = list.iter().any(|x| x.eq_ignore_ascii_case(f));
                                if widgets::chip(ui, if f.is_empty() { "Main" } else { f }, on).clicked() {
                                    if on {
                                        list.retain(|x| !x.eq_ignore_ascii_case(f));
                                    } else {
                                        list.push(f.clone());
                                    }
                                    changed = true;
                                }
                            }
                        });
                    }
                }
            }
            if let Some(i) = remove {
                let name = lib.profiles.remove(i).name;
                if lib.active_profile == name {
                    lib.active_profile = crate::model::default_profile_name();
                }
                changed = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                line_edit(ui, "new-profile", &mut app.settings.new_profile, 220.0, "New profile name");
                let name = app.settings.new_profile.trim().to_string();
                let ok = !name.is_empty() && !lib.profiles.iter().any(|p| p.name.eq_ignore_ascii_case(&name));
                if widgets::ghost_button_enabled(ui, &Icon::ADD.with("Add profile"), ok).clicked() {
                    lib.profiles.push(Profile {
                        name,
                        folders: Some(vec![String::new()]),
                    });
                    app.settings.new_profile.clear();
                    changed = true;
                }
            });
        });
        ui.add_space(widgets::GAP);

        // Import and export.
        widgets::card(ui, |ui| {
            widgets::section_icon(ui, Icon::EXPORT, "Import and export");
            widgets::hint(ui, "Export saves your macros, snippets, remaps and profiles to a JSON file to back them up or share them.");
            ui.horizontal(|ui| {
                if widgets::ghost_button(ui, &Icon::EXPORT.with("Export everything…")).clicked() {
                    let text = crate::store::export(&app.data.library, None);
                    if let Some(path) = rfd::FileDialog::new().set_file_name("macroforge-export.json").add_filter("MacroForge", &["json"]).save_file() {
                        match std::fs::write(&path, text) {
                            Ok(()) => app.toasts.push(super::app::Toast {
                                text: format!("Exported to {}", path.display()),
                                error: false,
                                born: std::time::Instant::now(),
                            }),
                            Err(e) => app.toasts.push(super::app::Toast {
                                text: format!("Could not write the file: {e}"),
                                error: true,
                                born: std::time::Instant::now(),
                            }),
                        }
                    }
                }
                if widgets::ghost_button(ui, &Icon::IMPORT.with("Import from a file…")).clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("MacroForge", &["json"]).pick_file() {
                        let result = std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|t| crate::store::import(&t, &mut app.data.library));
                        let (text, error) = match result {
                            Ok(r) => {
                                changed = true;
                                (r.summary(), false)
                            }
                            Err(e) => (format!("Could not import: {e}"), true),
                        };
                        app.toasts.push(super::app::Toast {
                            text,
                            error,
                            born: std::time::Instant::now(),
                        });
                    }
                }
            });
            note(
                ui,
                Icon::SHIELD,
                p.warn,
                "Imported macros that run commands, open programs or run scripts ask before their first run and show what they would start.",
            );
        });
        ui.add_space(widgets::GAP);

        widgets::card(ui, |ui| {
            widgets::section_icon(ui, Icon::SHIELD, "Rights and privacy");
            if app.shared.elevated {
                widgets::hint(ui, "MacroForge runs as administrator, so it can also send keys to windows that run as administrator.");
            } else {
                widgets::hint(
                    ui,
                    "MacroForge runs with your normal rights. Windows does not let it type into, click on or remap keys for windows that run as administrator; start MacroForge as administrator for those. Nothing can act on the sign-in, lock or UAC screens.",
                );
            }
            widgets::hint(ui, "No network requests. Keystrokes are only kept while you record, and recordings never leave this PC.");
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Data folder: {}", app.shared.data_dir.display())).size(12.5).color(p.muted));
                if !app.demo && widgets::small_button(ui, &Icon::FOLDER.with("Open")).clicked() {
                    let _ = std::fs::create_dir_all(&app.shared.data_dir);
                    let _ = crate::win::shell_open(&app.shared.data_dir.display().to_string(), "", None);
                }
            });
        });
        ui.add_space(24.0);
    });
    if about {
        app.about_open = true;
    }
    if changed {
        app.changed();
    }
    if let Some(t) = capture {
        app.start_capture(t);
    }
}
