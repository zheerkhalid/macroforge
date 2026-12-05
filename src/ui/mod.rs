//! The egui window: macros, snippets, remaps, the recorder, hotkeys, the
//! run log and settings.
use crate::engine::{Control, Shared};
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

mod app;
pub mod bidi;
mod common;
mod hotkeys;
mod logview;
mod macros;
mod record;
mod remaps;
mod settings;
mod snippets;
mod steps;
mod theme;
mod widgets;

#[derive(Clone)]
pub struct Options {
    pub shared: Arc<Shared>,
    pub control: Control,
    /// Render one frame of the chosen view to this PNG (1280 x 800), then exit.
    pub screenshot: Option<PathBuf>,
    /// Which page or dialog to open first.
    pub view: Option<String>,
    /// Force the light theme (screenshots).
    pub light: bool,
}

/// Opens the window and returns when it is closed.
pub fn run(options: Options, icon: egui::IconData) -> eframe::Result<()> {
    app::run_main(options, icon)
}
