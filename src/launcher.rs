//! GlassDrift's own launcher, opened from the mark at the left of the dock:
//! apps gathered into calm groups, or laid out as a grid or a list, with
//! search by simply typing.

use crate::{
    apps::{self, App},
    dock::{Dib, Layout},
    glass::{self, LiveGlass, Material},
    icons::{self, Icon},
    theme::{self, Skin},
    wide,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

const WIDTH: i32 = 540;
const HEIGHT: i32 = 626;
const PAD: i32 = 22;
const RADIUS: i32 = 30;
/// The part that changes with the view, and scrolls.
const BODY: [i32; 4] = [PAD, 166, WIDTH - PAD, 554];
const ANIMATION_MS: f32 = 110.0;
pub const GLASS_TIMER: usize = 1;
pub const ANIMATE_TIMER: usize = 2;
/// Posted by the icon thread when it has pictures.
pub const ICONS: u32 = WM_APP + 58;
const ICON_SIZE: i32 = 44;

const COLUMNS: i32 = 5;
const CELL: [i32; 2] = [(WIDTH - PAD * 2) / COLUMNS, 94];
const ROW: i32 = 44;
const LETTER: i32 = 30;

/// Where an app belongs. `Recent` is filled from what was opened lately.
const GROUPS: [&str; 8] = [
    "Lately",
    "Web & chat",
    "Work",
    "Create",
    "Play & listen",
    "Build",
    "System",
    "Everything else",
];
const RECENT: usize = 0;
const OTHER: usize = 7;

/// Words that place an app, tried in this order. Each must start a word of the
/// name.
const WORDS: [(usize, &[&str]); 6] = [
    (
        5,
        &[
            "visual studio",
            "code",
            "terminal",
            "powershell",
            "command prompt",
            "git",
            "docker",
            "python",
            "node",
            "postman",
            "intellij",
            "pycharm",
            "android",
            "sql",
            "wsl",
            "ubuntu",
            "debian",
            "cursor",
            "claude",
            "antigravity",
            "developer",
            "rust",
            "cmake",
            "vim",
        ],
    ),
    (
        3,
        &[
            "paint",
            "photoshop",
            "illustrator",
            "figma",
            "canva",
            "gimp",
            "inkscape",
            "blender",
            "premiere",
            "after effects",
            "davinci",
            "snipping",
            "photos",
            "camera",
            "designer",
            "clipchamp",
            "krita",
            "lightroom",
        ],
    ),
    (
        4,
        &[
            "spotify",
            "vlc",
            "media",
            "music",
            "movies",
            "video",
            "player",
            "steam",
            "epic",
            "xbox",
            "game",
            "solitaire",
            "netflix",
            "youtube",
            "obs",
            "audacity",
            "sound",
            "itunes",
        ],
    ),
    (
        1,
        &[
            "browser",
            "chrome",
            "edge",
            "firefox",
            "brave",
            "opera",
            "mail",
            "outlook",
            "teams",
            "slack",
            "discord",
            "telegram",
            "whatsapp",
            "zoom",
            "skype",
            "signal",
            "messenger",
            "linkedin",
            "thunderbird",
            "vivaldi",
        ],
    ),
    (
        6,
        &[
            "settings",
            "control panel",
            "explorer",
            "task manager",
            "registry",
            "device",
            "disk",
            "defrag",
            "security",
            "magnifier",
            "narrator",
            "keyboard",
            "windows",
            "services",
            "event viewer",
            "resource monitor",
            "system",
            "backup",
            "store",
            "feedback",
            "run",
            "recovery",
            "performance",
            "firewall",
            "nvidia",
            "intel",
            "amd",
            "realtek",
        ],
    ),
    (
        2,
        &[
            "word",
            "excel",
            "powerpoint",
            "onenote",
            "office",
            "notion",
            "obsidian",
            "acrobat",
            "reader",
            "pdf",
            "calendar",
            "to do",
            "planner",
            "notepad",
            "calculator",
            "sticky",
            "clock",
            "publisher",
            "access",
            "onedrive",
            "libreoffice",
        ],
    ),
];

mod glyph {
    pub const SEARCH: char = '\u{E721}';
    pub const BACK: char = '\u{E72B}';
    pub const LOCK: char = '\u{E72E}';
    pub const SLEEP: char = '\u{E708}';
    pub const RESTART: char = '\u{E72C}';
    pub const POWER: char = '\u{E7E8}';
    pub const SIGN_OUT: char = '\u{E77B}';
    pub const FILES: char = '\u{E8B7}';
    pub const DOWNLOADS: char = '\u{E896}';
    pub const SETTINGS: char = '\u{E713}';
    pub const DOCK: char = '\u{E771}';
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    List,
    Grid,
    Folders,
}

impl View {
    pub const ALL: [Self; 3] = [Self::List, Self::Grid, Self::Folders];

    fn name(self) -> &'static str {
        match self {
            Self::Folders => "Folders",
            Self::Grid => "Grid",
            Self::List => "List",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    Sleep,
    SignOut,
    Restart,
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    View(View),
    Folder(usize),
    Back,
    /// An app, by its place in the catalogue.
    Open(usize),
    Files,
    Downloads,
    Settings,
    DockSettings,
    PowerMenu,
    Power(Power),
}

/// What the dock has to do for the launcher.
pub enum Command {
    Launch(App),
    Pin(App),
    DockSettings,
    Power(Power),
}

struct Entry {
    app: App,
    key: String,
    lower: String,
    group: usize,
}

#[derive(Default)]
struct Model {
    /// Sorted by name.
    apps: Vec<Entry>,
    recent: Vec<usize>,
    view: View,
    folder: Option<usize>,
    query: String,
    scroll: i32,
    /// The app the arrow keys are on, counted among those on screen.
    selected: usize,
    /// Whether the keys have moved the selection, which then shows.
    steering: bool,
    power: bool,
    /// Restart and shut down ask to be clicked twice.
    armed: Option<Power>,
}

/// The apps on screen with their places, the letter headings, and the height of it all.
type Places = (Vec<(usize, [i32; 4])>, Vec<(char, i32)>, i32);

/// What the body of the panel is showing.
#[derive(Debug, PartialEq, Eq)]
enum Shown {
    Folders,
    Grid(Vec<usize>),
    List { apps: Vec<usize>, letters: bool },
}

/// Uninstallers and manuals are not things anyone opens from a launcher.
fn worth_listing(name: &str) -> bool {
    let name = name.to_lowercase();
    ![
        "uninstall",
        "readme",
        "documentation",
        "website",
        "license",
        "release notes",
        "help",
        "manual",
        "what's new",
    ]
    .iter()
    .any(|word| name.contains(word))
}

fn group_of(name: &str) -> usize {
    let name = format!(" {}", name.to_lowercase());
    WORDS
        .iter()
        .find(|(_, words)| {
            words.iter().any(|word| {
                name.contains(&format!(" {word}")) || name.contains(&format!("-{word}"))
            })
        })
        .map_or(OTHER, |(group, _)| *group)
}

impl Model {
    fn set_apps(&mut self, apps: &[App], recent: &[App]) {
        self.apps = apps
            .iter()
            .filter(|app| worth_listing(&app.name))
            .map(|app| Entry {
                key: app.key(),
                lower: app.name.to_lowercase(),
                group: group_of(&app.name),
                app: app.clone(),
            })
            .collect();
        self.apps.sort_by(|a, b| a.lower.cmp(&b.lower));
        self.apps.dedup_by(|a, b| a.lower == b.lower);
        self.recent = recent
            .iter()
            .filter_map(|app| {
                let name = app.name.to_lowercase();
                self.apps.iter().position(|entry| entry.lower == name)
            })
            .collect();
        let mut seen = std::collections::HashSet::new();
        self.recent.retain(|&app| seen.insert(app));
        self.recent.truncate(10);
    }

    fn members(&self, group: usize) -> Vec<usize> {
        if group == RECENT {
            return self.recent.clone();
        }
        (0..self.apps.len())
            .filter(|&i| self.apps[i].group == group)
            .collect()
    }

    /// Names that start with what was typed, then names that hold it.
    fn matches(&self) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        let mut found: Vec<(u8, usize)> = self
            .apps
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                if entry.lower.starts_with(&query) {
                    Some((0, i))
                } else if entry
                    .lower
                    .split_whitespace()
                    .any(|w| w.starts_with(&query))
                {
                    Some((1, i))
                } else {
                    entry.lower.contains(&query).then_some((2, i))
                }
            })
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, i)| i).collect()
    }

    fn shown(&self) -> Shown {
        if !self.query.trim().is_empty() {
            return Shown::List {
                apps: self.matches(),
                letters: false,
            };
        }
        match (self.view, self.folder) {
            (View::Folders, Some(group)) => Shown::Grid(self.members(group)),
            (View::Folders, None) => Shown::Folders,
            (View::Grid, _) => Shown::Grid((0..self.apps.len()).collect()),
            (View::List, _) => Shown::List {
                apps: (0..self.apps.len()).collect(),
                letters: true,
            },
        }
    }

    /// Folders with something in them.
    fn folders(&self) -> Vec<usize> {
        (0..GROUPS.len())
            .filter(|&group| !self.members(group).is_empty())
            .collect()
    }

    /// Where each app of the body sits, in units from the top of the content,
    /// and the letter headings between them.
    fn places(&self) -> Places {
        let [left, _, right, _] = BODY;
        match self.shown() {
            Shown::Folders => (Vec::new(), Vec::new(), 0),
            Shown::Grid(apps) => {
                let top = if self.folder.is_some() && self.query.is_empty() {
                    40
                } else {
                    0
                };
                let places: Vec<_> = apps
                    .iter()
                    .enumerate()
                    .map(|(n, &app)| {
                        let n = n as i32;
                        let x = left + (n % COLUMNS) * CELL[0];
                        let y = top + (n / COLUMNS) * CELL[1];
                        (app, [x + 2, y + 2, x + CELL[0] - 2, y + CELL[1] - 2])
                    })
                    .collect();
                let height = places.last().map_or(top, |(_, r)| r[3] + 2);
                (places, Vec::new(), height)
            }
            Shown::List { apps, letters } => {
                let (mut y, mut last) = (0, None);
                let mut places = Vec::with_capacity(apps.len());
                let mut heads = Vec::new();
                for app in apps {
                    let letter = self.apps[app].app.name.chars().next().map(|c| {
                        if c.is_alphabetic() {
                            c.to_uppercase().next().unwrap_or(c)
                        } else {
                            '#'
                        }
                    });
                    if letters && letter != last {
                        heads.push((letter.unwrap_or('#'), y));
                        y += LETTER;
                        last = letter;
                    }
                    places.push((app, [left, y + 1, right, y + ROW - 1]));
                    y += ROW;
                }
                (places, heads, y)
            }
        }
    }

    fn max_scroll(&self) -> i32 {
        (self.places().2 - (BODY[3] - BODY[1])).max(0)
    }

    fn reset_position(&mut self) {
        (self.scroll, self.selected, self.steering) = (0, 0, false);
    }

    /// Moves the keyboard selection and brings it into view.
    fn step(&mut self, by: i32) {
        let places = self.places().0;
        if places.is_empty() {
            return;
        }
        self.selected = if self.steering {
            (self.selected as i32 + by).clamp(0, places.len() as i32 - 1) as usize
        } else {
            0
        };
        self.steering = true;
        let [_, top, _, bottom] = places[self.selected].1;
        let room = BODY[3] - BODY[1];
        self.scroll = if self.selected == 0 {
            // The top, so the heading over the first row shows too.
            0
        } else if self.selected == places.len() - 1 {
            self.max_scroll()
        } else {
            self.scroll
                .max(bottom - room)
                .min(top)
                .clamp(0, self.max_scroll())
        };
    }
}

