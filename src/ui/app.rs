//! The main window: header, navigation rail, pages, About, toasts, saving,
//! requests from the engine and the screenshot mechanism.

use super::common::{Capture, CaptureTarget};
use super::theme::{self, pal, pal_ctx, regular, semibold, Icon};
use super::widgets;
use super::Options;
use crate::engine::{lock, Cmd, Control, Shared, UiRequest};
use crate::store::{Data, ThemeChoice};
use eframe::egui::{
    self, vec2, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    TextureHandle, Ui,
};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Macros,
    Snippets,
    Remaps,
    Recorder,
    Hotkeys,
    Log,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Macros,
        Tab::Snippets,
        Tab::Remaps,
        Tab::Recorder,
        Tab::Hotkeys,
        Tab::Log,
        Tab::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::Macros => "Macros",
            Tab::Snippets => "Text snippets",
            Tab::Remaps => "Key remapping",
            Tab::Recorder => "Recorder",
            Tab::Hotkeys => "Hotkeys",
            Tab::Log => "Run log",
            Tab::Settings => "Settings",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Macros => Icon::BOLT,
            Tab::Snippets => Icon::SNIPPET,
            Tab::Remaps => Icon::SWAP,
            Tab::Recorder => Icon::RECORD,
            Tab::Hotkeys => Icon::KEYBOARD,
            Tab::Log => Icon::HISTORY,
            Tab::Settings => Icon::SETTINGS,
        }
    }

    pub fn from_name(name: &str) -> Option<Tab> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "macros" | "home" | "" | "editor" | "script" => Tab::Macros,
            "snippets" | "text" => Tab::Snippets,
            "remaps" | "remap" | "keys" => Tab::Remaps,
            "recorder" | "record" => Tab::Recorder,
            "hotkeys" | "conflicts" => Tab::Hotkeys,
            "log" => Tab::Log,
            "settings" | "about" | "profiles" => Tab::Settings,
            _ => return None,
        })
    }
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub born: Instant,
}

struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
}

pub struct App {
    pub shared: Arc<Shared>,
    pub control: Control,
    pub demo: bool,
    /// The working copy of the settings and library; sent to the engine after edits.
    pub data: Data,
    /// Bumped on every edit (for caches).
    pub gen: u64,
    dirty_at: Option<Instant>,
    seen_rev: u64,
    pub tab: Tab,
    pub about_open: bool,
    pub logo: Option<TextureHandle>,
    pub toasts: Vec<Toast>,
    pub capture: Option<Capture>,
    shot: Option<Shot>,
    forced_light: bool,
    applied_theme: Option<ThemeChoice>,
    pub macros: super::macros::MacrosPage,
    pub snippets: super::snippets::SnippetsPage,
    pub remaps: super::remaps::RemapsPage,
    pub record: super::record::RecordPage,
    pub hotkeys: super::hotkeys::HotkeysPage,
    pub logview: super::logview::LogPage,
    pub settings: super::settings::SettingsPage,
}

pub fn logo_texture(ctx: &egui::Context, icon: &egui::IconData) -> Option<TextureHandle> {
    (icon.width > 0).then(|| {
        let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
        ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
    })
}

