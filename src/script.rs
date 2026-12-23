//! The optional script step, for people who want loops, maths and string
//! handling beyond the visual steps. The language is Rhai (MIT / Apache-2.0):
//! small, sandboxed, with no file or network access of its own. Scripts can
//! only do what the functions below allow, the same things the visual steps
//! do, and they stop at once when the panic key is pressed.

use crate::backend::{format_color, Backend};
use crate::keys::parse_key;
use crate::matcher::Event;
use crate::model::{MediaKey, Sound, WindowMatch, WindowOp};
use crate::runner::{find_window, paste_text, send_keys};
use crate::template::FieldSpec;
use rhai::packages::Package;
use rhai::{Array, Dynamic, Engine, EvalAltResult, Scope};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// What a script can reach.
#[derive(Clone)]
pub struct ScriptCtx {
    pub b: Arc<dyn Backend>,
    pub vars: Rc<RefCell<HashMap<String, String>>>,
    pub cancel: Arc<AtomicBool>,
    pub output: Rc<RefCell<Vec<String>>>,
    /// Keys and buttons the script pressed with `key_down` and has not let
    /// go of yet: the macro releases them when it ends, however it ends.
    pub held: Rc<RefCell<Vec<crate::keys::Key>>>,
}

/// The functions scripts can call: (signature, what it does). Shown in the editor.
pub const API: &[(&str, &str)] = &[
    ("type_text(text)", "Type text (any language)"),
    ("paste_text(text)", "Paste text through the clipboard"),
    ("send_keys(keys)", "Press keys, e.g. \"Ctrl+C, Tab*2\""),
    ("key_down(key) / key_up(key)", "Hold or release one key"),
    ("sleep(ms)", "Wait (stops at once with the panic key)"),
    ("clipboard()", "The text on the clipboard"),
    ("set_clipboard(text)", "Put text on the clipboard"),
    ("copy_selection()", "Press Ctrl+C and return the copied text"),
    ("open(target) / open(target, args)", "Open a program, file, folder or web address"),
    ("run(command)", "Run a command hidden, wait, return its output"),
    ("run_visible(command)", "Start a command in a console window"),
    ("window_exists(title)", "Whether a window with this title part exists"),
    ("activate(title)", "Bring a window to the front; false if none"),
    ("active_title() / active_app()", "Title / program of the window in front"),
    ("move_mouse(x, y)", "Move the pointer (screen pixels)"),
    ("click(x, y) / click()", "Left-click there / where the pointer is"),
    ("right_click(x, y) / double_click(x, y)", "Other clicks"),
    ("mouse_pos()", "[x, y] of the pointer"),
    ("pixel(x, y)", "The colour of a pixel as \"#RRGGBB\""),
    ("notify(title, text)", "Show a notification"),
    ("message(title, text)", "Show a message and wait for OK"),
    ("ask(question)", "Ask for text; the script stops if cancelled"),
    ("get_var(name) / set_var(name, value)", "Macro variables ({name} in other steps)"),
    ("log(text)", "Write a line to the run log"),
    ("now(format)", "Date / time, e.g. now(\"%Y-%m-%d\")"),
    ("regex_replace(text, pattern, with)", "Replace with a regular expression"),
    ("regex_match(text, pattern)", "Whether the text matches"),
    ("media(name)", "\"volume_up\", \"volume_down\", \"mute\", \"play_pause\", \"next\", \"previous\""),
    ("beep()", "Play the default sound"),
];

type Res<T> = Result<T, Box<EvalAltResult>>;

fn err<T>(msg: impl Into<String>) -> Res<T> {
    Err(msg.into().into())
}

const STOPPED: &str = "stopped by the panic key";

fn base_engine() -> Engine {
    let mut engine = Engine::new_raw();
    engine.register_global_module(rhai::packages::StandardPackage::new().as_shared_module());
    engine.set_max_operations(200_000_000);
    engine.set_max_call_levels(48);
    engine.set_max_expr_depths(64, 32);
    engine.set_max_string_size(4 * 1024 * 1024);
    engine.set_max_array_size(100_000);
    engine.set_max_map_size(100_000);
    engine.disable_symbol("eval");
    engine
}

