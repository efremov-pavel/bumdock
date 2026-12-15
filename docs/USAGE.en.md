# bumdock — user guide

**English** · [Русский](USAGE.md)

## Running

Run `bumdock.exe` — the dock appears at the chosen screen edge. A second instance will not start:
that guards against settings being overwritten. If the program is in a writable folder, settings
are stored next to it; when run from a read-only folder (for example `C:\Program Files`) they go
to `%APPDATA%\BumDock`.

## Menu (right-click the panel)

| Item | What it does |
|---|---|
| **Settings** | opens the dock settings window |
| **Add** ▸ **New item…** | create dialog: type (Application / Folder / Shortcut), address, icon |
| **Add** ▸ **Separator** | inserts a separator where you clicked |
| **Lock / Unlock** | disables/enables icon dragging |
| **Quit** | closes the dock |

Right-click an icon: **Edit**, **Change icon…**, **Remove**. A temporary icon of a running app also
has **Pin**. For the trash bin there are **Empty trash**, empty/full bin icons and **Remove**.

## Working with icons

- **Add** — drag a shortcut, an `.exe` or a folder onto the panel, or use **Add ▸ New item…**.
  A `.lnk` shortcut is resolved to the program's path: the desktop shortcut is no longer needed and
  the dock does not depend on it. Ctrl is not required while dragging. When a shortcut points to a
  program, the dock stores the program's path.
- **Order** — drag an icon along the panel; neighbours smoothly make room. An icon cannot be taken
  out of the panel — when the cursor leaves, the icon stays at the panel edge.
- **Remove** — only through the menu: right-click the icon → **Remove**. There is no
  delete-by-dragging; programs and files on disk are untouched.
- **Magnification** — hover the cursor: icons magnify smoothly under it and the panel grows
  symmetrically from the centre.
- **Custom icon** — right-click → **Edit** → **Change**: pick a PNG/ICO or an `.exe` (the dock takes
  the icon from the program). The picture is copied into the `icons\` folder next to the settings,
  and the config stores a relative path. If the file is missing, the program's standard icon is used.

## Settings

![Settings window](img/settings.png)

### Position

| Setting | Values |
|---|---|
| Monitor | any connected monitor |
| Layer | on the desktop / always on top |
| Screen edge | bottom / top / left / right |
| Alignment | percentage along the edge (0 % — start, 100 % — end) |
| Shift | extra offset along the edge |
| Edge offset | pixels |

In the "on the desktop" layer the panel shows when the cursor reaches the screen edge (100 ms
delay) and yields to windows.

### Panel

Panel colour, background opacity, corner radius, horizontal and vertical padding, "Open apps"
(show/hide), "Activity indicator" (off/white/black), "App launch" (single session / multiple
sessions).

**Single session** behaves like the taskbar: the first click activates the window, the second
minimises it, the third restores it. **Multiple sessions** — each click opens a new window.

### Icons

Size, spacing, magnification, reaction speed, separator thickness/opacity/color and separator
padding.

### General

Interface theme (dark/light/system), language, autostart.

## Languages

English and Russian are built in. Others are loaded from `lang\<code>.json` files:

```json
{ "name": "Deutsch", "strings": { "Settings": "Einstellungen" } }
```

Keys are the English interface strings. Files are looked up in the `lang` folder next to the
settings (next to `bumdock.exe` or in `%APPDATA%\BumDock`) and next to `bumdock.exe`. A missing
string falls back to English.

## Where settings are stored

```
config.json   settings and the list of items
icons\        custom icons (PNG); paths in the config are relative
lang\         additional languages
```

They live next to `bumdock.exe` if the folder is writable (this is how the portable version and
the installer work — it installs into `%LOCALAPPDATA%\Programs\bumdock`). If the program runs from
a read-only folder, they go to `%APPDATA%\BumDock`.

Settings are saved immediately after every change with an atomic write (temp file → flush to disk →
rename), so a write can never be left half done.

## Troubleshooting

| Symptom | What to do |
|---|---|
| An icon is gone | check that the item's file exists (right-click → "Edit"); for a shortcut, point to the program again |
| The dock is not visible | in the "on the desktop" layer move the cursor to the screen edge; check "Screen edge", "Edge offset" and "Shift" |
| The running indicator is off | the app may be minimised to the tray (no window) or on another virtual desktop |
| The dock will not start a second time | by design: two processes would overwrite each other's settings |