struct Control {
    act: Act,
    rect: RECT,
}

#[derive(Clone, Copy)]
struct Placement {
    left: i32,
    bottom: i32,
    work: RECT,
    material: Material,
}

type Loaded = Arc<Mutex<Vec<(String, Option<Icon>)>>>;

pub struct Launcher {
    pub hwnd: HWND,
    scale: Cell<f32>,
    model: RefCell<Model>,
    controls: RefCell<Vec<Control>>,
    hover: Cell<Option<usize>>,
    pressed: Cell<Option<usize>>,
    glass: RefCell<LiveGlass>,
    buffer: RefCell<Option<Dib>>,
    placement: Cell<Option<Placement>>,
    animation: Cell<Option<Instant>>,
    closed_at: Cell<Option<Instant>>,
    idle: Cell<crate::perf::BufferIdleTracker>,
    icons: RefCell<HashMap<String, Option<Icon>>>,
    wanted: RefCell<Option<mpsc::Sender<(String, App, i32)>>>,
    loaded: Loaded,
}

impl Launcher {
    pub fn new(instance: HINSTANCE, owner: HWND, proc: WNDPROC) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftLauncher");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                class,
                w!("GlassDrift launcher"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                Some(instance),
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            Ok(Self {
                hwnd,
                scale: Cell::new(1.0),
                model: RefCell::default(),
                controls: RefCell::default(),
                hover: Cell::new(None),
                pressed: Cell::new(None),
                glass: RefCell::new(LiveGlass::new()),
                buffer: RefCell::new(None),
                placement: Cell::new(None),
                animation: Cell::new(None),
                closed_at: Cell::new(None),
                idle: Cell::new(crate::perf::BufferIdleTracker::new()),
                icons: RefCell::default(),
                wanted: RefCell::new(None),
                loaded: Loaded::default(),
            })
        }
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    /// Whether a click on the dock mark has just closed it by taking the focus.
    pub fn just_closed(&self) -> bool {
        self.closed_at
            .get()
            .is_some_and(|at| at.elapsed().as_millis() < 250)
    }

