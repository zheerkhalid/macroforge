//! The start-with-Windows entry (a per-user Run value). Tests and the demo
//! use [`DryRun`], which only remembers what it was asked to do.

use std::sync::Mutex;

pub trait Startup: Send + Sync {
    fn enabled(&self) -> bool;
    fn set(&self, on: bool) -> Result<(), String>;
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
pub const RUN_VALUE: &str = "MacroForge";

/// The command line stored in the entry.
pub fn command_line(exe: &str) -> String {
    format!("\"{exe}\" --background --login")
}

/// The real entry in HKEY_CURRENT_USER.
pub struct Registry {
    pub value: String,
}

impl Default for Registry {
    fn default() -> Self {
        Registry {
            value: RUN_VALUE.into(),
        }
    }
}

impl Startup for Registry {
    fn enabled(&self) -> bool {
        winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey(RUN_KEY)
            .and_then(|k| k.get_value::<String, _>(&self.value))
            .is_ok()
    }

    fn set(&self, on: bool) -> Result<(), String> {
        let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .create_subkey(RUN_KEY)
            .map_err(|e| e.to_string())?;
        if on {
            let exe = std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "MacroForge.exe".into());
            key.set_value(&self.value, &command_line(&exe))
                .map_err(|e| e.to_string())
        } else {
            match key.delete_value(&self.value) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        }
    }
}

/// Changes nothing; remembers the state and every request.
#[derive(Default)]
pub struct DryRun {
    pub state: Mutex<bool>,
    pub requests: Mutex<Vec<bool>>,
}

impl Startup for DryRun {
    fn enabled(&self) -> bool {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, on: bool) -> Result<(), String> {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = on;
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).push(on);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_run_records_without_touching_the_registry() {
        let d = DryRun::default();
        assert!(!d.enabled());
        d.set(true).unwrap();
        assert!(d.enabled());
        d.set(false).unwrap();
        assert_eq!(*d.requests.lock().unwrap(), vec![true, false]);
        assert_eq!(
            command_line("C:\\Apps\\MacroForge.exe"),
            "\"C:\\Apps\\MacroForge.exe\" --background --login"
        );
    }
}
