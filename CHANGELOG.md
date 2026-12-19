# Changelog

All notable changes to MacroForge are listed here, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the version numbers follow [Semantic Versioning](https://semver.org/).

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