    /// Fetches the pictures ahead of the first opening, so it opens complete.
    pub fn prepare(&self, apps: &[App], scale: f32) {
        if !self.visible() {
            self.scale.set(scale.max(0.5));
        }
        for app in apps.iter().filter(|app| worth_listing(&app.name)) {
            self.want(&app.key(), app);
        }
    }

    /// Takes a fresh catalogue, keeping where the reader is.
    pub fn set_apps(&self, apps: &[App], recent: &[App]) {
        self.model.borrow_mut().set_apps(apps, recent);
        self.invalidate();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &self,
        apps: &[App],
        recent: &[App],
        layout: Layout,
        work: RECT,
        mut material: Material,
        motion: bool,
    ) {
        let scale = layout
            .dpi_scale
            .min((work.right - work.left) as f32 / WIDTH as f32)
            .min((layout.origin.y - work.top) as f32 / (HEIGHT + 16) as f32)
            .max(0.5);
        self.scale.set(scale);
        let mut idle = self.idle.get();
        idle.mark_shown();
        self.idle.set(idle);
        {
            let mut model = self.model.borrow_mut();
            // It opens on the list every time.
            *model = Model::default();
            model.set_apps(apps, recent);
        }
        self.hover.set(None);
        self.pressed.set(None);
        material.scale = scale;
        self.placement.set(Some(Placement {
            left: layout.origin.x,
            bottom: layout.origin.y - self.px(10),
            work,
            material,
        }));
        self.glass.borrow_mut().clear(self.hwnd);
        self.animation.set(motion.then(Instant::now));
        self.place();
        unsafe {
            if motion {
                SetTimer(Some(self.hwnd), ANIMATE_TIMER, 10, None);
            }
            let _ = SetForegroundWindow(self.hwnd);
            SetTimer(Some(self.hwnd), GLASS_TIMER, glass::STILL_INTERVAL_MS, None);
        }
        self.invalidate();
    }

