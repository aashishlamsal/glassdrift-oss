<p align="center"><img src="docs/previews/dock-complete-in-motion.gif" width="100%" alt="The GlassDrift dock with app icons and widgets that change between pictures: system monitor, AI limits, music, weather, stocks, to-dos, revenue, visitors, calendar, GitHub, timer, crypto, notes and YouTube, with sample readings"></p>
<h1 align="center">GlassDrift</h1>
<p align="center">A liquid-glass dock, widget shelf, quick settings and keyboard launcher for Windows 10 (2004+) and Windows 11.</p>
<p align="center">
  <a href="https://github.com/Rajsitaula/glassdrift-oss/releases/latest"><strong>Download for Windows</strong></a>
  · <a href="#what-it-does">What it does</a>
  · <a href="docs/RELEASING.md">Build from source</a>
  · <a href="CONTRIBUTING.md">Contribute</a>
</p>

GlassDrift is one native program written in Rust. No browser engine, no account, no telemetry.

> The pictures on this page are drawn by GlassDrift's own renderer with sample readings, so they show no real account, network or device. The app icons are those of programs installed on the PC that drew them.

## What it does

### The dock

- **Apps and widgets** side by side. Drag to reorder, right-click for options, middle-click for a new window.
- **Magnification:** icons grow smoothly as the pointer passes, and their neighbours make room.
- **Running apps** are marked, and pointing at one shows live previews of its windows. Right-click one and choose **Close app** to close it; it can still ask you to save.
- **Displays:** follow one you choose or appear on all of them.
- **Out of the way:** it can hide in full-screen apps or when a window covers it.
- **Over windows:** the glass turns solid when a window slides under the dock, and flows back slowly when it leaves.
- **Left end:** the GlassDrift button opens the [launcher](#launcher); right-click it for the Windows quick menu.
- **Right end:** search, battery, tray icons, clock, date and weather. Clicking the date opens the calendar, the weather opens its city setting and the battery opens Windows power settings.

<p align="center"><img src="docs/previews/dock-magnify.gif" width="720" alt="The pointer passing along the dock while the icons under it grow"></p>

<p align="center"><img src="docs/previews/close-app.gif" width="720" alt="Right-clicking a running app on the dock and choosing Close app"></p>

<p align="center"><img src="docs/previews/liquid-flow.gif" width="720" alt="A window sliding behind the dock turns it solid; when the window leaves, clear glass flows back"></p>

### Launcher

<p align="center"><img src="docs/previews/launcher.gif" width="520" alt="The GlassDrift launcher as an A to Z list, searching by typing, as a grid, as folders and with its power options"></p>

The GlassDrift button opens the dock's own launcher. It starts on an A to Z list each time; **Grid** and **Folders** are beside it, and folders group apps by their names.

- **Type** to search, move with the arrow keys and press <kbd>Enter</kbd>. <kbd>Tab</kbd> changes the view and <kbd>Esc</kbd> closes it.
- **Right-click** an app to pin it to the dock.
- **Bottom row:** Files, Downloads, Windows Settings, dock settings and power. Sign out, Restart and Shut down ask for a second click.

The <kbd>Win</kbd> key still opens Windows Start.

### Quick settings

<p align="center"><img src="docs/previews/quick-settings.gif" width="380" alt="GlassDrift quick settings cycling through the main page, Wi-Fi, Bluetooth, sound and power"></p>

Click the **Quick Toggles** widget to open GlassDrift's own panel above the dock. On the wider tile, the Wi-Fi and Bluetooth icons switch the radio, their arrows open the matching page and the last button changes between dark and light. With the Liquid finish, what is switched on shows as a bead of glass.

- **Wi-Fi:** switch it, see networks, join one with a password, disconnect.
- **Bluetooth:** switch it, see paired devices and their battery.
- **Sound:** volume, mute, choose the output, and set the volume of each app.
- **Brightness:** laptop panels and monitors that accept it.
- **Power:** battery, power mode and power plan.
- **Shortcuts:** dark mode, screenshot and lock. Night light, Focus, Hotspot, Airplane mode, Cast and Accessibility open their Windows settings page.

### Search

<p align="center"><img src="docs/previews/search.gif" width="520" alt="A search bar that opens into results as you type: apps, then a calculation"></p>

Press <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Space</kbd>, or click the dock's search button, and a single bar opens in the middle of the screen. Nothing is listed until you type. It finds apps, actions, indexed files, open windows and clipboard text. The four buttons browse apps, recent files, open windows and copied text (<kbd>Ctrl</kbd>+<kbd>1</kbd> to <kbd>4</kbd>).

| Type | To |
|---|---|
| `2*(3+4)` | calculate |
| `apps:` | browse apps |
| `files:` | recent and indexed files |
| `windows:` | search open windows |
| `clips:` | find copied text and paste it into the previous app |
| `yt` `gh` `wiki` `maps` `so` `crates` | search that site |
| a web address | open it |

### Themes

<p align="center"><img src="docs/previews/themes.gif" width="100%" alt="The settings window in several accent colours, dark and light"></p>

The accent colour follows your wallpaper, follows Windows, or is one you pick, and every surface takes its hue. Choose System, Light or Dark, and Liquid, Frosted or Solid glass. Dock size, glass opacity and tint are adjustable, with reduced motion and high contrast options.

### Widgets

115 widgets in 13 categories. Add them from **All Widgets**, drag them to reorder, and right-click one for its size and options. System Monitor and AI Limits are pinned on a fresh install.

**Sample readings.** A widget with nothing real to show displays made-up figures, in the dock as well as in the library. That includes revenue and follower counts. Real readings replace them as soon as Windows, a public source or your connected account provides them. A connected account that fails shows its error instead.

### Clocks

<p align="center"><img src="docs/previews/widgets/clocks.png" width="820" alt="Clocks widgets with sample readings"></p>

Clicking a clock or date opens the calendar, where you can see the month, the chosen day and your to-dos, and add an event by typing it, such as `Dentist tomorrow 15:00`. Feeds and the weather city are behind **Setup**.

<p align="center"><img src="docs/previews/calendar.png" width="720" alt="The calendar: a month starting on Monday with marked days, the events of the chosen day and a to-do list, with sample entries"></p>

World Clocks shows Kathmandu, London and Tokyo. World Time shows UTC.

#### Your calendar

In the calendar, press **Setup**, pick Google, Outlook, iCloud or Other and press **Connect**. Your provider's page opens with numbered steps on top for copying the calendar link:

<p align="center"><img src="docs/previews/calendar-connect.png" width="420" alt="The numbered steps for connecting a Google calendar"></p>

### Weather

<p align="center"><img src="docs/previews/widgets/weather.png" width="820" alt="Weather widgets with sample readings"></p>

Save a city under **Setup** in the calendar window to get real forecasts from [Open-Meteo](https://open-meteo.com/). Until then, clicking a weather widget opens that setting.

### Stocks

<p align="center"><img src="docs/previews/widgets/stocks.png" width="820" alt="Stocks widgets with sample readings"></p>

Today's prices and line come from Yahoo Finance's public chart data, refreshed while the widget is on the dock. It is not an official API and may stop working. Right-click a widget and choose **Set symbols** to pick your own.

### System

<p align="center"><img src="docs/previews/widgets/system.png" width="820" alt="System widgets with sample readings"></p>

| Widget | Click |
|---|---|
| Quick Toggles, Brightness | quick settings |
| Battery styles | power page of quick settings |
| System Monitor, CPU, RAM, Temperature | resource details |
| Top CPU, Top RAM | Task Manager |
| Language | next keyboard layout |
| Theme Toggle | switch Windows between light and dark |
| Do Not Disturb, Notifications | Windows notification settings |
| Network | Windows network settings |
| Show Desktop, Keyboard, Tray | show the desktop, the on-screen keyboard, tray icons |

Many PCs do not report a CPU temperature to apps, and desktops have no battery. Those widgets keep their sample reading there.

#### Resource monitor

<p align="center"><img src="docs/previews/resource-monitor.gif" width="520" alt="The resource monitor moving through its overview, CPU, GPU, memory, storage and network tabs, with sample readings"></p>

Click System Monitor, CPU, RAM or Temperature for live charts, per-core load, the busiest processes, drives and network adapters.

### Media and audio

<p align="center"><img src="docs/previews/widgets/media-audio.png" width="820" alt="Media and audio widgets with sample readings"></p>

Now Playing follows whatever Windows says is playing: click to play or pause, and use the skip button on Now Playing Bar. Its panel shows the cover, a line you can seek on, the volume, shuffle, repeat and the visualizer's settings, where the player supports them.

<p align="center"><img src="docs/previews/now-playing.png" width="380" alt="The player: a drawn sunset cover melting into its own colour, with the title, seek line, play buttons and volume"></p>

Audio Output opens the sound page. On Microphone, the left button mutes your microphone and the right one mutes your speakers.

### Productivity

<p align="center"><img src="docs/previews/widgets/productivity.png" width="820" alt="Productivity widgets with sample readings"></p>

Pomodoro, Timer and Stopwatch start and pause on click. Calendar opens your events. Screen Time and Day Timeline count from the moment they are pinned. Currency uses public exchange rates.

#### To-do and notes

<p align="center"><img src="docs/previews/todos-notes.gif" width="380" alt="Typing a to-do, adding it, ticking another one off, then the notes list"></p>

**To-do** opens your list: type and press Enter to add, click a task to tick it off, ✕ deletes it and **Clear done** removes the finished ones. **Notes** works the same way, and clicking a note edits it. Both are saved on this PC. You do not need the widgets on the dock: press <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>T</kbd> or <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>N</kbd>, or use the two buttons at the bottom of quick settings.

WhatsApp opens the app. Its unread count only comes from a [local feed](#connecting-your-accounts).

### Apps and files

<p align="center"><img src="docs/previews/widgets/apps-files.png" width="820" alt="Apps and files widgets with sample readings"></p>

Apps opens search, Recently Opened opens your recent files, Recycle Bin opens the bin, Storage opens Windows storage settings and Screenshot Capture opens Snipping Tool. Search and Commands open the search bar.

### AI limits

<p align="center"><img src="docs/previews/widgets/ai.png" width="820" alt="AI limits widgets with sample readings"></p>

Readings come from the AI tools on this PC or from a key you add (DeepSeek, GLM). Claude needs its status-line bridge and Codex needs one finished turn before limits appear.

### Finance

<p align="center"><img src="docs/previews/widgets/finance.png" width="820" alt="Finance widgets with sample readings"></p>

Click a widget to add a read-only key for Stripe, Polar, Dodo Payments, Shopify, Lemon Squeezy, Paddle or Gumroad.

### Analytics

<p align="center"><img src="docs/previews/widgets/analytics.png" width="820" alt="Analytics widgets with sample readings"></p>

Search Console, DataFast, Plausible and Dub each take your own key or token.

### Developer

<p align="center"><img src="docs/previews/widgets/developer.png" width="820" alt="Developer widgets with sample readings"></p>

Resend, Linear and Supabase each take your own key.

### Online and mail

<p align="center"><img src="docs/previews/widgets/online-mail.png" width="820" alt="Online and mail widgets with sample readings"></p>

GitHub widgets take a username or token, LeetCode takes a username, and Wallpaper Gallery opens a wallpaper browser. Gmail opens your inbox. Its unread count only comes from a [local feed](#connecting-your-accounts).

### Social

<p align="center"><img src="docs/previews/widgets/social.png" width="820" alt="Social widgets with sample readings"></p>

X, YouTube, Instagram and Facebook take an account and, where the service requires it, your own API key or token. You can also type a follower count yourself. TikTok has no automatic source, so its count is manual or from a local feed.

### Connecting your accounts

Click a widget, or right-click it and choose **Connect** or **Set account**. Keys are encrypted with Windows DPAPI and kept in `%LOCALAPPDATA%\GlassDrift OSS\credentials.json`. For anything without a direct connection, GlassDrift reads `%LOCALAPPDATA%\GlassDrift OSS\ai-usage.json`.

### Clipboard

Clipboard history is optional, stays in memory, is never written to disk, and leaves out content that apps mark as sensitive.

### Dock settings and widget library

<p align="center"><img src="docs/previews/widget-library.gif" width="820" alt="The widget library showing clocks, stocks, social, finance and productivity widgets with sample readings"></p>

**All Widgets** shows every widget with a preview. Search or pick a category, then press **Add** or drag a tile onto the dock. **Dock Settings** holds appearance, size, display and behavior.

### More

- **System monitor:** click it for CPU, GPU, memory, disk and network details.
- **Now Playing:** its panel is a player, with the visualizer's style, color and size one button away.
- **Wallpaper:** choose your own picture to fill or fit the screen, or search Pixabay from the Wallpaper Gallery widget.
- **Menus:** right-click anything on the dock for what it can do.
- **Start with Windows:** tick the option in the installer.

## Keys

| Keys | |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Space</kbd> | search (changeable in settings) |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>T</kbd> | to-do list |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>N</kbd> | notes |
| <kbd>Enter</kbd> | open the selected result |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> to <kbd>4</kbd> | browse apps, files, windows, clipboard |
| <kbd>Ctrl</kbd>+<kbd>P</kbd> | pin the selected app |
| <kbd>Ctrl</kbd>+<kbd>Tab</kbd> | switch between apps and open windows |
| <kbd>Esc</kbd> | go back or close |
| middle click on an app | new window |
| right click | menu |

## Install on Windows 10 / 11

Run **Windows x64 Setup** from the [latest release](https://github.com/Rajsitaula/glassdrift-oss/releases/latest), or extract the portable ZIP and open `glassdrift.exe`. Uninstall from **Settings → Apps → Installed apps**. The installer is unsigned, so Windows may warn about it. To update, choose **Check for updates** (right-click the dock, or Settings): it opens the releases page in your browser. GlassDrift does not check by itself.

To build it, install [Rust](https://rustup.rs/) and Visual Studio Build Tools with **Desktop development with C++** and the Windows SDK.

```powershell
cargo run --release --locked
cargo test --locked
```

To redraw the widget pictures:

```powershell
cargo test render_readme_widget_sheets -- --ignored
```

To rebuild the GIFs on this page (needs Python):

```powershell
$env:GLASSDRIFT_PREVIEWS = "$PWD\target\previews"; New-Item -ItemType Directory -Force $env:GLASSDRIFT_PREVIEWS; cargo test render_full_dock_demo_frames -- --ignored; cargo test render_readme -- --ignored --test-threads=1; python scripts/readme-gifs.py
```

## Known limits

- Windows shows the Wi-Fi network list to desktop apps only with location access allowed.
- Networks that need a company sign-in (802.1X) are joined through Windows settings.
- GlassDrift's launcher does not take over the <kbd>Win</kbd> key, and GlassDrift does not replace Alt+Tab or notifications.
- GlassDrift hides the Windows taskbar by default, so only the dock appears at the bottom of the screen. To get the taskbar back, right-click the dock and choose **Show Windows taskbar**; choose **Hide Windows taskbar** to turn hiding on again (also in Settings). The taskbar also returns when you quit or hide the dock.
- The Start menu always opens above the dock; Windows does not let other apps draw over it.

## Privacy and license

GlassDrift is [GPLv3](LICENSE). See [Privacy](docs/PRIVACY.md) and [third-party notices](THIRD_PARTY_NOTICES.md), including code adapted from [Smooth](https://github.com/fursonek/smooth) and the Poppins font license.
