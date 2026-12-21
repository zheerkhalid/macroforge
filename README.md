<div align="center">

<img src="docs/assets/macroforge-icon.png" alt="MacroForge logo" width="128" height="128" />

# MacroForge

### Hotkeys, text snippets, remaps and macros, built from steps.

Automation for Windows, written in **Rust**.
MacroForge runs macros from hotkeys, mouse buttons, the time of day or things that happen on the PC. It expands abbreviations into text as you type, remaps keys, and records what you do so you can play it back. You build macros from a list of steps, and can add a few lines of script when you need more.

<p>
  <img alt="Platform" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=for-the-badge&logo=windows11&logoColor=white" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-B7410E?style=for-the-badge&logo=rust&logoColor=white" />
  <img alt="License" src="https://img.shields.io/badge/License-MIT-F5A623?style=for-the-badge" />
  <img alt="EXE size" src="https://img.shields.io/badge/EXE-8.8%20MB-0B7D6F?style=for-the-badge" />
</p>

<p>
  <img alt="Visual editor" src="https://img.shields.io/badge/editor-visual%20steps-3DE0B8?style=flat-square" />
  <img alt="Kurdish and Arabic" src="https://img.shields.io/badge/Kurdish%20%26%20Arabic-supported-0B7D6F?style=flat-square" />
  <img alt="Setup and portable" src="https://img.shields.io/badge/setup%20%2B%20portable-no%20runtimes-10C98F?style=flat-square" />
  <img alt="No admin" src="https://img.shields.io/badge/admin-not%20needed-10C98F?style=flat-square" />
  <img alt="No telemetry" src="https://img.shields.io/badge/telemetry-none-10C98F?style=flat-square" />
  <img alt="Tests" src="https://img.shields.io/badge/tests-136%20passing-10C98F?style=flat-square" />
  <img alt="Made by Zheer Khalid" src="https://img.shields.io/badge/made%20by-Zheer%20Khalid-FF5A4E?style=flat-square" />
</p>