    pub fn hide(&self) {
        if !self.visible() {
            return;
        }
        self.closed_at.set(Some(Instant::now()));
        self.animation.set(None);
        let mut idle = self.idle.get();
        idle.mark_hidden(Instant::now());
        self.idle.set(idle);
        unsafe {
            let _ = KillTimer(Some(self.hwnd), GLASS_TIMER);
            let _ = KillTimer(Some(self.hwnd), ANIMATE_TIMER);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        // Several megabytes of surfaces, made again in moments at the next opening.
        self.buffer.borrow_mut().take();
        self.glass.borrow_mut().release_buffers(self.hwnd);
        self.controls.borrow_mut().clear();
    }

    /// True once, when it has been closed long enough for the dock to hand
    /// unused memory back to Windows.
    pub fn trim_if_hidden(&self, now: Instant) -> bool {
        let mut idle = self.idle.get();
        if self.visible() || !idle.should_release(now) {
            return false;
        }
        idle.mark_released();
        self.idle.set(idle);
        true
    }

    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale.get()).round() as i32
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn target(&self) -> Option<RECT> {
        let place = self.placement.get()?;
        let (width, height) = (self.px(WIDTH), self.px(HEIGHT));
        let work = place.work;
        let left = place
            .left
            .clamp(work.left, (work.right - width).max(work.left));
        let top = (place.bottom - height).clamp(work.top, (work.bottom - height).max(work.top));
        Some(RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        })
    }

    /// How much of the rise is still to come, eased.
    fn remaining(&self) -> f32 {
        self.animation.get().map_or(0.0, |start| {
            let t = (start.elapsed().as_secs_f32() * 1000.0 / ANIMATION_MS).min(1.0);
            (1.0 - t).powi(3)
        })
    }

    fn move_window(&self) {
        let Some(target) = self.target() else { return };
        let left = self.remaining();
        unsafe {
            let alpha = (255.0 * (1.0 - left)).round() as u8;
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                target.left,
                target.top + (left * self.px(24) as f32).round() as i32,
                target.right - target.left,
                target.bottom - target.top,
                SWP_SHOWWINDOW,
            );
        }
    }

    fn place(&self) {
        let (Some(place), Some(target)) = (self.placement.get(), self.target()) else {
            return;
        };
        self.glass.borrow_mut().capture(
            self.hwnd,
            target,
            place.material.contrast,
            place.material.scale,
            RADIUS as f32,
            None,
        );
        unsafe {
            let diameter = self.px(RADIUS * 2);
            let region = CreateRoundRectRgn(
                0,
                0,
                target.right - target.left + 1,
                target.bottom - target.top + 1,
                diameter,
                diameter,
            );
            if !region.is_invalid() && SetWindowRgn(self.hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
        self.move_window();
    }

    pub fn animation_frame(&self) {
        self.move_window();
        if self.remaining() <= 0.0 {
            self.animation.set(None);
            unsafe {
                let _ = KillTimer(Some(self.hwnd), ANIMATE_TIMER);
            }
        }
    }

    pub fn refresh_glass(&self) {
        if !self.visible() || self.animation.get().is_some() {
            return;
        }
        let (Some(place), Some(target)) = (self.placement.get(), self.target()) else {
            return;
        };
        if self.glass.borrow_mut().capture(
            self.hwnd,
            target,
            place.material.contrast,
            self.scale.get(),
            RADIUS as f32,
            None,
        ) {
            self.invalidate();
        }
    }

    fn hit(&self, point: POINT) -> Option<usize> {
        self.controls.borrow().iter().rposition(|c| {
            (c.rect.left..c.rect.right).contains(&point.x)
                && (c.rect.top..c.rect.bottom).contains(&point.y)
        })
    }

    pub fn hover(&self, point: Option<POINT>) {
        let hit = point.and_then(|p| self.hit(p));
        if self.hover.replace(hit) != hit {
            if hit.is_some() {
                self.model.borrow_mut().steering = false;
            }
            self.invalidate();
        }
    }

    pub fn press(&self, point: POINT) {
        self.pressed.set(self.hit(point));
    }

    fn act_at(&self, point: POINT) -> Option<Act> {
        let hit = self.hit(point)?;
        self.controls.borrow().get(hit).map(|control| control.act)
    }

    pub fn release(&self, point: POINT) -> Option<Command> {
        let pressed = self.pressed.take()?;
        if self.hit(point) != Some(pressed) {
            return None;
        }
        let act = self.act_at(point)?;
        self.act(act)
    }

    /// A right click puts an app on the dock.
    pub fn pin(&self, point: POINT) -> Option<Command> {
        match self.act_at(point)? {
            Act::Open(app) => {
                let app = self.model.borrow().apps.get(app)?.app.clone();
                Some(Command::Pin(app))
            }
            _ => None,
        }
    }

    fn act(&self, act: Act) -> Option<Command> {
        let mut command = None;
        {
            let mut model = self.model.borrow_mut();
            if !matches!(act, Act::Power(_) | Act::PowerMenu) {
                model.power = false;
                model.armed = None;
            }
            match act {
                Act::View(view) => {
                    model.view = view;
                    model.folder = None;
                    model.query.clear();
                    model.reset_position();
                }
                Act::Folder(group) => {
                    model.folder = Some(group);
                    model.reset_position();
                }
                Act::Back => {
                    model.folder = None;
                    model.reset_position();
                }
                Act::Open(app) => {
                    command = model.apps.get(app).map(|e| Command::Launch(e.app.clone()));
                }
                Act::Files => {
                    command = Some(Command::Launch(apps::action(
                        "File Explorer",
                        "shell:MyComputerFolder",
                    )));
                }
                Act::Downloads => {
                    command = Some(Command::Launch(apps::action(
                        "Downloads",
                        "shell:Downloads",
                    )));
                }
                Act::Settings => {
                    command = Some(Command::Launch(apps::action(
                        "Windows Settings",
                        "ms-settings:",
                    )));
                }
                Act::DockSettings => command = Some(Command::DockSettings),
                Act::PowerMenu => {
                    model.power = !model.power;
                    model.armed = None;
                }
                Act::Power(power) => {
                    let twice = matches!(power, Power::Restart | Power::Shutdown | Power::SignOut);
                    if twice && model.armed != Some(power) {
                        model.armed = Some(power);
                    } else {
                        model.power = false;
                        model.armed = None;
                        command = Some(Command::Power(power));
                    }
                }
            }
        }
        self.hover.set(None);
        if matches!(command, Some(Command::Launch(_))) {
            // Only the window in front may hand that right on, so before hiding.
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
        }
        if matches!(
            command,
            Some(Command::Launch(_) | Command::DockSettings | Command::Power(_))
        ) {
            self.hide();
        } else {
            self.invalidate();
        }
        command
    }

    pub fn wheel(&self, delta: i16) {
        {
            let mut model = self.model.borrow_mut();
            let max = model.max_scroll();
            model.scroll = (model.scroll - i32::from(delta) * ROW * 2 / 120).clamp(0, max);
        }
        self.hover.set(None);
        self.invalidate();
    }

    pub fn character(&self, unit: u16) {
        let Some(c) = char::from_u32(u32::from(unit)).filter(|c| !c.is_control()) else {
            return;
        };
        {
            let mut model = self.model.borrow_mut();
            if model.query.len() < 60 && !(model.query.is_empty() && c == ' ') {
                model.query.push(c);
                model.reset_position();
                model.steering = true;
            }
        }
        self.hover.set(None);
        self.invalidate();
    }

    pub fn key(&self, key: u16, shift: bool) -> Option<Command> {
        let mut act = None;
        let mut close = false;
        {
            let mut model = self.model.borrow_mut();
            let grid = matches!(model.shown(), Shown::Grid(_));
            let row = if grid { COLUMNS } else { 1 };
            match key {
                k if k == VK_ESCAPE.0 => {
                    if !model.query.is_empty() {
                        model.query.clear();
                        model.reset_position();
                    } else if model.folder.is_some() {
                        act = Some(Act::Back);
                    } else {
                        close = true;
                    }
                }
                k if k == VK_BACK.0 => {
                    if model.query.pop().is_some() {
                        model.reset_position();
                        model.steering = !model.query.is_empty();
                    } else if model.folder.is_some() {
                        act = Some(Act::Back);
                    }
                }
                k if k == VK_DOWN.0 => model.step(row),
                k if k == VK_UP.0 => model.step(-row),
                k if k == VK_RIGHT.0 => model.step(1),
                k if k == VK_LEFT.0 => model.step(-1),
                k if k == VK_NEXT.0 => model.step(row * 4),
                k if k == VK_PRIOR.0 => model.step(-row * 4),
                k if k == VK_TAB.0 => {
                    let at = View::ALL.iter().position(|&v| v == model.view).unwrap_or(0);
                    let step = if shift { 2 } else { 1 };
                    act = Some(Act::View(View::ALL[(at + step) % 3]));
                }
                k if k == VK_RETURN.0 => {
                    let places = model.places().0;
                    let at = if model.steering { model.selected } else { 0 };
                    if model.steering || !model.query.is_empty() {
                        act = places.get(at).map(|&(app, _)| Act::Open(app));
                    }
                }
                _ => return None,
            }
        }
        if close {
            self.hide();
            return None;
        }
        match act {
            Some(act) => self.act(act),
            None => {
                self.invalidate();
                None
            }
        }
    }

    /// Takes the pictures the icon thread has finished.
    pub fn take_icons(&self) {
        let Ok(mut loaded) = self.loaded.lock() else {
            return;
        };
        self.icons.borrow_mut().extend(loaded.drain(..));
        drop(loaded);
        self.invalidate();
    }

    /// Asks for the picture of an app about to be drawn.
    fn want(&self, key: &str, app: &App) {
        if self.icons.borrow().contains_key(key) {
            return;
        }
        // Held as asked for until it arrives.
        self.icons.borrow_mut().insert(key.to_owned(), None);
        let mut wanted = self.wanted.borrow_mut();
        let sender = wanted.get_or_insert_with(|| {
            let (sender, asked) = mpsc::channel::<(String, App, i32)>();
            let loaded = self.loaded.clone();
            let window = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                let _apartment = apps::Apartment::enter();
                let mut next = asked.recv().ok();
                let mut held = 0;
                while let Some((key, app, size)) = next {
                    // Some programs answer with far larger pictures than asked.
                    let icon = icons::load(&app, size, None).map(|icon| shrunk(icon, size));
                    if let Ok(mut loaded) = loaded.lock() {
                        loaded.push((key, icon));
                    }
                    held += 1;
                    next = asked.try_recv().ok();
                    // A repaint for every few pictures, not for each one.
                    if next.is_none() || held == 8 {
                        held = 0;
                        unsafe {
                            let window = HWND(window as *mut _);
                            let _ = PostMessageW(Some(window), ICONS, WPARAM(0), LPARAM(0));
                        }
                        next = next.or_else(|| asked.recv().ok());
                    }
                }
            });
            sender
        });
        let _ = sender.send((key.to_owned(), app.clone(), self.px(ICON_SIZE).max(32)));
    }

    pub fn paint(&self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut ps);
            self.paint_contents(dc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    pub fn paint_contents(&self, dc: HDC) {
        let (width, height) = (self.px(WIDTH), self.px(HEIGHT));
        let mut buffer = self.buffer.borrow_mut();
        if buffer
            .as_ref()
            .is_none_or(|d| d.width != width || d.height != height)
        {
            *buffer = Dib::new(width, height).ok();
        }
        let Some(buffer) = buffer.as_mut() else {
            return;
        };
        let target = buffer.dc;
        unsafe {
            if let Some(glass) = self.glass.borrow().image() {
                let _ = BitBlt(target, 0, 0, width, height, Some(glass.dc), 0, 0, SRCCOPY);
            } else {
                let palette = theme::Palette::current();
                buffer
                    .pixels()
                    .fill(glass::packed(theme::channels(palette.background)));
            }
        }
        self.draw(buffer);
        unsafe {
            let _ = BitBlt(dc, 0, 0, width, height, Some(target), 0, 0, SRCCOPY);
        }
    }

    fn draw(&self, buffer: &mut Dib) {
        let mut wanted = Vec::new();
        let controls = {
            let model = self.model.borrow();
            let icons = self.icons.borrow();
            let mut page = Page::new(buffer, self.scale.get(), self.hover.get());
            draw(&model, &icons, &mut page, &mut wanted);
            std::mem::take(&mut page.controls)
        };
        self.controls.replace(controls);
        let model = self.model.borrow();
        for app in wanted {
            let entry = &model.apps[app];
            self.want(&entry.key, &entry.app);
        }
    }
}

