# bumdock — development guide

**English** · [Русский](DEVELOPMENT.md)

## Stack

Rust (MSVC), the `windows` 0.62 crate, `tiny-skia` 0.11 (icon rendering), `image` (PNG decoding),
`serde` + `serde_json` (settings). There are no external UI libraries — everything is drawn with
GDI and tiny-skia.

## Build and run

```powershell
Stop-Process -Name bumdock -Force        # otherwise the exe is locked
cargo build --release                    # from the project root, 0 errors and 0 warnings
target\release\bumdock.exe
```

## Layout

| File | Purpose |
|---|---|
| `src/main.rs` | dock window, frame loop, animation, mouse/menus, app launching, indicators, drag-and-drop (OLE), layer |
| `src/render.rs` | icon layout, drawing of the panel/icons/dots/separators (tiny-skia → BGRA) |
| `src/config.rs` | `Config`, enums, defaults, loading/atomic saving, data folder selection |
| `src/menu.rs` | popup menu: custom drawing, antialiased highlight, submenu accordion |
| `src/settings.rs` | settings window in GDI: tabs, rows, sliders, drop-down lists |
| `src/element_dialog.rs` | create/edit dock element dialog |
| `src/icon.rs` | icon loading: `.ico/.exe/.dll` resources, PNG, Windows shell |
| `src/i18n.rs` | English keys in code, built-in Russian table, external `lang\<code>.json` |
| `src/monitors.rs` | monitors and work areas |
| `src/sysui.rs` | autostart, shell system calls |

## How it works

### Window and frames

The window is layered (`WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`); its content is
supplied via `UpdateLayeredWindow`. The loop is `GetMessage` → `animate` → `paint` → `DwmFlush` →
`PeekMessage`. With no animation running, the thread sleeps in `GetMessage` — at idle the dock uses
almost no CPU.

The window position is derived from the centre of the "calm" layout: when icons grow, the window
grows symmetrically and the icon under the cursor stays in place.

### Magnification

A spring with velocity state (critically damped): an icon's scale depends on the cursor distance
to its centre, `spread × (icon_size + spacing)`. After 3 seconds of idling, `EmptyWorkingSet` is
called to give the working set back to the system.

### Settings

`Config::save()` runs right after a change (the main loop), plus a safety save about every 2 seconds.
The write is atomic: temporary file → `sync_all` → rename (retried while the file is busy). There
are no `.bak`/`.broken` copies.

