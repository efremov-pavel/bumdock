# bumdock

**English** · [Русский](README.ru.md)

**A modern, lightweight dock for Windows in the macOS style.**

bumdock is a minimalist quick-launch dock for Windows 10 and 11. No unnecessary "just in case"
features and no "ancient themes": just the icons you need, smooth animation and settings that
really change how it looks. Launch it and get to work.

![bumdock panel](docs/img/dock.png)

## Why bumdock

- **Your own icons.** Any item's icon can be replaced with your own (PNG, ICO or the icon from an
  `.exe`): the picture is copied into the dock's folder, stored as a relative path and moves with
  it. Not happy with it — pick the standard one.
- **Nothing extra.** No weather, no search, no widgets, no background services: just the panel
  with apps, the trash bin, separators and a settings window. One small `.exe`, no dependencies to
  install.
- **Minimal memory use at idle.** When the cursor is away from the panel and nothing is happening,
  the dock draws no frames and gives its working set back to the system — **about 0.3–0.5 MB**
  in Task Manager (working set ~1 MB, privately reserved ~7 MB). For comparison: most docks need
  tens of megabytes.
- **Fits where you want it.** Any monitor and any screen edge — bottom, top, left or right;
  percentage alignment; "on the desktop" or "always on top" layer; autostart.
- **Install or carry on a flash drive.** A per-user installer (no administrator rights) with
  shortcuts and uninstall — or a portable zip you can carry around.

## Features

- **Appearance** — icon size, spacing, magnification, response speed, panel transparency and
  corner radius, padding, dark/light theme.
- **Efficiency** — at idle the working set drops to ~0.3–0.5 MB and frames are drawn only when
  something changes.
- **Position** — any monitor, any screen edge (bottom/top/left/right), percentage alignment,
  screen edge offset, "on the desktop" or "always on top" layer.
- **Icon magnification** — spring animation under the cursor; the panel grows symmetrically from
  the center.
- **Running indicators** — a dot under a running app (white, black or off).
- **App launching** — "single session" (a second click activates, minimizes or restores the window,
  like the taskbar) or "multiple sessions".
- **Open apps** — temporary icons of apps that are not on the panel; such an icon can be
  **Pinned** from its context menu.
- **Drag and drop** — reorder icons, drop files and shortcuts onto the panel with neighbours
  smoothly making room; a shortcut is turned into the program's path, so the dock does not depend
  on the shortcut on the desktop.
- **Trash bin** — empty/full, with "Empty trash".
- **Separators** — thickness, transparency, color, padding.
- **Languages** — English and Russian are built in, 10 more (de, fr, es, pt, it, pl, zh, ja, ko,
  tr) are loaded from files; you can add your own.

## Installation

Ready-made builds are in **Releases**. The program is the same, only the delivery method differs.

### Installer

`bumdock-setup-0.1.0.exe` installs the app for the current user into
`%LOCALAPPDATA%\Programs\bumdock` (administrator rights are not required), creates Start menu and
(optionally) desktop shortcuts, an uninstall entry in Apps and an "Autostart" option. Settings
and icons are stored next to the program.

### Portable version

`bumdock-portable-0.1.0.zip` — extract to any folder (or a flash drive) and run `bumdock.exe`.
Nothing is installed; settings and icons live in the same folder, so the folder can be moved as a
whole.

### Default setup

On a clean install the panel contains: File Explorer, Notepad, Command Prompt, Calculator, Control
Panel, PowerShell, Task Manager, a separator and the trash bin. Default settings: English
language, dark panel, "Open apps" shown, icons 80 px, magnification 1.8.

### Requirements

- Windows 10 or Windows 11, **64-bit (x64)**;
- there is no 32-bit build (32-bit Windows 10 is not supported);
- on Windows 11 ARM the x64 build runs under emulation.

## Usage

- **Right-click the panel** → "Settings", "Add", "Lock", "Quit".
- **Right-click an icon** → "Edit", "Remove", change icon; on a temporary icon of a running app
  — "Pin".
- **Add an app** — drag a shortcut or an `.exe` onto the panel, or use "New item…".
- **Hover the cursor** — the icon magnifies; dragging changes the order.

See the [user guide](docs/USAGE.en.md) for details.

### Custom icons

Any item's icon can be replaced with your own: right-click the icon → **Edit** → **Change** →
pick a PNG/ICO (or an `.exe` — the dock takes the icon from the program). The picture is copied
into the `icons\` folder next to the config, the settings store a relative path, so the dock
folder can be moved. If a custom icon file is missing, the program's standard icon is used.

![Replacing an icon with a custom one](docs/img/custom-icon.png)

In this screenshot Notepad uses a custom icon.

![Settings](docs/img/settings.png)

## Where settings are stored

```
config.json   settings and the list of items
icons\        custom icons (PNG); paths in the config are relative
lang\         additional languages
```

They live **next to `bumdock.exe`** if the folder is writable (this is how the installer and the
portable version work). If the program runs from a read-only folder (for example
`C:\Program Files`), data moves to `%APPDATA%\BumDock`.

Settings are saved immediately after each change, with an atomic write (temp file → flush to disk
→ rename), so a write can never be left half done.

## Building from source

You need Rust (MSVC toolchain), Windows and the dependencies from `Cargo.toml` (`windows`,
`tiny-skia`, `image`, `serde`, `serde_json`).

```powershell
cargo build --release          # target\release\bumdock.exe
```

Installer (Inno Setup 7) and portable archive:

```powershell
& "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe" "packaging\bumdock.iss"
# dist\bumdock-setup-0.1.0.exe
```

Details, including building the distributions and testing the installer, are in the
[development guide](docs/DEVELOPMENT.en.md).

## Project layout

```
src\main.rs            window, frame loop, animation, mouse, menu, app launching, indicators, OLE drag-and-drop
src\render.rs          layout and drawing of the panel, icons, dots, gap (tiny-skia)
src\config.rs          settings, defaults, loading / atomic saving
src\menu.rs            popup menu and antialiased shapes (DIB + AlphaBlend)
src\settings.rs        settings window (GDI)
src\element_dialog.rs  create/edit element dialog
src\icon.rs            icon loading (resources, PNG, Windows shell)
src\i18n.rs            English in code, built-in Russian table, external languages
src\monitors.rs        monitors and work areas
src\sysui.rs           autostart and system calls
assets\                application icon (svg/png/ico), trash icons
packaging\             Inno Setup script and distribution README
docs\                  guides and presentation
lang\                  10 external translations
```

## Documentation

- [User guide](docs/USAGE.en.md)
- [Development guide](docs/DEVELOPMENT.en.md)
- [Project presentation](docs/PRESENTATION.en.md)

## License

[MIT](LICENSE).