/// One painting of the panel. Sizes are in the panel's own units.
struct Page<'a> {
    buffer: &'a mut Dib,
    scale: f32,
    hover: Option<usize>,
    skin: Skin,
    controls: Vec<Control>,
    fonts: Vec<((i32, i32, bool), HFONT)>,
    /// What may be drawn on and clicked, in pixels.
    clip: RECT,
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        for (_, font) in &self.fonts {
            unsafe {
                let _ = DeleteObject((*font).into());
            }
        }
    }
}

fn color([r, g, b]: [u8; 3]) -> COLORREF {
    COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
}

impl<'a> Page<'a> {
    fn new(buffer: &'a mut Dib, scale: f32, hover: Option<usize>) -> Self {
        unsafe {
            SetBkMode(buffer.dc, TRANSPARENT);
        }
        let clip = RECT {
            left: 0,
            top: 0,
            right: buffer.width,
            bottom: buffer.height,
        };
        Self {
            buffer,
            scale,
            hover,
            skin: theme::skin(),
            controls: Vec::new(),
            fonts: Vec::new(),
            clip,
        }
    }

    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    fn rect(&self, [left, top, right, bottom]: [i32; 4]) -> RECT {
        RECT {
            left: self.px(left),
            top: self.px(top),
            right: self.px(right),
            bottom: self.px(bottom),
        }
    }

    /// Registers a clickable area and says whether the pointer is on it.
    fn spot(&mut self, area: [i32; 4], act: Act) -> bool {
        let r = self.rect(area);
        let rect = RECT {
            left: r.left.max(self.clip.left),
            top: r.top.max(self.clip.top),
            right: r.right.min(self.clip.right),
            bottom: r.bottom.min(self.clip.bottom),
        };
        let index = self.controls.len();
        self.controls.push(Control { act, rect });
        self.hover == Some(index)
    }

    fn shape(&mut self, area: [i32; 4], paint: impl Fn([f32; 2], [f32; 4]) -> ([u8; 3], u8, f32)) {
        let r = self.rect(area);
        let bounds = [r.left, r.top, r.right, r.bottom].map(|v| v as f32);
        let (width, clip) = (self.buffer.width, self.clip);
        unsafe {
            let _ = GdiFlush();
        }
        let pixels = self.buffer.pixels();
        for y in r.top.max(clip.top)..r.bottom.min(clip.bottom) {
            for x in r.left.max(clip.left)..r.right.min(clip.right) {
                let (fill, alpha, d) = paint([x as f32 + 0.5, y as f32 + 0.5], bounds);
                let cover = (0.5 - d).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let pixel = &mut pixels[(y * width + x) as usize];
                    *pixel = crate::dock::over(*pixel, fill, (f32::from(alpha) * cover) as u32);
                }
            }
        }
    }

    /// A soft tile with a hairline, which catches the light on Liquid.
    fn card(&mut self, area: [i32; 4], radius: i32, lit: bool) {
        let skin = self.skin;
        let radius = radius as f32 * self.scale;
        let liquid = glass::liquid();
        self.shape(area, |p, bounds| {
            let d = glass::distance(p, bounds, radius);
            let line = (1.0 - (d + 0.6).abs()).clamp(0.0, 1.0);
            let base = if lit { skin.hover } else { skin.card };
            let fill: f32 = if lit { 190.0 } else { 105.0 };
            let (hair, edge) = if liquid {
                let shine = glass::shine(p, bounds, radius);
                ([255; 3], (fill + 420.0 * shine).min(235.0))
            } else {
                (skin.line, fill.max(140.0))
            };
            (
                glass::mix(base, hair, line),
                (fill + (edge - fill) * line).round() as u8,
                d,
            )
        });
    }

    /// What is chosen: a bead of the accent, or a flat one off Liquid.
    fn chosen(&mut self, area: [i32; 4], radius: i32) {
        let accent = self.skin.accent;
        let radius = radius as f32 * self.scale;
        let liquid = glass::liquid();
        self.shape(area, |p, bounds| {
            if liquid {
                glass::bead(p, bounds, radius, accent)
            } else {
                (accent, 255, glass::distance(p, bounds, radius))
            }
        });
    }

    fn write(&mut self, text: &str, area: [i32; 4], size: i32, weight: i32, ink: [u8; 3]) {
        self.text(text, area, (size, weight, false), ink, DT_LEFT);
    }

    fn center(&mut self, text: &str, area: [i32; 4], size: i32, weight: i32, ink: [u8; 3]) {
        self.text(text, area, (size, weight, false), ink, DT_CENTER);
    }

    fn glyph(&mut self, glyph: char, area: [i32; 4], size: i32, ink: [u8; 3]) {
        let mut text = [0; 4];
        let text = glyph.encode_utf8(&mut text);
        self.text(text, area, (size, 400, true), ink, DT_CENTER);
    }

    fn text(
        &mut self,
        label: &str,
        area: [i32; 4],
        key: (i32, i32, bool),
        ink: [u8; 3],
        format: DRAW_TEXT_FORMAT,
    ) {
        let height = -self.px(key.0);
        let font = if let Some((_, font)) = self.fonts.iter().find(|(k, _)| *k == key) {
            *font
        } else {
            let font = if key.2 {
                theme::icon_font(height)
            } else {
                theme::font(height, key.1)
            };
            self.fonts.push((key, font));
            font
        };
        let mut text = wide(label);
        text.pop();
        let mut rect = self.rect(area);
        let dc = self.buffer.dc;
        unsafe {
            let saved = SaveDC(dc);
            IntersectClipRect(
                dc,
                self.clip.left,
                self.clip.top,
                self.clip.right,
                self.clip.bottom,
            );
            SelectObject(dc, font.into());
            SetTextColor(dc, color(ink));
            crate::theme::draw_text(
                dc,
                &mut text,
                &mut rect,
                format | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            let _ = RestoreDC(dc, saved);
        }
    }

    /// The app's own picture, or its first letter until that arrives.
    fn picture(&mut self, icon: Option<&Icon>, name: &str, [x, y]: [i32; 2], size: i32) {
        let Some(icon) = icon else {
            let area = [x, y, x + size, y + size];
            self.card(area, size / 4, false);
            let first: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
            let ink = self.skin.dim;
            self.center(&first, area, size / 2, 600, ink);
            return;
        };
        let side = size as f32 * self.scale;
        let (width, height, clip) = (self.buffer.width, self.buffer.height, self.clip);
        unsafe {
            let _ = GdiFlush();
        }
        // Only the rows of the body are drawn on, so a picture leaving it is cut
        // at the edge along with its row.
        let top = clip.top.max(0);
        let bottom = clip.bottom.min(height);
        if bottom <= top {
            return;
        }
        let rows = (top * width) as usize..(bottom * width) as usize;
        crate::dock::blit_smooth(
            &mut self.buffer.pixels()[rows],
            [width, bottom - top],
            &icon.pixels,
            [icon.width, icon.height],
            [x as f32 * self.scale, y as f32 * self.scale - top as f32],
            side,
        );
    }
}

