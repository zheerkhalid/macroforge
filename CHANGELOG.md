# Changelog

All notable changes to MacroForge are listed here, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the version numbers follow [Semantic Versioning](https://semver.org/).

## [1.1.3] - 2026-12-23

### Fixed

- **Pasting a snippet keeps what was on the clipboard**: pictures, copied files and formatted text, not only plain text. The pasted text stays out of the clipboard history (Win+V), and something you copy meanwhile is not overwritten.
- **A macro switched on later no longer starts at once** for programs already running, drives already connected or the current clipboard. The same goes for switching triggers or MacroForge back on.
- **A damaged or locked data file is never written over.** It is kept under another name, the backup of the previous save is used, and MacroForge says so.
- Stopping a macro ends the command it is waiting for, with everything that command started, and is logged as Stopped, not Failed. A program a command leaves in the background no longer holds up the macro.
- The stop key works in the middle of a long typed text. If the stop key in Settings is not valid, Ctrl+Alt+Esc stops macros.
- "Copy the selection" gives an empty text when nothing is selected, not what was copied earlier.
- Snippets that paste or place the cursor wait for Shift to be let go of, so that Ctrl+V does not become Ctrl+Shift+V.
- "Page Down", "Volume Up" and the like can be written with a space in a list of keys.
- Variables such as `{timeout}` or `{timestamp}` are no longer taken for dates.
- Recorder: two clicks on the same place seconds apart are not a double click; drags, stray releases and mouse buttons left down are handled when mouse moves are not recorded.
- "Move and resize" works on a maximised or minimised window. Per-app settings no longer mix up programs after a restart of the app.
- "Hold or release a key": key names can be typed. A While loop's colour and pattern are checked like those of If.
- Remaps are shown as on with every profile, as they are. The confirmation of an imported script shows how many lines it has. An `&` in the label of a fill-in field is shown.
- Quitting from the tray writes the last remap uses to the log file.

## [1.1.2] - 2026-12-23

### Fixed

- **Closing the window no longer leaves it on screen as "Not responding".** With "keep running in the tray" on, the closed window was never really removed. Ending the frozen window from Task Manager also ended MacroForge, and with it every remap and hotkey.
- **The Copilot key remap (and other Win shortcuts) now work with a remote desktop window in front.** Programs such as AnyDesk take the Windows key for themselves before MacroForge sees it, so Win+Shift+F23 arrived without its Win, was not remapped, and was missing from the Run log. MacroForge now puts itself first in line again after every window change.
- Holding the stop key or the on/off shortcut acts once, not over and over.
- Keys let go of on the lock screen or in an administrator prompt are no longer treated as still held.
- Stopping macros while a remapped Ctrl, Alt, Shift or Win is held no longer leaves that modifier stuck for hotkeys.
- Caps Lock is tracked correctly for snippets while its key is held, or used as a prefix (`CapsLock & J`).
- Sequences whose second step has another modifier (`Ctrl+K, Shift+S`) work.
- Double tap: another key between the two taps now cancels it (Ctrl+C, Ctrl+V is not "Ctrl twice").
- Press-and-hold works for a modifier on its own, such as holding Right Ctrl. Ctrl+click no longer counts as tapping Ctrl alone.

## [1.1.1] - 2026-12-21

### Fixed

- **Remaps now show up in the Run log.** A remap press is logged with the remap's own keys, such as "Copilot key → LCtrl", started by "Remap". Presses less than a minute apart are counted in one line that is updated in place ("used 14 times", with the first and last time); key repeat while the key is held does not count. The hook only notes the remap's id in a fixed, lock-free ring (no waiting, no allocation while Windows waits for it); the engine writes the log.
- **Snippet expansions now show up in the Run log** the same way, by the snippet's name and abbreviation only, never by the text it expands to. A cancelled fill-in form is logged as not run, a failure with its reason. Expansions from the snippet picker are marked as such.
- The log also notes when remaps are turned off or on (in Settings, by pausing MacroForge from the window, the tray or the on/off shortcut).

### Added

- Settings: **Log remap use** (on by default), next to "Keep a run log". Remap use is logged only when both are on. Files from 1.1.0 load with it on.
- Run log page: a filter for **All / Macros / Snippets / Remaps**, next to the existing "Problems" filter. Long failure reasons are shortened in the list (the whole text is in the tooltip) so the Took column stays in view.

## [1.1.0] - 2026-12-21

### Added

- **Shortcuts as the source of a remap.** A remap can now start from a key pressed with modifiers, not only from a single key, and become a key (held as long as the shortcut's key is held), a shortcut, or nothing. The modifiers of the shortcut are let go of for the apps (behind a harmless key, so releasing Win or Alt does not open the Start menu or a menu bar) and their real release is kept from the apps later. Other modifiers held at the same time stay down, and the remap also works with them held.
- **The Copilot key** as a ready-made source: pick "Copilot key" from the list next to the key field, or press it. Windows receives it as Win+Shift+F23; MacroForge explains this on the page. When there is no Copilot remap yet, the page offers "Make it Left Ctrl" and "Make it Right Ctrl" in one click. As Ctrl it is held as long as the key is held, so Ctrl+C, Ctrl+click and the rest work.
- **Import from PowerToys Keyboard Manager** (Key remapping page). Reads the active configuration (only reads) and shows every remap before importing: key remaps, shortcut remaps (global and per app, which become per-app remaps), keys and shortcuts that type text, start a program or open an address (these become macros in a "PowerToys" folder), and two-key chords (macros with a two-step hotkey). What cannot be brought over is marked with the reason, and remaps already in MacroForge are left out. When PowerToys is running, the preview says so and reminds you to switch the same remaps off there.
- The key fields on the remapping page keep what you type until it is a valid key, and have a list of common keys.

### Security

- The date and time library chrono, now unmaintained (RUSTSEC-2026-0543), is replaced by jiff. The local time now comes straight from Windows. Date placeholders such as `{date:%A %-d %B %Y}` give the same text as before.

### Changed

- The "from" key of a remap is now saved as text that may hold modifiers ("Shift+Win+F23"). Files from 1.0 load unchanged and single-key remaps are saved exactly as before. MacroForge 1.0 cannot read a library that has a shortcut-source remap in it.

## [1.0.2] - 2026-12-19

### Security

- Updated dependencies: security fixes. serde_json 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650, RUSTSEC-2026-0659); yanked serde and owned_ttf_parser versions replaced.

### Changed

- Code tidied for the current Rust linter (clippy); no change in behaviour.

## [1.0.1] - 2026-12-06

### Fixed

- The stop key now stops running macros straight from the keyboard hook. Before, it waited for the engine thread, so it did nothing while the tray menu was open or while a file trigger was reading a slow or missing network folder.
- `MacroForge.exe --run` without a running MacroForge now watches the stop key (and Pause) too. Before, a macro started that way could not be stopped.
- Keys a script held with `key_down` and did not let go of (or let go of only after an error) are now released when the macro ends. Before, Shift or Ctrl could stay stuck down.
- A remapped key held down while MacroForge was paused, or while remapping was switched off, now still releases its target. Before, CapsLock mapped to Ctrl could leave Ctrl stuck down.
- An imported macro with no commands of its own that runs another imported macro with a command, a program or a script now asks first, and shows what the other macro would start. Before, this got round the question.
- A snippet pasted through the clipboard no longer sets off "the clipboard changes" triggers.
- When the clock is put back (daylight saving ends), "every few minutes" triggers keep going instead of pausing for an hour. A time-of-day trigger no longer fires twice in the repeated hour.
- A watched folder that disappears and comes back (a USB drive taken out and put back) no longer starts the macro once for every file already in it.
- Trigger wording: "When a file like invoice*.pdf appears in …" instead of "When a invoice*.pdf file appears in …".

## [1.0.0] - 2026-12-06

First release.

### Added

- **Macros** built from a list of steps that can be dragged into a new order:
  - typing text in any language, Kurdish and Arabic included, and pasting it
  - pressing keys and shortcuts, and holding or releasing a key
  - opening programs, files, folders and web addresses, and running commands (hidden or shown, optionally keeping what they print)
  - window actions: bring to front, minimise, maximise, restore, close, always on top, move and resize, and snap to halves, quarters or the centre
  - mouse clicks, moves, drags and scrolling, at screen positions, positions in the window, offsets, or on a picture found on screen
  - waiting for a time, a window, a pixel colour or a picture
  - If / Else, Repeat and While blocks, leaving a loop, and running another macro
  - clipboard steps: copy the selection, read it, set it, clear it, and change it (upper, lower and title case, trim, regular-expression replace)
  - variables, calculations and questions to the user
  - notifications, messages, sounds, media and volume keys, locking the PC and turning the screens off
  - a script step
- **Hotkeys**:
  - global or per app (by program name or window title)
  - chords, two-to-four-step sequences (Ctrl+K, Ctrl+P), and prefix keys (CapsLock & T)
  - mouse buttons and the wheel
  - double tap, and hold for a set time
  - a lone modifier tapped on its own
- **Text snippets**:
  - placeholders for dates and times (with offsets and formats), the clipboard, the caret position, fill-in fields and choices, other snippets, variables and random numbers
  - expansion as soon as typed or at the end of a word
  - case matching, per-app rules and folders
  - a searchable picker (Ctrl+Alt+Space)
  - works in every keyboard layout
- **Key remapping**: a key to another key, to a shortcut, or switched off, everywhere or per app. No driver and no restart.
- **Recorder** for keys and clicks, with their timing. Typing is grouped into one step. The result can be edited, and you can set its speed and how many times it repeats.
- **Triggers**: an app starts, closes or comes to the front; a time of day on chosen days; every few minutes; idle time; a USB drive; a clipboard change; sign-in; the network connecting; a new file in a folder.
- **Scripting** in a small, safe embedded language (Rhai), with functions for the same actions as the steps, and limits on how long a script runs.
- **The stop key**:
  - Ctrl+Alt+Esc, and Pause, stop every macro and the recorder
  - always active, even when MacroForge is paused
  - never remapped
- **Profiles** that switch folders of macros, snippets and remaps on together. There is also a master on/off switch (tray menu, header, optional hotkey).
- **Conflict check**: your own hotkeys against each other, against Windows shortcuts, and against shortcuts other running programs have registered.
- **Import and export** as JSON. Imported macros that run commands, open programs or run scripts show what they start and ask before their first run.
- Run log, tray icon and menu, start with Windows, dark and light themes.
- Command line: `--run "<macro>"`, `--list`, `--stop`, `--quit`, `--background`, `--demo`, `--screenshot`, `--selftest`.
- Installer (per user, no administrator rights), portable ZIP and bare EXE.
