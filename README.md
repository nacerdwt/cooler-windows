# Cooler Windows

A Windows 11 desktop customizer written in Rust: an animated island (notch), a dock, a Control Center, desktop widgets and wallpapers, all dressed by templates you can change completely.

Needs **Windows 11 24H2 or newer** (build 26100+), 64-bit.

## Install

Run `CoolerWindows-Setup-1.0.0.exe`. It installs for your user only and never asks for administrator rights. Windows may warn about an unknown publisher, because the installer isn't signed: choose **More info**, then **Run anyway**.

To update, run a newer installer over it. Your templates and settings are kept.

To remove it, use **Settings > Apps**. The uninstaller gives you back your taskbar, wallpaper and every Windows setting it changed, and asks whether to delete your templates.

## What is in it

- **Templates:** Dark glass, Liquid Glass, Minimalist black and Pink ribbon. Save, import and export your own.
- **Design:** frosted, clear or solid panels, any color, edges, roundness, spacing and decorations. For everything at once or for one part only.
- **Island:** eyes that follow the mouse, music, clipboard, sound and stats.
- **Dock, Control Center and widgets**, plus a builder for your own widgets.
- **Rules** that switch templates by time, app, game or battery saver.
- **System:** desktop icons, Start menu, File Explorer, window corners and the old taskbar.

Emergency exit: **Ctrl + Alt + Shift + X** closes the desktop and brings the taskbar back.

## The programs

| File | What it does |
|---|---|
| `cooler-windows.exe` | The app window. It uses nothing once you close it. |
| `cooler-shell.exe` | The desktop: island, dock, Control Center and widgets. |
| `cooler-engine.exe` | Tray icon and Windows tweaks. Remembers what you had before. |
| `cooler_tap.dll` | Taskbar helper for the engine. |

Settings are in `%APPDATA%\CoolerWindows`, with `shell.log` and `engine.log` for when something looks wrong.

## Work on it

1. Install the Visual Studio Build Tools with "Desktop development with C++", and Rust from https://rustup.rs.
2. Run `.\dev` to build and start everything. Run it again after a change.
3. Run `build.bat` for the small, fast version in `target\release`.
4. To make the installer, install NSIS and run `makensis installer\cooler-windows.nsi`.

```
crates/core       settings, templates, looks and layout (shared by all)
crates/shell      the desktop, drawn with Windows.UI.Composition
crates/settings   the app window (Slint, in ui/*.slint)
crates/engine     tray icon and Windows tweaks
crates/tap        taskbar helper DLL
installer         the NSIS installer
```

Every push is built and tested on GitHub. For a release: change `version` in `Cargo.toml` and `assets/app.rc`, then push a tag such as `v1.0.1`. The installer is attached to the release by itself.