fn shrunk(icon: Icon, size: i32) -> Icon {
    let side = size as usize;
    if icon.width <= side && icon.height <= side {
        return icon;
    }
    let mut pixels = vec![0; side * side];
    crate::dock::blit_smooth(
        &mut pixels,
        [size, size],
        &icon.pixels,
        [icon.width, icon.height],
        [0.0, 0.0],
        size as f32,
    );
    Icon {
        width: side,
        height: side,
        pixels,
    }
}

fn greeting(hour: u16) -> &'static str {
    match hour {
        5..12 => "Good morning",
        12..17 => "Good afternoon",
        17..22 => "Good evening",
        _ => "A quiet night",
    }
}

fn draw(
    model: &Model,
    icons: &HashMap<String, Option<Icon>>,
    page: &mut Page,
    wanted: &mut Vec<usize>,
) {
    let Skin { ink, dim, .. } = page.skin;
    let accent = page.skin.accent;
    let now = unsafe { GetLocalTime() };
    page.write(greeting(now.wHour), [PAD + 2, 18, 360, 50], 22, 700, ink);
    let count = format!("{} apps, type to find one", model.apps.len());
    page.write(&count, [PAD + 2, 48, 360, 66], 11, 400, dim);

    // The three ways of looking.
    let left = WIDTH - PAD - 3 * 64 - 6;
    page.card([left, 24, WIDTH - PAD, 56], 16, false);
    for (n, view) in View::ALL.into_iter().enumerate() {
        let x = left + 3 + n as i32 * 64;
        let area = [x, 27, x + 64, 53];
        let lit = page.spot(area, Act::View(view));
        if model.view == view {
            page.chosen(area, 13);
            let on = glass::ink_on(accent);
            page.center(view.name(), area, 11, 600, on);
        } else {
            let ink = if lit { ink } else { dim };
            page.center(view.name(), area, 11, 400, ink);
        }
    }

    let field = [PAD, 78, WIDTH - PAD, 118];
    page.card(field, 20, !model.query.is_empty());
    page.glyph(glyph::SEARCH, [PAD + 8, 78, PAD + 40, 118], 14, dim);
    if model.query.is_empty() {
        page.write("Search your apps", [PAD + 44, 78, 420, 118], 13, 400, dim);
    } else {
        let typed = format!("{}\u{2502}", model.query);
        page.write(&typed, [PAD + 44, 78, WIDTH - PAD - 16, 118], 13, 600, ink);
    }

    let title = match (model.query.trim().is_empty(), model.folder) {
        (false, _) => "Best matches",
        (true, Some(group)) if model.view == View::Folders => GROUPS[group],
        (true, _) => match model.view {
            View::Folders => "Your shelves",
            View::Grid => "All apps",
            View::List => "A to Z",
        },
    };
    let in_folder = model.folder.is_some() && model.query.is_empty() && model.view == View::Folders;
    if in_folder {
        let back = [PAD, 130, PAD + 30, 160];
        let lit = page.spot(back, Act::Back);
        page.card(back, 15, lit);
        page.glyph(glyph::BACK, back, 11, ink);
    }
    let x = if in_folder { PAD + 40 } else { PAD + 2 };
    page.write(title, [x, 130, WIDTH - PAD, 160], 13, 600, ink);

    if model.apps.is_empty() {
        page.center("Finding your apps\u{2026}", BODY, 13, 400, dim);
    } else if matches!(model.shown(), Shown::Folders) {
        folders(model, icons, page, wanted);
    } else {
        apps_body(model, icons, page, wanted);
    }
    footer(model, page);
}