/// Checks a script for syntax errors without running it.
pub fn check_syntax(code: &str) -> Result<(), String> {
    let engine = base_engine();
    engine
        .compile(code)
        .map(|_| ())
        .map_err(|e| format!("Script error: {e}"))
}

/// Evaluates an arithmetic expression ("=" in a Set variable step): "3 * (2 + 1)".
pub fn eval_expr(expr: &str) -> Result<String, String> {
    let mut engine = base_engine();
    engine.set_max_operations(100_000);
    let v: Dynamic = engine
        .eval_expression(expr.trim())
        .map_err(|e| format!("Cannot calculate \"{}\": {e}", expr.trim()))?;
    if v.is_float() {
        let f = v.as_float().unwrap_or(0.0);
        if f.fract() == 0.0 && f.abs() < 1e15 {
            return Ok(format!("{}", f as i64));
        }
        return Ok(format!("{f}"));
    }
    Ok(v.to_string())
}

fn wait(ctx: &ScriptCtx, ms: i64) -> Res<()> {
    let mut left = ms.clamp(0, 24 * 3600 * 1000) as u64;
    while left > 0 {
        if ctx.cancel.load(Ordering::SeqCst) {
            return err(STOPPED);
        }
        let s = left.min(25);
        ctx.b.sleep(s);
        left -= s;
    }
    Ok(())
}

fn key_event(ctx: &ScriptCtx, name: &str, down: bool) -> Res<()> {
    let key = parse_key(name).ok_or_else(|| format!("\"{name}\" is not a key"))?;
    let ev = if down { Event::down(key) } else { Event::up(key) };
    ctx.b.send(&[ev])?;
    let mut held = ctx.held.borrow_mut();
    if down {
        if !held.contains(&key) {
            held.push(key);
        }
    } else {
        held.retain(|k| *k != key);
    }
    Ok(())
}

fn click_at(ctx: &ScriptCtx, x: Option<(i64, i64)>, key: crate::keys::Key, count: usize) -> Res<()> {
    if let Some((x, y)) = x {
        ctx.b.mouse_move(x as i32, y as i32)?;
    }
    let mut evs = Vec::new();
    for _ in 0..count {
        evs.push(Event::down(key));
        evs.push(Event::up(key));
    }
    ctx.b.send(&evs).map_err(|e| e.into())
}

