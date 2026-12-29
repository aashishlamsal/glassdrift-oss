# GlassDrift changelog

## v0.3.5

### Compatibility, icons and AI Limits

- Improved Windows 10 compatibility across themes, tray flyout, previews, launcher, calendar, media player, quick settings and resource monitor.
- Updated icons for apps and files.
- Added switchable provider display for AI Limits (Claude, Codex and Gemini).

### Dock, search and widgets

- Raised the dock pin limit from 8 to 20 so you can pin more apps and widgets together.
- Added a subtle `· Sample` suffix to dock tooltips for widgets showing placeholder readings.
- Added configurable custom World Clocks (`LABEL=Windows Time Zone`, up to 3) and custom Search Shortcuts (`key=https://...{query}`), editable from Settings Studio under **Backup & Shortcuts**.
- Expanded web address detection in search to recognize `localhost[:port]` and additional TLDs, reused shared URL encoding, and removed a leftover calculator alias.

### Power-user polish and docs

- Added **Export settings…** and **Import settings…** under **Backup & Shortcuts** (atomically saved, strictly validated on import, and excluding DPAPI-encrypted `credentials.json`).
- Added configurable global hotkey modes (`Ctrl+Alt`, `Ctrl+Shift` or `Off`) for To-do (`T`) and Notes (`N`).
- Added **Clear clipboard history** under **Backup & Shortcuts** and `Ctrl+P` pin/unpin support for snippets in `clips:` search (up to 10 pinned items, preserved across history clears).
- Updated credential storage documentation in `README.md` and `src/credentials.rs` to match the DPAPI-encrypted `%LOCALAPPDATA%\GlassDrift OSS\credentials.json` store.
- Added a `composition-probe` build check to Windows CI.

[Compare v0.3.3 with v0.3.5](https://github.com/aashishlamsal/glassdrift-oss/compare/v0.3.3...v0.3.5)

## v0.3.3

### Launcher

- Click the GlassDrift button on the left of the dock to open the new launcher. Browse the A–Z list, switch to Grid or Folders with Tab, or type to search. Use the arrow keys and Enter to open an app, or right-click it to pin it to the dock.
- Open Files, Downloads, Windows Settings, dock settings and power options from the bottom row. Sign out, Restart and Shut down require a second click. The Windows key still opens Start.

### Dock and Quick Toggles

- Dock icons grow as the pointer passes over them, and nearby icons move aside. When a window moves behind the dock, the glass turns solid and then flows back as the window leaves.
- Right-click a running app and choose **Close app**. The app can still prompt you to save your work.
- Switch between light and dark mode from the wide Quick Toggles widget. With Liquid Glass enabled, active switches appear as coloured glass beads.

### Resource monitor and previews

- Click System Monitor, CPU, RAM or Temperature to explore live charts, per-core load, busy processes, drives and network adapters.
- The [README](https://github.com/Rajsitaula/glassdrift-oss/blob/v0.3.3/README.md) includes five new animations covering the launcher, dock magnification, closing apps, the glass transition and the resource monitor.

[Compare v0.3.2 with v0.3.3](https://github.com/Rajsitaula/glassdrift-oss/compare/v0.3.2...v0.3.3)

## v0.3.2

### Liquid Glass

- Now Playing blends the desktop with colours from the album cover. The artwork fades into the tinted glass behind the playback controls.
- Dock Settings shows more of the desktop in both light and dark mode. Text entry dialogs, including calendar setup, now use the same glass effect.
- Rounded controls catch light at their corners. Windows high contrast mode skips these highlights.

### README previews

- Updated the animated dock, Quick Settings, search, themes, to-do list and widget library previews. The calendar, player and widget screenshots now show Liquid Glass with sample data.

[Compare v0.3.1 with v0.3.2](https://github.com/Rajsitaula/glassdrift-oss/compare/v0.3.1...v0.3.2)

## v0.3.1

### Liquid Glass dock

- New installations now start with Liquid Glass. The dock has a clearer background, refracted edges and a thin highlight around each widget. Liquid Glass no longer mirrors the app icons.
- Dragging a panel keeps its glass background visible on displays where the window could disappear or flicker.

### Taskbar and updates

- **New installations hide the Windows taskbar by default.** To keep it visible, right-click the dock and choose **Show Windows taskbar**. You can also change this in Dock Settings. Quitting or pausing GlassDrift restores the taskbar.
- Choose **Check for updates** from the dock menu or Dock Settings to open the GitHub releases page. GlassDrift does not check for updates in the background.

[Compare v0.3.0 with v0.3.1](https://github.com/Rajsitaula/glassdrift-oss/compare/v0.3.0...v0.3.1)

## v0.3.0

### Calendar

- Click the dock date or a clock to see a Monday-first month view, events for the selected day, and your to-do list.
- Type an event such as `Dentist tomorrow 15:00` and press Enter. If you leave out the day, GlassDrift uses the selected date.
- Open **Setup** to manage calendar feeds and the weather city.

### Now Playing

- The player shows cover art, elapsed time and a seek bar. You can adjust volume, shuffle tracks and change repeat mode where the player supports those controls.
- Open the visualizer settings from the player to adjust its style, colour and size.

### Glass and readability

- Liquid glass now adapts its edge highlights and refraction to the size of each panel.
- The dock uses an opaque background where it overlaps another window. The search bar blurs text behind its edges to keep results readable.

[Compare v0.2.2 with v0.3.0](https://github.com/Rajsitaula/glassdrift-oss/compare/v0.2.2...v0.3.0)