fn folders(
    model: &Model,
    icons: &HashMap<String, Option<Icon>>,
    page: &mut Page,
    wanted: &mut Vec<usize>,
) {
    let Skin { ink, dim, .. } = page.skin;
    let gap = 12;
    let size = [
        (BODY[2] - BODY[0] - gap * 2) / 3,
        (BODY[3] - BODY[1] - gap * 2) / 3,
    ];
    for (n, group) in model.folders().into_iter().enumerate().take(9) {
        let x = BODY[0] + (n as i32 % 3) * (size[0] + gap);
        let y = BODY[1] + (n as i32 / 3) * (size[1] + gap);
        let area = [x, y, x + size[0], y + size[1]];
        let lit = page.spot(area, Act::Folder(group));
        page.card(area, 22, lit);
        let members = model.members(group);
        let shown = members.len().min(4) as i32;
        let start = x + (size[0] - (shown * 30 + (shown - 1).max(0) * 4)) / 2;
        for (k, &app) in members.iter().take(4).enumerate() {
            let entry = &model.apps[app];
            wanted.push(app);
            page.picture(
                icons.get(&entry.key).and_then(Option::as_ref),
                &entry.app.name,
                [start + k as i32 * 34, y + 22],
                30,
            );
        }
        page.center(
            GROUPS[group],
            [x + 6, y + 68, area[2] - 6, y + 92],
            12,
            600,
            ink,
        );
        let count = match members.len() {
            1 => "1 app".to_owned(),
            n => format!("{n} apps"),
        };
        page.center(&count, [x + 6, y + 90, area[2] - 6, y + 106], 10, 400, dim);
    }
}

fn apps_body(
    model: &Model,
    icons: &HashMap<String, Option<Icon>>,
    page: &mut Page,
    wanted: &mut Vec<usize>,
) {
    let Skin { ink, dim, .. } = page.skin;
    let grid = matches!(model.shown(), Shown::Grid(_));
    let (places, heads, _) = model.places();
    if places.is_empty() {
        let text = if model.query.is_empty() {
            "Nothing here yet"
        } else {
            "No app by that name"
        };
        page.center(text, BODY, 13, 400, dim);
        return;
    }
    let previous = page.clip;
    page.clip = page.rect(BODY);
    let down = BODY[1] - model.scroll;
    let room = BODY[3] - BODY[1];
    let visible = |top: i32, bottom: i32| bottom > model.scroll && top < model.scroll + room;
    for (letter, y) in heads {
        if visible(y, y + LETTER) {
            let area = [BODY[0] + 10, y + down, BODY[2], y + down + LETTER];
            let accent = page.skin.accent;
            page.write(&letter.to_string(), area, 12, 700, accent);
        }
    }
    for (n, (app, [l, t, r, b])) in places.into_iter().enumerate() {
        if !visible(t, b) {
            continue;
        }
        let entry = &model.apps[app];
        let area = [l, t + down, r, b + down];
        let lit = page.spot(area, Act::Open(app)) || (model.steering && model.selected == n);
        if lit {
            page.card(area, 16, true);
        }
        wanted.push(app);
        let icon = icons.get(&entry.key).and_then(Option::as_ref);
        let name = &entry.app.name;
        if grid {
            let x = (l + r) / 2 - 22;
            page.picture(icon, name, [x, area[1] + 10], ICON_SIZE);
            let label = [l + 3, area[1] + 60, r - 3, area[1] + 82];
            page.center(name, label, 10, 400, ink);
        } else {
            page.picture(icon, name, [l + 10, area[1] + 6], 30);
            page.write(name, [l + 54, area[1], r - 110, area[3]], 13, 400, ink);
            let group = GROUPS[entry.group];
            page.text(
                group,
                [r - 110, area[1], r - 12, area[3]],
                (10, 400, false),
                dim,
                DT_RIGHT,
            );
        }
    }
    page.clip = previous;
}

