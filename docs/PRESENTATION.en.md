# bumdock — project presentation

**English** · [Русский](PRESENTATION.md)

## What it is

**bumdock** is a lightweight dock for Windows 10/11: a panel at the screen edge with icons of apps,
folders and shortcuts. Icons magnify under the cursor, running apps get a dot, and the panel can
hide behind windows and slide in when the cursor reaches the screen edge.

Written in Rust. The interface is drawn by the application itself (GDI + tiny-skia), with no
external UI libraries.

![bumdock panel](img/dock.png)

## Key features

| Feature | Details |
|---|---|
| **Spring magnification** | icons grow from the cursor, the panel expands symmetrically from the centre; the icon under the cursor stays put |
| **Running indicators** | a dot under open apps (white/black/off), matched by process, name and shortcut |
| **Taskbar-style launching** | "single session" — activate → minimize → restore; "multiple" — a new window every time |
| **Drag and drop** | reorder, drop files and shortcuts onto the panel with icons smoothly making room; a shortcut becomes a program path; removal is via the menu only |
| **Custom icons** | PNG/ICO/icon from an `.exe` for any item, including the trash bin (empty/full) |
| **Trash bin** | state and emptying |
| **Separators** | thickness, transparency, color, padding |
| **Appearance** | icon size, spacing, magnification, response speed, transparency, corner radius, padding |
| **Position** | any monitor, any edge, "on the desktop" or "always on top" layer, percentage alignment |
| **Languages** | English and Russian built in; 10 more (de, fr, es, pt, it, pl, zh, ja, ko, tr) from files, you can add your own |
| **Efficiency** | gives memory back at idle, draws frames only on changes |

## Settings

![Settings window](img/settings.png)

![Custom icon](img/custom-icon.png)

Four tabs: **Position** (monitor, layer, edge, alignment, shift, offset), **Panel** (color,
transparency, corner radius, padding, open apps, indicator, launch mode), **Icons** (size, spacing,
magnification, speed, separators), **General** (theme, language, autostart).

## How it works

- A layered, non-activating window; content is rendered by the app itself in BGRA via `UpdateLayeredWindow`.
- Frames follow the monitor: `animate → paint → DwmFlush`; the thread sleeps when idle.
- A spring animation of scale with velocity state.
- Settings are saved immediately after a change, atomically (temp file → flush → rename).
- Apps are launched through the Windows shell; shortcuts open like a double click.
- Dropped shortcuts are resolved to the program path, so the dock does not depend on the desktop.
- External drag-and-drop uses OLE `IDropTarget` (`CF_HDROP`) with an insertion-gap preview.

## Efficiency

| Metric | Value |
|---|---|
| Memory at idle (Task Manager) | ~0.3–0.5 MB |
| Working set / privately reserved | ~1 MB / ~7 MB |
| CPU at idle | ~0 % (frames only during animation) |
| Edge reveal delay | 100 ms |

## Who it is for

For anyone who wants a customizable icon panel instead of the standard taskbar: quick access to
apps, a clean look, minimal resource use and full control over the appearance.

## Documentation

- [User guide](USAGE.en.md)
- [Development guide](DEVELOPMENT.en.md)
- [Project README](../README.md)