fn build(ctx: &ScriptCtx) -> Engine {
    let mut engine = base_engine();
    let cancel = ctx.cancel.clone();
    engine.on_progress(move |_| {
        if cancel.load(Ordering::SeqCst) {
            Some(Dynamic::from(STOPPED))
        } else {
            None
        }
    });
    let out = ctx.output.clone();
    engine.on_print(move |s| out.borrow_mut().push(s.to_string()));
    let out = ctx.output.clone();
    engine.on_debug(move |s, _, _| out.borrow_mut().push(s.to_string()));

    macro_rules! with {
        ($name:literal, |$c:ident $(, $a:ident : $t:ty)*| -> $ret:ty $body:block) => {{
            let ctx = ctx.clone();
            engine.register_fn($name, move |$($a: $t),*| -> $ret { let $c = &ctx; $body });
        }};
        ($name:literal, |$c:ident $(, $a:ident : $t:ty)*| $body:expr) => {{
            let ctx = ctx.clone();
            engine.register_fn($name, move |$($a: $t),*| { let $c = &ctx; $body });
        }};
    }

    with!("type_text", |c, t: &str| -> Res<()> {
        if !crate::runner::type_stoppable(c.b.as_ref(), t, &c.cancel)? {
            // Fails with the script's own "stopped" error.
            wait(c, 1)?;
        }
        Ok(())
    });
    with!("paste_text", |c, t: &str| paste_text(c.b.as_ref(), t).map_err(|e| -> Box<EvalAltResult> { e.into() }));
    with!("send_keys", |c, k: &str| send_keys(c.b.as_ref(), k).map_err(|e| -> Box<EvalAltResult> { e.into() }));
    with!("key_down", |c, k: &str| key_event(c, k, true));
    with!("key_up", |c, k: &str| key_event(c, k, false));
    with!("sleep", |c, ms: i64| wait(c, ms));
    with!("clipboard", |c| c.b.clipboard_text().unwrap_or_default());
    with!("set_clipboard", |c, t: &str| c.b.set_clipboard_text(t).map_err(|e| -> Box<EvalAltResult> { e.into() }));
    with!("copy_selection", |c| -> Res<String> {
        struct E(Box<EvalAltResult>);
        impl From<String> for E {
            fn from(e: String) -> E {
                E(e.into())
            }
        }
        crate::runner::copy_selection(c.b.as_ref(), |ms| wait(c, ms as i64).map_err(E))
            .map(|t| t.unwrap_or_default())
            .map_err(|e| e.0)
    });
    with!("open", |c, t: &str| c.b.open(t, "").map_err(|e| -> Box<EvalAltResult> { e.into() }));
    {
        let ctx = ctx.clone();
        engine.register_fn("open", move |t: &str, a: &str| -> Res<()> {
            ctx.b.open(t, a).map_err(|e| e.into())
        });
    }
    with!("run", |c, cmd: &str| c.b.run(cmd, false, true, &c.cancel).map_err(|e| -> Box<EvalAltResult> { e.into() }));
    with!("run_visible", |c, cmd: &str| c
        .b
        .run(cmd, true, false, &c.cancel)
        .map(|_| ())
        .map_err(|e| -> Box<EvalAltResult> { e.into() }));
    with!("window_exists", |c, t: &str| find_window(c.b.as_ref(), &WindowMatch::Title(t.to_string())).is_some());
    with!("activate", |c, t: &str| -> Res<bool> {
        match find_window(c.b.as_ref(), &WindowMatch::Title(t.to_string())) {
            Some(w) => {
                c.b.window_op(w.id, &WindowOp::Activate)?;
                Ok(true)
            }
            None => Ok(false),
        }
    });
    with!("active_title", |c| c.b.active_window().map(|w| w.title).unwrap_or_default());
    with!("active_app", |c| c.b.active_window().map(|w| w.exe).unwrap_or_default());
    with!("move_mouse", |c, x: i64, y: i64| c
        .b
        .mouse_move(x as i32, y as i32)
        .map_err(|e| -> Box<EvalAltResult> { e.into() }));
    with!("click", |c, x: i64, y: i64| click_at(c, Some((x, y)), crate::keys::Key::MouseLeft, 1));
    with!("click", |c| click_at(c, None, crate::keys::Key::MouseLeft, 1));
    with!("right_click", |c, x: i64, y: i64| click_at(c, Some((x, y)), crate::keys::Key::MouseRight, 1));
    with!("double_click", |c, x: i64, y: i64| click_at(c, Some((x, y)), crate::keys::Key::MouseLeft, 2));
    with!("mouse_pos", |c| {
        let (x, y) = c.b.cursor();
        let a: Array = vec![Dynamic::from(x as i64), Dynamic::from(y as i64)];
        a
    });
    with!("pixel", |c, x: i64, y: i64| c
        .b
        .pixel(x as i32, y as i32)
        .map(format_color)
        .unwrap_or_default());
    with!("notify", |c, t: &str, s: &str| c.b.notify(t, s));
    with!("message", |c, t: &str, s: &str| c.b.message(t, s));
    with!("ask", |c, q: &str| -> Res<String> {
        let spec = FieldSpec {
            name: q.to_string(),
            default: String::new(),
            options: Vec::new(),
        };
        match c.b.ask("MacroForge", &[spec]) {
            Some(v) => Ok(v.into_iter().next().unwrap_or_default()),
            None => {
                c.cancel.store(true, Ordering::SeqCst);
                err(STOPPED)
            }
        }
    });
    with!("get_var", |c, n: &str| c.vars.borrow().get(n).cloned().unwrap_or_default());
    with!("set_var", |c, n: &str, v: Dynamic| {
        c.vars.borrow_mut().insert(n.to_string(), v.to_string());
    });
    with!("log", |c, t: &str| c.output.borrow_mut().push(t.to_string()));
    with!("now", |c, f: &str| crate::template::format_time(&c.b.now(), f));
    with!("beep", |c| c.b.play_sound(&Sound::Beep));
    with!("media", |c, name: &str| -> Res<()> {
        let key = match name.to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
            "volume_up" => MediaKey::VolumeUp,
            "volume_down" => MediaKey::VolumeDown,
            "mute" => MediaKey::Mute,
            "play_pause" | "play" | "pause" => MediaKey::PlayPause,
            "next" => MediaKey::Next,
            "previous" | "prev" => MediaKey::Previous,
            "stop" => MediaKey::Stop,
            other => return err(format!("unknown media key \"{other}\"")),
        };
        let k = crate::keys::Key::Vk(key.vk());
        c.b.send(&[Event::down(k), Event::up(k)]).map_err(|e| e.into())
    });
    engine.register_fn("regex_replace", |t: &str, p: &str, w: &str| -> Res<String> {
        let re = regex::Regex::new(p).map_err(|e| format!("bad pattern: {e}"))?;
        Ok(re.replace_all(t, w).into_owned())
    });
    engine.register_fn("regex_match", |t: &str, p: &str| -> Res<bool> {
        let re = regex::Regex::new(p).map_err(|e| format!("bad pattern: {e}"))?;
        Ok(re.is_match(t))
    });
    engine
}