The data folder is next to the exe when that folder is writable (portable mode and the installer),
otherwise `%APPDATA%\BumDock`. It holds `config.json`, `icons\`, `lang\`.

### App launching

`ShellExecuteExW` in a dedicated thread with COM STA; the working directory is the program's folder.
`.lnk` shortcuts are opened via `explorer.exe "<shortcut>"` — exactly like a double click. In
"single session" mode the dock finds the app's window and activates/minimises/restores it; if there
is no window (background process), the app is launched again.

### Indicators

`EnumWindows` with visibility/owner/`WS_EX_NOACTIVATE` filters; process path via
`QueryFullProcessImageNameW`, shortcut target via `IShellLinkW`. Matching is by full path, by name
without extension (`soffice.exe` ↔ `soffice.bin`), by system app aliases and by window title.
Explorer has a special check of the window class (`CabinetWClass`): it does not count as running
when only the desktop is open.

### Drag and drop

External drag-and-drop uses OLE `IDropTarget` (`CF_HDROP`), with `DragAcceptFiles` /
`WM_DROPFILES` as a fallback. A `.lnk` is resolved to its target via `IShellLinkW` and the program
path is stored — no shortcut copies. While dragging, a preview with the icon is inserted at the
target position and neighbours smoothly make room; `DragEnter`/`DragOver`/`Drop` return
`DROPEFFECT_COPY`. Delete-by-dragging is disabled — removal is via the menu only.

Dragging icons inside the panel is custom logic in `main.rs`: `SM_CXDRAG` threshold, reordering with
animation (`reorder_ms`), the cursor position is clamped to the panel, leaving the panel deletes
nothing.

### Menus and dialogs

The menu is a separate window of class `BumDockMenu` (layout pixels, `k = 1.0`); the highlight is
drawn into a 32-bit DIB and output with `AlphaBlend` (antialiased corners). The settings window is
`BumDockSettings`, the element dialog is `BumDockElement`. Panel menu: "Settings",
"Add ▸ (New item…, Separator)", "Lock/Unlock", "Quit".

### Languages

Keys are the English interface strings. Russian is the built-in `builtin_ru()` table in `i18n.rs`;
other languages are `lang\<code>.json` files using the same English keys. Files are looked up in
`<data folder>\lang` and next to the exe; missing strings fall back to English.

## Debugging

- The dock window class is `BumDock`; the single-instance check uses it.
- Settings can be changed with `SendMessage(hwnd, WM_COMMAND, id, 0)` (for example `1200` opens the
  settings window); never do that on the user's running dock — only on a copy of the config.
- Window captures: `PrintWindow(hwnd, dc, 2)`; at 150 % DPI the capture size is the window size × 1.5.
- Indicator dots, row boundaries and paddings are checked against capture pixels, not by eye.

## Backup

`backup\bumdock-backup-YYYY-MM-DD_HHMM.zip`: `src`, `assets`, `docs`, `packaging`, `lang`,
`Cargo.toml`, `Cargo.lock`, `README*.md`, `LICENSE`, `bin\bumdock.exe`, `config-backup.json`,
`icons\`, `dist\`. `backup\README.md` holds the change table; only the latest archive is kept.

## Conventions

- Every UI size goes through `s(v, k)` (DPI scaling); the exception is the dock menu (layout pixels
  on purpose).
- UI strings go through `i18n::t(lang, "English string")`; the English text is the key.
- Changes are minimal and target the root cause; build after every change, with no warnings.

## Distributions

All artifacts go into `dist\` (not tracked in the repository).

### Program

```powershell
cargo build --release          # target\release\bumdock.exe
```

### Installer (Inno Setup)

Inno Setup 7 (`ISCC.exe`) is required. Installing the compiler for the current user:

```powershell
Invoke-WebRequest "https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe" -OutFile "$env:TEMP\innosetup.exe"
Start-Process "$env:TEMP\innosetup.exe" -ArgumentList "/VERYSILENT","/CURRENTUSER","/NORESTART" -Wait
```

Building the installer (from the project root, after `cargo build --release`):

```powershell
& "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe" "packaging\bumdock.iss"
# result: dist\bumdock-setup-<version>.exe
```

`packaging\bumdock.iss` installs per-user into `%LOCALAPPDATA%\Programs\bumdock` (no administrator
rights), creates Start menu/desktop shortcuts and the uninstaller, and the "Autostart" task
(HKCU Run). Settings and icons are not removed on uninstall — they are user data. The version comes
from `#define MyAppVersion` in the `.iss`; the exe version comes from `VERSIONINFO` in `bumdock.rc`.

### Portable zip

```powershell
# manually or by script: bumdock.exe + lang\*.json + packaging\README.txt + docs\
Compress-Archive ...
# result: dist\bumdock-portable-<version>.zip
```

`config.json` and `icons\` (user data) are not included in the portable archive.

### Testing the installer

```powershell
Start-Process "dist\bumdock-setup-0.1.1.exe" -ArgumentList "/VERYSILENT","/SUPPRESSMSGBOXES","/NOICONS","/DIR=`"C:\Temp\test`"" -Wait
Test-Path "C:\Temp\test\bumdock.exe"
Start-Process "C:\Temp\test\unins000.exe" -ArgumentList "/VERYSILENT","/SUPPRESSMSGBOXES" -Wait
```