[**Features**](#-features) ·
[**Screenshots**](#%EF%B8%8F-screenshots) ·
[**Download**](#-download) ·
[**Limits**](#%EF%B8%8F-limits) ·
[**Command line**](#%EF%B8%8F-command-line) ·
[**Build**](#%EF%B8%8F-build-from-source) ·
[**Developer**](#-developer)

<img src="docs/screenshots/macros.png" alt="MacroForge macro editor" width="900" />

</div>

---

> [!NOTE]
> **First release.** On a real PC, MacroForge's live tests sent input only to a test window of their own. In that window they checked:
> - typing Kurdish, Arabic and emoji text
> - pressing keys
> - a snippet expanding through the keyboard hook
> - a hotkey firing and a remap acting
> - the recorder
> - a mouse click
> - the fill-in dialog
>
> **New in 1.1.0, not tested yet on a real Copilot keyboard:** the Copilot key remap and the PowerToys import. The key events of the Copilot key (Win+Shift+F23: press, key repeat, release in any order, Shift held by hand, Ctrl+C while it is held) are checked by unit tests against the remapping logic and the hook's decisions, and the import by tests with sample PowerToys files. Reports are welcome.
>
> The tray icon, the `--run` handover and the run log were checked by starting the real program. The other actions (window steps, picture search, triggers such as USB drives and the network) are covered by `--selftest` and 146 unit tests against a pretend PC, not yet by everyday use. Reports are welcome.

## ✨ Features

<table>
<tr>
<td width="50%" valign="top">

### ⚡ Macros from steps
- A list of steps you drag into order; If / Else, Repeat and While blocks indent themselves
- Type or paste text (any language), press keys and shortcuts, hold and release keys
- Open programs, files, folders and web pages; run commands hidden or shown, and keep what they print
- Windows: bring to front, minimise, maximise, close, always on top, move, resize, snap to halves and quarters
- Mouse: click, move, drag and scroll, at a screen position, a position in the window, or **on a picture found on screen**
- Wait for a time, a window, a pixel colour or a picture
- Clipboard: copy the selection, change case, trim, regular-expression replace
- Variables, calculations, questions, notifications, sounds, media keys, lock the PC, screens off

</td>
<td width="50%" valign="top">

### ⌨️ Hotkeys that fit
- Global, or only in some apps (by program or window title)
- Chords, sequences like **Ctrl+K, Ctrl+P**, and prefix keys like **CapsLock & T**
- Mouse side buttons and the wheel
- **Double tap**, or **hold** for a set time (a short tap still types the key)
- A lone modifier, tapped on its own
- Press the shortcut to set it, instead of typing it
- A **conflict check**: your own hotkeys, Windows shortcuts, and shortcuts other programs have taken

</td>
</tr>
<tr>
<td valign="top">

### 📝 Text snippets
- Type `;addr` and get your address; expand at once or at the end of a word
- Placeholders: dates and times with offsets and formats, the clipboard, **where the caret ends up**, fill-in fields, choices, other snippets
- `;Addr` gives *Text*, `;ADDR` gives *TEXT*
- Per-app rules, folders, and a **searchable picker** (Ctrl+Alt+Space)
- **Works in Kurdish, Arabic and every other keyboard layout**: MacroForge reads characters, not keys, and types text as Unicode

</td>
<td valign="top">

### 🔁 Remaps and the recorder
- A key to another key (held as long as you hold it), to a shortcut, or switched off, everywhere or per app
- **A shortcut as the source too**, such as the **Copilot key** (Windows receives it as Win+Shift+F23): make it a Ctrl key again in two clicks, without the Start menu or Copilot popping up
- **Import from PowerToys Keyboard Manager**: a preview of every remap, with what cannot be brought over marked; PowerToys' files are only read
- No driver and no restart; nothing changes after you quit
- **Record** keys and clicks with their timing; typing becomes one step
- Edit every recorded step, set the speed and the number of repeats

</td>
</tr>
<tr>
<td valign="top">

### 🎯 Triggers
- An app starts, closes or comes to the front
- A time of day on chosen days, or every few minutes
- Some minutes without keyboard or mouse input
- A USB drive is plugged in, the clipboard changes, the network connects
- A new file appears in a folder (with a name pattern)
- Sign-in, when MacroForge starts with Windows

</td>
<td valign="top">

### 🧩 Script when you need it
- A **Script** step in a small, safe language (Rhai)
- The same actions as the steps: `type_text`, `send_keys`, `clipboard`, `activate`, `click`, `run`, `ask`, `notify` …
- Shares variables with the other steps
- No files, no network, and a limit on how long a script runs

</td>
</tr>
<tr>
<td valign="top">

### 🛑 Safe by design
- **The stop key** (Ctrl+Alt+Esc, or Pause) stops every macro and the recorder, always, even when MacroForge is paused
- Imported macros that run commands, open programs or run scripts **show what they start and ask** before their first run
- Keys are only kept while you record, and recordings never leave the PC

</td>
<td valign="top">

### 🔒 Small and private
- No network requests, no telemetry, no account
- Runs with normal user rights
- Profiles (Work, Gaming…), a master switch, a run log of macros, snippets and remaps (names only, never typed text)
- Import and export as JSON
- Tray icon, start with Windows, dark and light themes
- One EXE; the C runtime is linked in

</td>
</tr>
</table>

## 🖼️ Screenshots

<table>
<tr>
<td width="50%" align="center"><b>Script step</b><br><img src="docs/screenshots/script.png" alt="Script step" /></td>
<td width="50%" align="center"><b>Text snippets</b><br><img src="docs/screenshots/snippets.png" alt="Text snippets" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Kurdish snippet</b><br><img src="docs/screenshots/kurdish.png" alt="Kurdish snippet" /></td>
<td width="50%" align="center"><b>Key remapping</b><br><img src="docs/screenshots/remaps.png" alt="Key remapping" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Recorder</b><br><img src="docs/screenshots/recorder.png" alt="Recorder" /></td>
<td width="50%" align="center"><b>Hotkeys and conflicts</b><br><img src="docs/screenshots/hotkeys.png" alt="Hotkeys and conflicts" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Run log</b><br><img src="docs/screenshots/log.png" alt="Run log" /></td>
<td width="50%" align="center"><b>Settings</b><br><img src="docs/screenshots/settings.png" alt="Settings" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>About</b><br><img src="docs/screenshots/about.png" alt="About" /></td>
<td width="50%" align="center"><b>Light theme</b><br><img src="docs/screenshots/light-theme.png" alt="Light theme" /></td>
</tr>
<tr>
<td width="50%" align="center"><b>Import from PowerToys Keyboard Manager</b><br><img src="docs/screenshots/powertoys-import.png" alt="Import from PowerToys Keyboard Manager" /></td>
<td width="50%" align="center"></td>
</tr>
</table>

<sub>Screenshots use the built-in demo mode (<code>MacroForge.exe --demo</code>), with invented macros on a pretend PC.</sub>

## 📥 Download

Get it from the [**latest release**](https://github.com/zheerkhalid/macroforge/releases/latest):

| File | What it is |
|---|---|
| `MacroForge-Setup.exe` | Installer with shortcuts, an optional start-with-Windows entry and an uninstaller |
| `MacroForge-x.y.z-portable-x64.zip` | Portable: unzip and run |
| `MacroForge.exe` | The bare 8.8 MB EXE |

MacroForge does not need administrator rights. Your macros, snippets and settings are kept in `%LOCALAPPDATA%\MacroForge` (`macroforge.json`, with a backup of the previous version).

## ⚠️ Limits

- **Windows that run as administrator.** Windows does not let a normal program send keys or clicks to them, or remap keys while they are in front. Start MacroForge as administrator if you need that.
- **The sign-in, lock and UAC screens** are out of reach for every program. Ctrl+Alt+Del and Win+L always stay with Windows.
- Remapping works through a keyboard hook, not a driver. A few games that read the keyboard directly may see the original keys.
- Picture search compares pixels. Take the picture at the same display scale and colours as where it will be found.
- Snippets react to what you type. They do not see text pasted or typed by another program, and a click or an arrow key starts the word over.
- Triggers are checked every half second, and folders every two seconds. They are meant for everyday automation, not split-second timing.

## ⌨️ Command line

| Command | What it does |
|---|---|
| `MacroForge.exe --run "Morning setup"` | Run a macro (handed to the running MacroForge when there is one) |
| `MacroForge.exe --list` | List your macros and their triggers |
| `MacroForge.exe --stop` | Stop every running macro |
| `MacroForge.exe --background` | Start in the notification area only |
| `MacroForge.exe --quit` | Ask the running MacroForge to exit |

## 🏗️ Build from source

Requires Rust (stable, MSVC toolchain) on Windows.

```powershell
git clone https://github.com/zheerkhalid/macroforge
cd macroforge
cargo build --release
# -> target\release\MacroForge.exe
cargo test --lib
```

| Command | What it does |
|---|---|
| `MacroForge.exe --demo` | Invented macros on a pretend PC; nothing is typed, clicked or saved |
| `MacroForge.exe --screenshot out.png --view snippets [--light]` | Render a page of the demo to a 1280 x 800 PNG |
| `MacroForge.exe --selftest` | Run the engine against the pretend PC and check the results |
| `cargo test --test live` | Live input tests. They type and click only in a window they open themselves, and are skipped when the PC is locked or that window is not in front |
| `scripts\package.ps1` | Build the EXE, the portable ZIP and the installer |

The engine (hotkey matching, snippets, remaps, steps, triggers, templates, scripts) is plain Rust with no Windows calls, tested against a pretend backend. The icon is drawn in code at build time. The C runtime is linked statically, so the EXE runs on a clean Windows install.

## 👨‍💻 Developer

<table>
<tr>
<td align="center" width="140">
  <a href="https://zheer.dev">
    <img src="docs/assets/zheer-logo.png" alt="Zheer Khalid logo" width="110" />
  </a>
</td>
<td>

**Designed and developed by [Zheer Khalid](https://zheer.dev)**

🌐 Website: **[zheer.dev](https://zheer.dev)**  
🐙 GitHub: **[@zheerkhalid](https://github.com/zheerkhalid)**  
🧩 All the Forge apps in one place: **[ForgeDock](https://github.com/zheerkhalid/forgedock)**

If MacroForge is useful to you, a ⭐ on the repo is appreciated.

</td>
</tr>
</table>

## 📄 License

MIT © 2026 [Zheer Khalid](https://zheer.dev). See [`LICENSE`](LICENSE).

<div align="center">
<sub>Built with 🦀 Rust and ❤️ by <a href="https://zheer.dev">zheer.dev</a></sub>
</div>