/// Runs a script. Macro variables are visible to it as `get_var` / `set_var`.
pub fn run(code: &str, ctx: &ScriptCtx) -> Result<(), String> {
    let engine = build(ctx);
    let mut scope = Scope::new();
    match engine.run_with_scope(&mut scope, code) {
        Ok(()) => Ok(()),
        Err(e) => {
            if ctx.cancel.load(Ordering::SeqCst) {
                Err(STOPPED.into())
            } else {
                Err(format!("Script: {e}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeBackend;

    fn ctx(fake: Arc<FakeBackend>) -> ScriptCtx {
        ScriptCtx {
            b: fake,
            vars: Rc::new(RefCell::new(HashMap::new())),
            cancel: Arc::new(AtomicBool::new(false)),
            output: Rc::new(RefCell::new(Vec::new())),
            held: Rc::new(RefCell::new(Vec::new())),
        }
    }

    #[test]
    fn scripts_drive_the_backend() {
        let fake = Arc::new(FakeBackend::new());
        let c = ctx(fake.clone());
        c.vars.borrow_mut().insert("count".into(), "3".into());
        let code = r##"
            let n = parse_int(get_var("count"));
            for i in 1..=n { type_text(`${i}`); }
            send_keys("Enter");
            set_clipboard("  hi  ");
            let c = clipboard();
            c.trim();
            type_text(c);
            set_var("total", n * 2);
            log("done " + active_app());
            if window_exists("notepad") { type_text("!"); }
            let s = regex_replace("a1b22", "\\d+", "#");
            type_text(s);
            sleep(250);
        "##;
        run(code, &c).unwrap();
        assert_eq!(fake.text(), "123\nhi!a#b#");
        assert_eq!(c.vars.borrow()["total"], "6");
        assert_eq!(c.output.borrow()[0], "done notepad.exe");
    }

    #[test]
    fn syntax_errors_and_runtime_errors() {
        assert!(check_syntax("let x = ;").is_err());
        assert!(check_syntax("let x = 1 + 2;").is_ok());
        let fake = Arc::new(FakeBackend::new());
        let e = run("send_keys(\"Ctrl+Nope\");", &ctx(fake)).unwrap_err();
        assert!(e.contains("nope") || e.contains("Nope"), "{e}");
    }

    #[test]
    fn eval_is_disabled_and_loops_stop() {
        assert!(check_syntax("eval(\"1\")").is_err());
        let fake = Arc::new(FakeBackend::new());
        let c = ctx(fake);
        c.cancel.store(true, Ordering::SeqCst);
        let e = run("loop { }", &c).unwrap_err();
        assert_eq!(e, STOPPED);
    }

    #[test]
    fn expressions() {
        assert_eq!(eval_expr("1 + 2 * 3").unwrap(), "7");
        assert_eq!(eval_expr("7 / 2.0").unwrap(), "3.5");
        assert_eq!(eval_expr("4.0 / 2.0").unwrap(), "2");
        assert!(eval_expr("1 +").is_err());
    }
}