fn footer(model: &Model, page: &mut Page) {
    let Skin { ink, dim, .. } = page.skin;
    let top = HEIGHT - PAD - 40;
    page.card([PAD, top, WIDTH - PAD, top + 40], 20, false);
    if model.power {
        let choices = [
            (Power::Lock, glyph::LOCK, "Lock"),
            (Power::Sleep, glyph::SLEEP, "Sleep"),
            (Power::SignOut, glyph::SIGN_OUT, "Sign out"),
            (Power::Restart, glyph::RESTART, "Restart"),
            (Power::Shutdown, glyph::POWER, "Shut down"),
        ];
        let width = (WIDTH - PAD * 2 - 44) / choices.len() as i32;
        for (n, (power, icon, label)) in choices.into_iter().enumerate() {
            let x = PAD + 4 + n as i32 * width;
            let area = [x, top + 4, x + width - 2, top + 36];
            let lit = page.spot(area, Act::Power(power));
            let armed = model.armed == Some(power);
            if armed {
                page.chosen(area, 16);
            } else if lit {
                page.card(area, 16, true);
            }
            let ink = if armed {
                glass::ink_on(page.skin.accent)
            } else {
                ink
            };
            page.glyph(icon, [x + 2, area[1], x + 20, area[3]], 12, ink);
            let label = if armed { "Sure?" } else { label };
            page.write(label, [x + 22, area[1], area[2], area[3]], 11, 600, ink);
        }
    } else {
        let places = [
            (Act::Files, glyph::FILES, "Files"),
            (Act::Downloads, glyph::DOWNLOADS, "Downloads"),
            (Act::Settings, glyph::SETTINGS, "Settings"),
            (Act::DockSettings, glyph::DOCK, "Dock"),
        ];
        let width = (WIDTH - PAD * 2 - 48) / places.len() as i32;
        for (n, (act, icon, label)) in places.into_iter().enumerate() {
            let x = PAD + 4 + n as i32 * width;
            let area = [x, top + 4, x + width - 4, top + 36];
            if page.spot(area, act) {
                page.card(area, 16, true);
            }
            page.glyph(icon, [x + 6, area[1], x + 28, area[3]], 13, dim);
            page.write(label, [x + 32, area[1], area[2], area[3]], 11, 600, ink);
        }
    }
    let close = [WIDTH - PAD - 40, top + 4, WIDTH - PAD - 4, top + 36];
    let lit = page.spot(close, Act::PowerMenu);
    if lit || model.power {
        page.card(close, 16, true);
    }
    page.glyph(glyph::POWER, close, 14, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Model {
        let names = [
            "Calculator",
            "Calendar",
            "Camera",
            "Microsoft Edge",
            "Paint",
            "Spotify",
            "Terminal",
            "Visual Studio Code",
            "Word",
            "Settings",
            "Uninstall Something",
            "Zed Thing",
        ];
        let apps: Vec<_> = names
            .iter()
            .map(|name| apps::action(name, &format!("test:{name}")))
            .collect();
        let mut model = Model::default();
        model.set_apps(&apps, &apps[3..5]);
        model
    }

    #[test]
    fn apps_are_gathered_into_the_groups_their_names_say() {
        assert_eq!(GROUPS[group_of("Microsoft Edge")], "Web & chat");
        assert_eq!(GROUPS[group_of("Visual Studio Code")], "Build");
        assert_eq!(GROUPS[group_of("Windows PowerShell")], "Build");
        assert_eq!(GROUPS[group_of("Windows Media Player")], "Play & listen");
        assert_eq!(GROUPS[group_of("Snipping Tool")], "Create");
        assert_eq!(GROUPS[group_of("Zed Thing")], "Everything else");
        // A word must start where the keyword does.
        assert_eq!(group_of("Barcode Maker"), OTHER);
    }

    #[test]
    fn uninstallers_are_left_out_and_every_app_has_a_folder() {
        let model = sample();
        assert_eq!(model.apps.len(), 11);
        let gathered: usize = model
            .folders()
            .into_iter()
            .filter(|&group| group != RECENT)
            .map(|group| model.members(group).len())
            .sum();
        assert_eq!(gathered, model.apps.len());
        assert_eq!(model.members(RECENT).len(), 2);
    }

    #[test]
    #[ignore = "reads the apps installed on this PC"]
    fn installed_apps_have_icons() {
        let mut model = Model::default();
        model.set_apps(&apps::discover().unwrap(), &[]);
        let _apartment = apps::Apartment::enter().unwrap();
        let missing: Vec<_> = model
            .apps
            .iter()
            .filter(|entry| icons::load(&entry.app, ICON_SIZE, None).is_none())
            .map(|entry| (&entry.app.name, entry.app.location()))
            .collect();
        println!("{} of {} without an icon", missing.len(), model.apps.len());
        assert!(missing.len() * 20 < model.apps.len(), "{missing:#?}");
    }

    #[test]
    fn typing_finds_names_that_start_with_it_first() {
        let mut model = sample();
        model.query = "c".into();
        let names: Vec<_> = model
            .matches()
            .into_iter()
            .map(|i| model.apps[i].app.name.as_str())
            .collect();
        assert_eq!(&names[..3], ["Calculator", "Calendar", "Camera"]);
        assert_eq!(names[3], "Visual Studio Code");
        assert!(matches!(model.shown(), Shown::List { letters: false, .. }));
    }

    #[test]
    fn arrow_keys_stay_on_the_apps_and_scroll_to_them() {
        let mut model = sample();
        model.view = View::List;
        model.step(1);
        assert_eq!(model.selected, 0);
        model.step(100);
        assert_eq!(model.selected, model.apps.len() - 1);
        assert_eq!(model.scroll, model.max_scroll());
        model.step(-100);
        assert_eq!(model.selected, 0);
    }

    #[test]
    #[ignore = "draws the launcher for a visual check; needs GLASSDRIFT_PREVIEWS"]
    fn render_launcher_previews() {
        use crate::settings::{Appearance, GlassFinish};
        theme::register_fonts();
        theme::set_accent("#7aa2f7");
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        for (name, appearance) in [("dark", Appearance::Dark), ("light", Appearance::Light)] {
            theme::configure(appearance, GlassFinish::Liquid);
            let mut states: Vec<(&str, Model)> = Vec::new();
            for (state, view, open, query, power) in [
                ("folders", View::Folders, None, "", false),
                ("folder", View::Folders, Some(2), "", false),
                ("grid", View::Grid, None, "", false),
                ("list", View::List, None, "", false),
                ("search", View::List, None, "ca", true),
            ] {
                let mut model = sample();
                (model.view, model.folder, model.power) = (view, open, power);
                model.query = query.into();
                model.steering = !query.is_empty();
                states.push((state, model));
            }
            for (state, model) in states {
                let canvas = [WIDTH + 80, HEIGHT + 60];
                let mut dib = Dib::new(WIDTH, HEIGHT).unwrap();
                glass::stage::glass(&mut dib, [40, 30], canvas, RADIUS as f32);
                let mut page = Page::new(&mut dib, 1.0, None);
                draw(&model, &HashMap::new(), &mut page, &mut Vec::new());
                drop(page);
                unsafe {
                    let _ = GdiFlush();
                }
                glass::stage::save(
                    &folder.join(format!("launcher-{name}-{state}.png")),
                    dib.pixels(),
                    [WIDTH, HEIGHT],
                    [40, 30],
                    canvas,
                    RADIUS as f32,
                );
            }
        }
    }

    #[test]
    #[ignore = "renders README frames from synthetic data; run with --test-threads=1"]
    fn render_readme_launcher_frames() {
        // Only well-known programs are shown, so nobody's own list appears.
        const SHOWN: [&str; 24] = [
            "Calculator",
            "Calendar",
            "Camera",
            "Clock",
            "File Explorer",
            "Google Chrome",
            "Microsoft Edge",
            "Microsoft Store",
            "Notepad",
            "Outlook",
            "Paint",
            "Photos",
            "PowerPoint",
            "Settings",
            "Snipping Tool",
            "Spotify",
            "Task Manager",
            "Terminal",
            "Visual Studio Code",
            "Word",
            "Excel",
            "Media Player",
            "VLC media player",
            "Sticky Notes",
        ];
        theme::register_fonts();
        theme::set_accent("#3b82f6");
        theme::configure(
            crate::settings::Appearance::Light,
            crate::settings::GlassFinish::Liquid,
        );
        let _apartment = apps::Apartment::enter().unwrap();
        let apps: Vec<_> = apps::discover()
            .unwrap()
            .into_iter()
            .filter(|app| SHOWN.contains(&app.name.as_str()))
            .collect();
        let icons: HashMap<_, _> = apps
            .iter()
            .map(|app| {
                let icon = icons::load(app, 48, None).map(|icon| shrunk(icon, 44));
                (app.key(), icon)
            })
            .collect();
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        let states = [
            (View::List, None, "", 0, false),
            (View::List, None, "", 200, false),
            (View::List, None, "c", 0, false),
            (View::List, None, "ca", 0, false),
            (View::Grid, None, "", 0, false),
            (View::Folders, None, "", 0, false),
            (View::Folders, Some(2), "", 0, false),
            (View::List, None, "", 0, true),
        ];
        for (n, (view, open, query, scroll, power)) in states.into_iter().enumerate() {
            let mut model = Model::default();
            model.set_apps(&apps, &apps[..apps.len().min(6)]);
            (model.view, model.folder, model.scroll, model.power) = (view, open, scroll, power);
            model.query = query.into();
            model.steering = !query.is_empty();
            let canvas = [WIDTH + 80, HEIGHT + 60];
            let mut dib = Dib::new(WIDTH, HEIGHT).unwrap();
            glass::stage::glass(&mut dib, [40, 30], canvas, RADIUS as f32);
            let mut page = Page::new(&mut dib, 1.0, None);
            draw(&model, &icons, &mut page, &mut Vec::new());
            drop(page);
            unsafe {
                let _ = GdiFlush();
            }
            glass::stage::save(
                &folder.join(format!("readme-launcher-{n}.png")),
                dib.pixels(),
                [WIDTH, HEIGHT],
                [40, 30],
                canvas,
                RADIUS as f32,
            );
        }
    }
}