pub fn paint_logo(ui: &Ui, logo: Option<&TextureHandle>, rect: Rect) {
    if let Some(logo) = logo {
        ui.painter().image(
            logo.id(),
            rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        ui.painter().rect_filled(rect, CornerRadius::same(8), theme::TEAL);
    }
}

pub fn run_main(options: Options, icon: egui::IconData) -> eframe::Result<()> {
    let title = if options.shared.demo { "MacroForge (demo)" } else { "MacroForge" };
    let viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([1060.0, 660.0])
        .with_icon(icon.clone());
    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native("MacroForge", native, Box::new(move |cc| Ok(Box::new(App::new(cc, options, icon)))))
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, options: Options, icon: egui::IconData) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install(ctx);
        let shared = options.shared.clone();
        let data = shared.data();
        if options.light {
            theme::apply_choice(ctx, ThemeChoice::Light);
        } else {
            theme::apply_choice(ctx, data.settings.theme);
        }
        let wake_ctx = ctx.clone();
        *lock(&shared.waker) = Some(Box::new(move || wake_ctx.request_repaint()));
        let mut app = App {
            demo: shared.demo,
            seen_rev: shared.revision.load(Ordering::SeqCst),
            shared,
            control: options.control.clone(),
            data,
            gen: 1,
            dirty_at: None,
            tab: Tab::Macros,
            about_open: false,
            logo: logo_texture(ctx, &icon),
            toasts: Vec::new(),
            capture: None,
            shot: options.screenshot.clone().map(|path| Shot {
                path,
                frames: 0,
                requested: false,
            }),
            forced_light: options.light,
            applied_theme: None,
            macros: Default::default(),
            snippets: Default::default(),
            remaps: Default::default(),
            record: Default::default(),
            hotkeys: Default::default(),
            logview: Default::default(),
            settings: Default::default(),
        };
        app.macros.select_first(&app.data);
        app.snippets.select_first(&app.data);
        app.apply_view(options.view.as_deref().unwrap_or("macros"));
        app
    }

    /// Marks the data as edited: it is sent to the engine (and saved) shortly.
    pub fn changed(&mut self) {
        self.gen += 1;
        if self.dirty_at.is_none() {
            self.dirty_at = Some(Instant::now());
        }
    }

    pub fn flush(&mut self) {
        if self.dirty_at.take().is_some() {
            self.control.send(Cmd::SetData(Box::new(self.data.clone())));
        }
    }

    pub fn send(&mut self, cmd: Cmd) {
        self.flush();
        self.control.send(cmd);
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            born: Instant::now(),
        });
    }

    pub fn start_capture(&mut self, target: CaptureTarget) {
        if self.demo {
            self.toast("In the demo, type the keys into the box instead.", false);
            return;
        }
        if !self.shared.hook_running.load(Ordering::SeqCst) {
            self.toast("The keyboard hook is not running, so keys cannot be captured. Type them instead.", true);
            return;
        }
        let kind = target.kind();
        *lock(&self.shared.captured) = None;
        self.capture = Some(Capture { target });
        self.control.send(Cmd::Capture(kind));
    }

    pub fn cancel_capture(&mut self) {
        if self.capture.take().is_some() {
            self.control.send(Cmd::CancelCapture);
        }
    }

    fn poll_capture(&mut self) {
        let Some(c) = &self.capture else { return };
        let got = lock(&self.shared.captured).take();
        if let Some(text) = got {
            let target = c.target.clone();
            self.capture = None;
            if !text.is_empty() {
                super::common::apply_capture(self, &target, &text);
                self.changed();
            }
        }
    }

    /// Opens the page or dialog named on the command line or in a request.
    pub fn apply_view(&mut self, view: &str) {
        let view = view.trim().to_ascii_lowercase();
        match view.as_str() {
            "about" => {
                self.tab = Tab::Settings;
                self.about_open = true;
            }
            "script" => {
                self.tab = Tab::Macros;
                if let Some(m) = self.data.library.macros.iter().find(|m| m.steps.iter().any(|s| matches!(s, crate::model::Step::Script { .. }))) {
                    self.macros.selected = Some(m.id);
                    self.macros.step = m.steps.iter().position(|s| matches!(s, crate::model::Step::Script { .. }));
                    self.macros.scroll_steps = true;
                }
            }
            "editor" => {
                self.tab = Tab::Macros;
                if let Some(m) = self.data.library.macros.iter().find(|m| m.steps.iter().any(|s| matches!(s, crate::model::Step::If { .. }))) {
                    self.macros.selected = Some(m.id);
                    self.macros.step = m.steps.iter().position(|s| {
                        matches!(s, crate::model::Step::Clipboard { op: crate::model::ClipOp::Transform { transform: crate::model::TextTransform::Replace(..) } })
                    });
                    self.macros.scroll_steps = true;
                }
            }
            "snippets" | "kurdish" => {
                self.tab = Tab::Snippets;
                let want = if view == "kurdish" { "سڵو" } else { ";mtg" };
                if let Some(s) = self.data.library.snippets.iter().find(|s| s.abbr == want) {
                    self.snippets.selected = Some(s.id);
                }
            }
            "powertoys" | "import-powertoys" => {
                self.tab = Tab::Remaps;
                if self.demo {
                    // Shown as for someone importing for the first time.
                    self.data.library.remaps.retain(|r| !r.from.is_copilot());
                }
                super::remaps::open_powertoys_import(self);
            }
            "recorder" => {
                self.tab = Tab::Recorder;
                if self.demo && self.shot.is_some() && lock(&self.shared.recorder).result.is_none() {
                    // Screenshots show a finished recording.
                    self.control.send(Cmd::StopRecording);
                }
            }
            v => {
                if let Some(tab) = Tab::from_name(v) {
                    self.tab = tab;
                }
            }
        }
    }

    fn handle_requests(&mut self, ctx: &egui::Context) {
        if self.shared.quit.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.shot.is_some() {
            return;
        }
        for request in self.shared.take_requests() {
            match request {
                UiRequest::Open(view) => {
                    if let Some(view) = view {
                        self.apply_view(&view);
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                UiRequest::Quit => {
                    self.shared.quit.store(true, Ordering::SeqCst);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        // Toasts from the engine.
        let list: Vec<(String, bool)> = std::mem::take(&mut *lock(&self.shared.toasts));
        for (t, e) in list {
            self.toast(t, e);
        }
        // The engine changed the data (tray menu, toggle hotkey, a confirmed import).
        let rev = self.shared.revision.load(Ordering::SeqCst);
        if rev != self.seen_rev {
            self.seen_rev = rev;
            let fresh = self.shared.data();
            if self.dirty_at.is_none() {
                self.data = fresh;
            } else {
                self.data.settings.enabled = fresh.settings.enabled;
                self.data.library.active_profile = fresh.library.active_profile.clone();
                for m in &mut self.data.library.macros {
                    if let Some(f) = fresh.library.macro_by_id(m.id) {
                        m.trusted |= f.trusted;
                    }
                }
            }
            self.gen += 1;
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else { return };
        ctx.request_repaint();
        shot.frames += 1;
        if shot.frames == 1 {
            ctx.set_pixels_per_point(1.0);
        }
        if shot.frames == 3 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(1280.0, 800.0)));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [w, h] = image.size;
            if let Some(parent) = shot.path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = image::save_buffer(&shot.path, image.as_raw(), w as u32, h as u32, image::ColorType::Rgba8) {
                eprintln!("screenshot failed: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.shot = None;
            return;
        }
        if !shot.requested && shot.frames > 40 {
            shot.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if shot.frames > 400 {
            eprintln!("screenshot timed out");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn status_pill(&self, ui: &mut Ui) {
        let p = pal(ui);
        let running = lock(&self.shared.running).len();
        let recording = lock(&self.shared.recorder).recording;
        let s = &self.data.settings;
        let (color, text, tip) = if recording {
            (p.danger, "Recording".to_string(), "Keys and clicks are being recorded. The stop key ends the recording.")
        } else if !s.enabled {
            (p.warn, "Paused".to_string(), "Hotkeys, snippets, remaps and triggers are off. The stop key still works.")
        } else if running > 0 {
            (
                p.info,
                format!("{running} running"),
                "Macros are running now. The stop key stops all of them.",
            )
        } else if self.data.library.active_profile != crate::model::default_profile_name() {
            (p.good, format!("Profile  ·  {}", self.data.library.active_profile), "Only the folders of this profile are on.")
        } else {
            (p.good, "Ready".to_string(), "Hotkeys, snippets, remaps and triggers are listening.")
        };
        let galley = widgets::elided(ui, &text, semibold(12.5), color, 220.0);
        let size = vec2(galley.size().x + 34.0, 26.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(13), color.gamma_multiply(0.14));
        ui.painter().circle_filled(rect.left_center() + vec2(13.0, 0.0), 4.0, color);
        ui.painter()
            .galley(egui::pos2(rect.left() + 23.0, rect.center().y - galley.size().y / 2.0), galley, color);
        resp.on_hover_text(tip);
    }

    fn header(&mut self, ctx: &egui::Context) {
        let p = pal_ctx(ctx);
        egui::TopBottomPanel::top("header")
            .exact_height(64.0)
            .frame(Frame::new().fill(p.rail).inner_margin(Margin::symmetric(18, 0)))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                ui.painter()
                    .hline(full.x_range().expand(18.0), full.bottom(), Stroke::new(1.0_f32, p.border));
                ui.horizontal_centered(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    paint_logo(ui, self.logo.as_ref(), rect);
                    ui.add_space(2.0);
                    ui.label(RichText::new("MacroForge").font(semibold(19.0)));
                    if self.demo {
                        widgets::badge(ui, "DEMO", p.info)
                            .on_hover_text("Invented macros on a pretend PC. Nothing is typed, clicked or saved.");
                    }
                    ui.add_space(196.0 - ui.min_rect().width().min(196.0));
                    self.status_pill(ui);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_button(ui, Icon::INFO, "About MacroForge").clicked() {
                            self.about_open = true;
                        }
                        let running = lock(&self.shared.running).len();
                        let panic = self.data.settings.panic_key.clone();
                        if widgets::icon_button_enabled(
                            ui,
                            Icon::STOP,
                            &format!("Stop all running macros ({panic})"),
                            running > 0,
                        )
                        .clicked()
                        {
                            self.send(Cmd::StopAll);
                        }
                        ui.add_space(6.0);
                        let on = self.data.settings.enabled;
                        if widgets::toggle(ui, on, true)
                            .on_hover_text("Switch everything on or off (the stop key always works)")
                            .clicked()
                        {
                            self.data.settings.enabled = !on;
                            self.changed();
                        }
                        ui.label(RichText::new(if on { "On" } else { "Paused" }).color(p.muted));
                        ui.add_space(10.0);
                        let names: Vec<String> = self.data.library.profiles.iter().map(|p| p.name.clone()).collect();
                        let mut active = self.data.library.active_profile.clone();
                        egui::ComboBox::from_id_salt("profile")
                            .width(150.0)
                            .selected_text(active.clone())
                            .show_ui(ui, |ui| {
                                for n in &names {
                                    ui.selectable_value(&mut active, n.clone(), n);
                                }
                            })
                            .response
                            .on_hover_text("Profile: which folders of macros, snippets and remaps are on");
                        if active != self.data.library.active_profile {
                            self.data.library.active_profile = active;
                            self.changed();
                        }
                        ui.label(RichText::new("Profile").color(p.muted));
                    });
                });
            });
    }

    fn rail(&mut self, ctx: &egui::Context) {
        let p = pal_ctx(ctx);
        let conflicts = self.hotkeys.conflict_count(&self.data, self.gen, &self.shared);
        let failures = lock(&self.shared.log).failures();
        egui::SidePanel::left("rail")
            .exact_width(208.0)
            .resizable(false)
            .frame(Frame::new().fill(p.rail).inner_margin(Margin::symmetric(10, 14)))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                ui.painter()
                    .vline(full.right() + 10.0, full.y_range().expand(14.0), Stroke::new(1.0_f32, p.border));
                ui.spacing_mut().item_spacing.y = 4.0;
                for tab in Tab::ALL {
                    if tab == Tab::Settings {
                        ui.add_space(6.0);
                        widgets::divider(ui);
                        ui.add_space(6.0);
                    }
                    let active = self.tab == tab;
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                    if active {
                        ui.painter().rect_filled(rect, CornerRadius::same(9), p.selected);
                        let bar = Rect::from_min_size(rect.left_center() - vec2(0.0, 9.0), vec2(3.0, 18.0));
                        ui.painter().rect_filled(bar, CornerRadius::same(2), p.accent);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(9), p.hover);
                    }
                    let fg = if active { p.text } else { p.muted };
                    ui.painter().text(
                        rect.left_center() + vec2(24.0, 0.0),
                        Align2::CENTER_CENTER,
                        tab.icon().glyph(),
                        regular(16.0),
                        if active { p.accent } else { fg },
                    );
                    ui.painter().text(
                        rect.left_center() + vec2(46.0, -1.0),
                        Align2::LEFT_CENTER,
                        tab.label(),
                        if active { semibold(14.5) } else { regular(14.5) },
                        fg,
                    );
                    let count = match tab {
                        Tab::Macros => Some((self.data.library.macros.len(), p.faint)),
                        Tab::Snippets => Some((self.data.library.snippets.len(), p.faint)),
                        Tab::Remaps => Some((self.data.library.remaps.len(), p.faint)),
                        Tab::Hotkeys if conflicts > 0 => Some((conflicts, p.warn)),
                        Tab::Log if failures > 0 => Some((failures, p.danger)),
                        _ => None,
                    };
                    if let Some((n, color)) = count {
                        ui.painter().text(
                            rect.right_center() - vec2(12.0, 0.0),
                            Align2::RIGHT_CENTER,
                            n.to_string(),
                            semibold(12.0),
                            color,
                        );
                    }
                    if resp.clicked() {
                        self.tab = tab;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).size(12.0).color(p.faint));
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(Icon::LOCK.with("Nothing leaves this PC")).size(12.0).color(p.good))
                            .on_hover_text(
                                "MacroForge makes no network requests. Keystrokes are only kept while you record a macro, and recordings stay on this PC.",
                            );
                    });
                    let panic = self.data.settings.panic_key.clone();
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new(Icon::STOP.with(&format!("Stop key: {panic}"))).size(12.0).color(p.muted))
                            .on_hover_text("Stops every running macro and the recorder, always, even when MacroForge is paused.");
                    });
                });
            });
    }

    fn about_dialog(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let p = pal_ctx(ctx);
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::new("about-dialog"))
            .frame(
                Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(28)),
            )
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.vertical_centered(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
                    paint_logo(ui, self.logo.as_ref(), rect);
                    ui.add_space(6.0);
                    ui.label(RichText::new("MacroForge").font(semibold(26.0)));
                    ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).color(p.muted));
                    ui.add_space(10.0);
                    ui.label("Hotkeys, text snippets, key remapping, recorded macros and triggers for Windows.");
                    ui.label(
                        RichText::new(
                            "Build macros from a list of steps, or write a few lines of script when you need more. Everything stays on this PC: no network requests, and keystrokes are only kept while you record.",
                        )
                        .color(p.muted),
                    );
                    ui.add_space(10.0);
                    ui.label(RichText::new("Developed by Zheer Khalid").font(semibold(15.0)));
                    ui.add_space(2.0);
                    ui.hyperlink_to(RichText::new("zheer.dev").color(p.accent), "https://zheer.dev");
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            "Windows does not let a normal program send keys to windows that run as administrator, or to the sign-in and UAC screens. Run MacroForge as administrator to automate admin windows.",
                        )
                        .size(12.0)
                        .color(p.faint),
                    );
                    ui.label(RichText::new("Free and open source under the MIT License.").size(12.0).color(p.faint));
                    ui.add_space(14.0);
                    if widgets::primary_button(ui, "Close", true).clicked() {
                        close = true;
                    }
                });
            });
        if close || modal.should_close() {
            self.about_open = false;
        }
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        self.toasts
            .retain(|t| t.born.elapsed().as_secs_f32() < if t.error { 8.0 } else { 3.5 });
        if self.toasts.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        let p = pal_ctx(ctx);
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -18.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.with_layout(Layout::bottom_up(Align::Max), |ui| {
                    for t in self.toasts.iter().rev().take(4) {
                        let color = if t.error { p.danger } else { p.accent };
                        Frame::new()
                            .fill(p.card)
                            .stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.7)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_max_width(420.0);
                                ui.horizontal(|ui| {
                                    let icon = if t.error { Icon::ERROR } else { Icon::DONE };
                                    ui.label(RichText::new(icon.glyph()).color(color));
                                    ui.add(egui::Label::new(t.text.as_str()).wrap());
                                });
                            });
                    }
                });
            });
    }

    fn central(&mut self, ctx: &egui::Context) {
        let p = pal_ctx(ctx);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(24, 18)))
            .show(ctx, |ui| match self.tab {
                Tab::Macros => super::macros::show(self, ui),
                Tab::Snippets => super::snippets::show(self, ui),
                Tab::Remaps => super::remaps::show(self, ui),
                Tab::Recorder => super::record::show(self, ui),
                Tab::Hotkeys => super::hotkeys::show(self, ui),
                Tab::Log => super::logview::show(self, ui),
                Tab::Settings => super::settings::show(self, ui),
            });
    }
}

