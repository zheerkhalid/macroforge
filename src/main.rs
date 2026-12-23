#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use macroforge::engine::{lock, Engine, Shared, UiRequest};
use macroforge::store::{self, Data};
use macroforge::ui::{self, Options};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const USAGE: &str = "MacroForge: automation for Windows

  MacroForge.exe                       open the window (and the tray icon)
  MacroForge.exe --background          start in the notification area only
  MacroForge.exe --run \"<macro>\"       run a macro (handed to the running MacroForge
                                       when there is one)
  MacroForge.exe --list                list your macros and their triggers
  MacroForge.exe --stop                stop every running macro
  MacroForge.exe --quit                ask the running MacroForge to exit
  MacroForge.exe --demo                invented macros on a pretend PC; nothing is
                                       typed, clicked or saved
  MacroForge.exe --screenshot <png> [--view <name>] [--light]
                                       render a page of the demo to a PNG and exit
  MacroForge.exe --selftest            check the engine against the pretend PC
  --data <folder>                      use this data folder instead of
                                       %LOCALAPPDATA%\\MacroForge (also: MACROFORGE_DATA)

The stop key (Ctrl+Alt+Esc, or Pause) stops every macro and the recorder.
MacroForge makes no network requests.";

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();

    if has("--help") || has("-h") || has("/?") {
        macroforge::win::attach_parent_console();
        println!("{USAGE}");
        return Ok(());
    }
    if has("--selftest") {
        macroforge::win::attach_parent_console();
        match macroforge::selftest::run_all() {
            Ok(log) => {
                for line in log {
                    println!("ok  {line}");
                }
                println!("SELFTEST PASSED");
                std::process::exit(0);
            }
            Err(e) => {
                println!("{e}");
                println!("SELFTEST FAILED");
                std::process::exit(1);
            }
        }
    }
    let data_dir = value("--data").map(PathBuf::from).unwrap_or_else(store::default_data_dir);
    if has("--list") {
        macroforge::win::attach_parent_console();
        std::process::exit(macroforge::cli::list(&data_dir));
    }
    if let Some(name) = value("--run") {
        macroforge::win::attach_parent_console();
        std::process::exit(macroforge::cli::run(&data_dir, &name));
    }
    if has("--quit") {
        macroforge::service::send_text("quit");
        return Ok(());
    }
    if has("--stop") {
        macroforge::service::send_text("stop");
        return Ok(());
    }

    // The demo and screenshots: invented content on the pretend PC.
    if has("--demo") || has("--screenshot") {
        let data = Data {
            version: 1,
            settings: Default::default(),
            library: macroforge::demo::library(),
        };
        let shared = Arc::new(Shared::new(
            PathBuf::from("(demo: nothing is saved)"),
            data,
            true,
            Box::new(macroforge::startup::DryRun::default()),
        ));
        *lock(&shared.log) = macroforge::demo::log();
        shared.hook_running.store(false, Ordering::SeqCst);
        let fake = Arc::new(macroforge::fake::FakeBackend::new());
        fake.state().now = macroforge::demo::now();
        let engine = Engine::start(shared.clone(), fake, false, false);
        let options = Options {
            shared: shared.clone(),
            control: engine.control(),
            screenshot: value("--screenshot").map(PathBuf::from),
            view: value("--view").or_else(|| std::env::var("MACROFORGE_VIEW").ok()),
            light: has("--light"),
        };
        shared.window_open.store(true, Ordering::SeqCst);
        let result = ui::run(options, window_icon());
        engine.stop();
        return result;
    }

    // One MacroForge per user session: a second start opens the first one's window.
    let Some(_instance) = macroforge::win::single_instance("MacroForge.Instance") else {
        let view = value("--view").unwrap_or_default();
        macroforge::service::send_text(format!("open {view}").trim());
        return Ok(());
    };

    let (data, load_note) = Data::load_checked(&data_dir);
    let mut shared = Shared::new(data_dir.clone(), data, false, Box::new(macroforge::startup::Registry::default()));
    shared.taken = Box::new(macroforge::win::registered_elsewhere);
    let shared = Arc::new(shared);
    if let Some(note) = load_note {
        shared.toast(note, true);
    }
    // The installer may have added the start-with-Windows entry: the switch
    // follows it. When the switch is on, the entry is refreshed (the program
    // may have moved).
    {
        let exists = shared.startup.enabled();
        let mut d = lock(&shared.data);
        if exists && !d.settings.start_with_windows {
            d.settings.start_with_windows = true;
            let _ = d.save(&data_dir);
        } else if d.settings.start_with_windows {
            let _ = shared.startup.set(true);
        }
    }
    let backend = Arc::new(macroforge::win::real::RealBackend::new(Arc::new(|t: &str, x: &str| {
        macroforge::service::notify(t, x)
    })));
    let engine = Engine::start(shared.clone(), backend, true, has("--login"));

    let mut next: Option<UiRequest> = if has("--background") { None } else { Some(UiRequest::Open(value("--view"))) };
    loop {
        if let Some(request) = next.take() {
            let view = match request {
                UiRequest::Quit => break,
                UiRequest::Open(view) => view,
            };
            shared.window_open.store(true, Ordering::SeqCst);
            let options = Options {
                shared: shared.clone(),
                control: engine.control(),
                screenshot: None,
                view,
                light: false,
            };
            let result = ui::run(options, window_icon());
            shared.window_open.store(false, Ordering::SeqCst);
            if result.is_err() || shared.quit.load(Ordering::SeqCst) {
                break;
            }
            if let Some(r) = shared.take_requests().into_iter().last() {
                next = Some(r);
                continue;
            }
            if !shared.data().settings.close_to_tray {
                break;
            }
        }
        next = Some(engine.wait_request());
    }
    engine.stop();
    Ok(())
}

fn window_icon() -> egui::IconData {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/icon-256.png"));
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.into_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData::default(),
    }
}
