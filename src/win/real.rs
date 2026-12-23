//! The [`Backend`] that acts on the real PC.

use super::input::{self, MAGIC_SEND};
use super::{clip, dialogs, screen, system, windows as wins};
use crate::backend::{Backend, Bitmap, Rect, WinInfo};
use crate::matcher::Event;
use crate::model::{Sound, SystemAction, WindowOp};
use crate::template::FieldSpec;
use jiff::civil::DateTime as NaiveDateTime;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

pub type Notifier = Arc<dyn Fn(&str, &str) + Send + Sync>;

pub struct RealBackend {
    notifier: Notifier,
}

impl RealBackend {
    pub fn new(notifier: Notifier) -> RealBackend {
        RealBackend { notifier }
    }
}

/// Replaces `%NAME%` with environment variables (unknown names stay as written).
pub fn expand_env(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 && !after[..end].contains(char::is_whitespace) => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Runs a command line through cmd.exe. Hidden commands that are waited for
/// return what they printed (as UTF-8).
pub fn run_command(command: &str, visible: bool, wait: bool, cancel: &AtomicBool) -> Result<String, String> {
    let mut cmd = std::process::Command::new("cmd.exe");
    if visible {
        cmd.raw_arg(format!("/C {command}"));
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    } else {
        cmd.raw_arg(format!("/D /C chcp 65001 >nul & {command}"));
        cmd.creation_flags(CREATE_NO_WINDOW);
        if wait {
            cmd.stdout(std::process::Stdio::piped());
            cmd.stderr(std::process::Stdio::piped());
        } else {
            cmd.stdout(std::process::Stdio::null());
            cmd.stderr(std::process::Stdio::null());
        }
        cmd.stdin(std::process::Stdio::null());
    }
    let mut child = cmd.spawn().map_err(|e| format!("Could not start the command: {e}"))?;
    if !wait {
        return Ok(String::new());
    }
    // Stopping must end what the command started, too, not only cmd.exe.
    let job = Job::around(&child);
    type Output = std::sync::Arc<std::sync::Mutex<Vec<u8>>>;
    let reader = |pipe: Option<Box<dyn Read + Send>>| -> (std::thread::JoinHandle<()>, Output) {
        let all = Output::default();
        let to = all.clone();
        let t = std::thread::spawn(move || {
            let Some(mut p) = pipe else { return };
            let mut buf = [0u8; 16 * 1024];
            while let Ok(n) = p.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut v) = to.lock() {
                    v.extend_from_slice(&buf[..n]);
                }
            }
        });
        (t, all)
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    loop {
        if cancel.load(Ordering::SeqCst) {
            if let Some(j) = &job {
                j.end();
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err("Stopped".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // A program left running in the background keeps the pipes
                // open: take what was printed and go on.
                for _ in 0..40 {
                    if out.0.is_finished() && err.0.is_finished() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                let o = out.1.lock().map(|v| v.clone()).unwrap_or_default();
                let e = err.1.lock().map(|v| v.clone()).unwrap_or_default();
                let text = decode(&o);
                if !status.success() && text.trim().is_empty() {
                    let msg = decode(&e).trim().to_string();
                    return Err(if msg.is_empty() {
                        format!("The command ended with code {}.", status.code().unwrap_or(-1))
                    } else {
                        msg
                    });
                }
                return Ok(text);
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// A command and everything it starts.
struct Job(windows::Win32::Foundation::HANDLE);

impl Job {
    fn around(child: &std::process::Child) -> Option<Job> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
        // SAFETY: the job handle is owned by the returned value.
        unsafe {
            let job = Job(CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?);
            AssignProcessToJobObject(job.0, windows::Win32::Foundation::HANDLE(child.as_raw_handle())).ok()?;
            Some(job)
        }
    }

    fn end(&self) {
        // SAFETY: our own job.
        let _ = unsafe { windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: closes our own handle; what still runs in the job goes on.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Command output: UTF-8 when it is valid UTF-8, else the console code page.
fn decode(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    // SAFETY: converts into a buffer of the size asked for first.
    unsafe {
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        if n <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut buf = vec![0u16; n as usize];
        MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut buf));
        String::from_utf16_lossy(&buf)
    }
}

impl Backend for RealBackend {
    fn send(&self, events: &[Event]) -> Result<(), String> {
        input::send_events(events, MAGIC_SEND)
    }

    fn type_text(&self, text: &str) -> Result<(), String> {
        input::type_text(text, MAGIC_SEND)
    }

    fn modifiers_down(&self) -> u8 {
        input::modifiers_down()
    }

    fn release_modifiers(&self) {
        input::release_modifiers()
    }

    fn mouse_move(&self, x: i32, y: i32) -> Result<(), String> {
        input::move_mouse(x, y)
    }

    fn cursor(&self) -> (i32, i32) {
        input::cursor()
    }

    fn clipboard_text(&self) -> Option<String> {
        clip::get_text()
    }

    fn set_clipboard_text(&self, text: &str) -> Result<(), String> {
        clip::set_text(text)
    }

    fn clear_clipboard(&self) -> Result<(), String> {
        clip::clear()
    }

    fn clipboard_save(&self) -> crate::backend::ClipSave {
        super::clip::save()
    }

    fn clipboard_restore(&self, saved: &crate::backend::ClipSave) -> Result<(), String> {
        super::clip::restore(saved)
    }

    fn set_clipboard_passing(&self, text: &str) -> Result<(), String> {
        super::clip::set_passing(text)
    }

    fn clipboard_seq(&self) -> u32 {
        clip::seq()
    }

    fn open(&self, target: &str, args: &str) -> Result<(), String> {
        super::shell_open(&expand_env(target.trim()), &expand_env(args), None)
    }

    fn run(&self, command: &str, visible: bool, wait: bool, cancel: &AtomicBool) -> Result<String, String> {
        run_command(command, visible, wait, cancel)
    }

    fn windows(&self) -> Vec<WinInfo> {
        wins::windows()
    }

    fn active_window(&self) -> Option<WinInfo> {
        wins::active_window()
    }

    fn window_op(&self, id: isize, op: &WindowOp) -> Result<(), String> {
        wins::window_op(id, op)
    }

    fn work_area(&self, id: isize) -> Rect {
        wins::work_area(id)
    }

    fn pixel(&self, x: i32, y: i32) -> Option<u32> {
        screen::pixel(x, y)
    }

    fn capture(&self) -> Option<(Rect, Bitmap)> {
        let area = screen::virtual_screen();
        screen::capture(area).map(|b| (area, b))
    }

    fn load_image(&self, path: &str) -> Result<Bitmap, String> {
        Bitmap::load(&expand_env(path))
    }

    fn notify(&self, title: &str, text: &str) {
        (self.notifier)(title, text)
    }

    fn message(&self, title: &str, text: &str) {
        dialogs::message(title, text)
    }

    fn ask(&self, title: &str, fields: &[FieldSpec]) -> Option<Vec<String>> {
        dialogs::ask(title, fields)
    }

    fn confirm(&self, title: &str, text: &str) -> bool {
        dialogs::confirm(title, text)
    }

    fn play_sound(&self, sound: &Sound) {
        match sound {
            Sound::File(p) => system::play_sound(&Sound::File(expand_env(p))),
            other => system::play_sound(other),
        }
    }

    fn system(&self, action: SystemAction) -> Result<(), String> {
        match action {
            SystemAction::LockPc => system::lock_pc(),
            SystemAction::DisplayOff => system::display_off(),
        }
    }

    fn file_exists(&self, path: &str) -> bool {
        std::path::Path::new(&expand_env(path)).exists()
    }

    fn now(&self) -> NaiveDateTime {
        super::system::local_now()
    }

    fn sleep(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_variables() {
        std::env::set_var("MACROFORGE_TEST_VAR", "C:\\Data");
        assert_eq!(expand_env("%MACROFORGE_TEST_VAR%\\x.txt"), "C:\\Data\\x.txt");
        assert_eq!(expand_env("100% sure"), "100% sure");
        assert_eq!(expand_env("%NOT_SET_ANYWHERE_123%"), "%NOT_SET_ANYWHERE_123%");
        assert_eq!(expand_env("plain"), "plain");
    }

    #[test]
    fn hidden_commands_return_their_output() {
        let cancel = AtomicBool::new(false);
        let out = run_command("echo sallaw", false, true, &cancel).unwrap();
        assert!(out.contains("sallaw"), "{out}");
        assert_eq!(decode("سڵاو".as_bytes()), "سڵاو");
        assert!(run_command("exit /b 3", false, true, &cancel).is_err());
    }
}