/// The standard page header: title, subtitle and right-aligned actions.
pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str, actions: impl FnOnce(&mut Ui)) {
    let p = pal(ui);
    widgets::split_row(
        ui,
        52.0,
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).font(semibold(24.0)));
                ui.label(RichText::new(subtitle).color(p.muted));
            });
        },
        actions,
    );
    ui.add_space(8.0);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_requests(ctx);
        self.handle_screenshot(ctx);
        self.poll_capture();
        if !self.forced_light {
            let want = self.data.settings.theme;
            if self.applied_theme != Some(want) {
                theme::apply_choice(ctx, want);
                self.applied_theme = Some(want);
            }
        }
        self.header(ctx);
        self.rail(ctx);
        self.central(ctx);
        super::common::capture_overlay(self, ctx);
        self.about_dialog(ctx);
        self.toasts_ui(ctx);

        if let Some(at) = self.dirty_at {
            if at.elapsed() > Duration::from_millis(500) {
                self.flush();
            } else {
                ctx.request_repaint_after(Duration::from_millis(520));
            }
        }
        if self.shot.is_none() {
            let busy = !lock(&self.shared.running).is_empty() || lock(&self.shared.recorder).recording;
            ctx.request_repaint_after(Duration::from_millis(if busy { 250 } else { 1000 }));
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.shot.is_some() {
            raw_input.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::PointerMoved(_)
                        | egui::Event::MouseMoved(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::MouseWheel { .. }
                )
            });
            raw_input.events.push(egui::Event::PointerGone);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel_capture();
        self.flush();
        *lock(&self.shared.waker) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_names_map_to_pages() {
        assert_eq!(Tab::from_name("macros"), Some(Tab::Macros));
        assert_eq!(Tab::from_name("Snippets"), Some(Tab::Snippets));
        assert_eq!(Tab::from_name("about"), Some(Tab::Settings));
        assert_eq!(Tab::from_name("nonsense"), None);
        for tab in Tab::ALL {
            assert!(!tab.label().is_empty());
        }
    }
}
