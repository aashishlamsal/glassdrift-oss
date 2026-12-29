//! GlassDrift's own quick settings flyout: Wi-Fi, Bluetooth, sound, brightness
//! and power. The page structure follows Smooth's quick settings
//! (crates/shell/src/views/quick.rs, GPL-3.0-only); the drawing is GlassDrift's.
//! The To-do and Notes widgets open their lists here too; ticking and deleting
//! single to-dos works as in the to-do tab of Smooth's home panel.

use crate::{
    dock::{Dib, Layout},
    glass::{self, LiveGlass, Material},
    system_control::{
        Post, audio,
        net::{self, Net},
        power,
    },
    theme::{self, Palette},
    wide,
    widget_data::productivity::{NotesState, TodoList},
};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, mpsc::Sender};
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

const WIDTH: i32 = 360;
const PAD: i32 = 14;
const RADIUS: i32 = 28;
const LIST_TOP: i32 = 62;
const ROW: i32 = 50;
const FOOT: i32 = 36;
const ANIMATION_MS: f32 = 170.0;
pub const GLASS_TIMER: usize = 1;
pub const ANIMATE_TIMER: usize = 2;
/// Posted by the worker threads when they have news.
pub const NEWS: u32 = WM_APP + 40;
const ITEM: i32 = 44;
const MOST_ITEMS: usize = 100;
/// The longest to-do and note, in characters.
const TODO_LENGTH: usize = 200;
const NOTE_LENGTH: usize = 500;

/// Segoe Fluent Icons on Windows 11, falling back to Segoe MDL2 Assets on Windows 10.
mod glyph {
    pub const WIFI: char = '\u{E701}';
    pub const BLUETOOTH: char = '\u{E702}';
    pub const HOTSPOT: char = '\u{E704}';
    pub const SUN: char = '\u{E706}';
    pub const MOON: char = '\u{E708}';
    pub const AIRPLANE: char = '\u{E709}';
    pub const SETTINGS: char = '\u{E713}';
    pub const BACK: char = '\u{E72B}';
    pub const REFRESH: char = '\u{E72C}';
    pub const LOCK: char = '\u{E72E}';
    pub const CHECK: char = '\u{E73E}';
    pub const ADD: char = '\u{E710}';
    pub const CLOSE: char = '\u{E711}';
    pub const EDIT: char = '\u{E70F}';
    pub const TODO: char = '\u{E762}';
    pub const NOTE: char = '\u{E70B}';
    pub const MUTE: char = '\u{E74F}';
    pub const SPEAKER: char = '\u{E767}';
    pub const RIGHT: char = '\u{E76C}';
    pub const ACCESS: char = '\u{E776}';
    pub const BELL: char = '\u{EA8F}';
    pub const NIGHT: char = '\u{E793}';
    pub const CROP: char = '\u{E7A8}';
    pub const CAST: char = '\u{E7F4}';
    pub const HEADPHONES: char = '\u{E7F6}';
    pub const GAUGE: char = '\u{EC4A}';
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Main,
    Wifi,
    Bluetooth,
    Sound,
    Power,
    Todos,
    Notes,
}

impl Page {
    /// The pages with a list you keep and a field to add to it.
    fn is_list(self) -> bool {
        matches!(self, Self::Todos | Self::Notes)
    }
}

#[derive(Clone, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
}

#[derive(Clone, PartialEq)]
enum Act {
    Open(Page),
    Wifi(bool),
    Bluetooth(bool),
    Mute,
    Slide(Slide),
    Theme,
    Launch(&'static str, &'static str),
    Lock,
    Connect(String, bool),
    Disconnect,
    Submit,
    Scan,
    Output(String),
    MuteApp(String, bool),
    Mode(power::Mode),
    Plan(u128),
    Tick(usize),
    Remove(usize),
    Edit(usize),
    ClearDone,
    Keep,
}

/// What the dock has to do for the panel.
#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    Launch(&'static str, &'static str),
    ToggleTheme,
    /// The to-dos or notes changed and need saving.
    Lists(TodoList, NotesState),
}

struct Control {
    act: Act,
    /// Names the control in test failures.
    #[cfg_attr(not(test), allow(dead_code))]
    label: String,
    rect: RECT,
}

/// Everything the panel shows.
#[derive(Default)]
struct Model {
    page: Page,
    net: Net,
    sound: audio::Sound,
    battery: Option<power::Battery>,
    mode: Option<power::Mode>,
    plans: Vec<power::Plan>,
    screens: Vec<power::Screen>,
    monitor: isize,
    /// The secured network being joined, and the password typed so far.
    ask: Option<(String, String)>,
    scroll: i32,
    todos: TodoList,
    notes: NotesState,
    /// What is in the field under a list, and the note it replaces.
    draft: String,
    editing: Option<usize>,
}

impl Model {
    fn screen(&self) -> Option<&power::Screen> {
        self.screens.iter().find(|s| s.monitor == self.monitor)
    }

    fn set_level(&mut self, slide: &Slide, level: f32) {
        match slide {
            Slide::Volume => {
                self.sound.volume = level;
                self.sound.muted = level <= 0.001;
            }
            Slide::Brightness(monitor) => {
                if let Some(screen) = self.screens.iter_mut().find(|s| s.monitor == *monitor) {
                    screen.level = level;
                }
            }
            Slide::App(exe) => {
                if let Some(session) = self.sound.sessions.iter_mut().find(|s| s.exe == *exe) {
                    session.volume = level;
                    session.muted = false;
                }
            }
        }
    }

    /// Height of the scrolling list on the current page.
    fn list_height(&self) -> i32 {
        match self.page {
            Page::Wifi => self.net.networks.len() as i32 * ROW + i32::from(self.ask.is_some()) * 46,
            Page::Bluetooth => self.net.devices.len() as i32 * ROW,
            Page::Sound => {
                56 + self.sound.devices.len() as i32 * 44
                    + self.sound.sessions.len().max(1) as i32 * 56
                    + 12
            }
            Page::Todos => self.todos.items.len() as i32 * ITEM,
            Page::Notes => self.notes.entries.len() as i32 * ITEM,
            Page::Main | Page::Power => 0,
        }
    }

    fn height(&self) -> i32 {
        match self.page {
            Page::Main => {
                let sliders = 1 + i32::from(self.screen().is_some());
                PAD * 2 + 124 + 12 + sliders * 46 + 132 + 10 + FOOT
            }
            Page::Wifi | Page::Bluetooth | Page::Todos | Page::Notes => 440,
            Page::Sound => (LIST_TOP + self.list_height() + 10 + FOOT + PAD).min(560),
            Page::Power => {
                let battery = if self.battery.is_some() { 76 } else { 0 };
                let mode = if self.mode.is_some() { 80 } else { 0 };
                LIST_TOP
                    + battery
                    + mode
                    + 28
                    + self.plans.len().min(5) as i32 * 44
                    + 10
                    + FOOT
                    + PAD
            }
        }
    }

    fn list_rect(&self) -> [i32; 4] {
        [PAD, LIST_TOP, WIDTH - PAD, self.height() - PAD - FOOT - 10]
    }

    fn max_scroll(&self) -> i32 {
        let [_, top, _, bottom] = self.list_rect();
        (self.list_height() - (bottom - top)).max(0)
    }

    /// Adds the typed line, or puts it in place of the note being edited.
    fn keep(&mut self) -> bool {
        let text = self.draft.clone();
        let kept = match (self.page, self.editing) {
            (Page::Todos, _) => self.todos.items.len() < MOST_ITEMS && self.todos.add(&text),
            (Page::Notes, Some(index)) => self.notes.update(index, &text),
            (Page::Notes, None) => self.notes.entries.len() < MOST_ITEMS && self.notes.add(&text),
            _ => false,
        };
        if kept {
            // A new line is added at the end, so show the end.
            if self.editing.take().is_none() {
                self.scroll = self.max_scroll();
            }
            self.draft.clear();
        }
        kept
    }

    fn type_into_draft(&mut self, unit: u16, pasted: Option<String>) {
        const BACKSPACE: u16 = 8;
        let limit = if self.page == Page::Todos {
            TODO_LENGTH
        } else {
            NOTE_LENGTH
        };
        if unit == BACKSPACE {
            self.draft.pop();
        } else if let Some(text) = pasted {
            // One line: line breaks in the clipboard become spaces.
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            self.draft.push_str(&line);
        } else if let Some(c) = char::from_u32(u32::from(unit))
            .filter(|c| !c.is_control() && !(*c == ' ' && self.draft.is_empty()))
        {
            self.draft.push(c);
        }
        if let Some((end, _)) = self.draft.char_indices().nth(limit) {
            self.draft.truncate(end);
        }
    }
}

#[derive(Default)]
struct Inbox {
    net: Option<Net>,
    sound: Option<audio::Sound>,
    schemes: Option<(Option<power::Mode>, Vec<power::Plan>)>,
    screens: Option<Vec<power::Screen>>,
}

struct Workers {
    net: Sender<net::Cmd>,
    sound: Sender<audio::Cmd>,
    schemes: Sender<power::Pick>,
    brightness: Sender<power::Cmd>,
}

#[derive(Clone, Copy)]
struct Placement {
    center: i32,
    bottom: i32,
    work: RECT,
    material: Material,
}

pub struct QuickPanel {
    pub hwnd: HWND,
    scale: Cell<f32>,
    model: RefCell<Model>,
    inbox: Arc<Mutex<Inbox>>,
    workers: RefCell<Option<Workers>>,
    controls: RefCell<Vec<Control>>,
    hover: Cell<Option<usize>>,
    focus: Cell<Option<usize>>,
    pressed: Cell<Option<usize>>,
    dragging: RefCell<Option<(Slide, RECT)>>,
    glass: RefCell<LiveGlass>,
    buffer: RefCell<Option<Dib>>,
    placement: Cell<Option<Placement>>,
    /// Start of the running animation; `true` when the window itself is opening.
    animation: Cell<Option<(Instant, bool)>>,
    motion: Cell<bool>,
    closed_at: Cell<Option<Instant>>,
    idle: Cell<crate::perf::BufferIdleTracker>,
}

impl QuickPanel {
    pub fn new(instance: HINSTANCE, owner: HWND, proc: WNDPROC) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftQuickPanel");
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
                w!("GlassDrift quick settings"),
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
                inbox: Arc::default(),
                workers: RefCell::new(None),
                controls: RefCell::new(Vec::new()),
                hover: Cell::new(None),
                focus: Cell::new(None),
                pressed: Cell::new(None),
                dragging: RefCell::new(None),
                glass: RefCell::new(LiveGlass::new()),
                buffer: RefCell::new(None),
                placement: Cell::new(None),
                animation: Cell::new(None),
                motion: Cell::new(true),
                closed_at: Cell::new(None),
                idle: Cell::new(crate::perf::BufferIdleTracker::new()),
            })
        }
    }

    /// Starts the worker threads the first time anything needs them.
    fn start(&self) {
        if self.workers.borrow().is_some() {
            return;
        }
        fn post<T: 'static>(
            inbox: &Arc<Mutex<Inbox>>,
            hwnd: HWND,
            put: fn(&mut Inbox, T),
        ) -> Post<T> {
            let inbox = inbox.clone();
            let window = hwnd.0 as isize;
            Arc::new(move |value| {
                if let Ok(mut inbox) = inbox.lock() {
                    put(&mut inbox, value);
                }
                // The HWND is only a notification target.
                unsafe {
                    let _ = PostMessageW(Some(HWND(window as _)), NEWS, WPARAM(0), LPARAM(0));
                }
            })
        }
        let (inbox, hwnd) = (&self.inbox, self.hwnd);
        self.workers.replace(Some(Workers {
            net: net::start(post(inbox, hwnd, |i, v| i.net = Some(v))),
            sound: audio::start(post(inbox, hwnd, |i, v| i.sound = Some(v))),
            schemes: power::schemes(post(inbox, hwnd, |i, v| i.schemes = Some(v))),
            brightness: power::brightness(post(inbox, hwnd, |i, v| i.screens = Some(v))),
        }));
    }

    fn net(&self, command: net::Cmd) {
        if let Some(workers) = self.workers.borrow().as_ref() {
            let _ = workers.net.send(command);
        }
    }

    fn sound(&self, command: audio::Cmd) {
        if let Some(workers) = self.workers.borrow().as_ref() {
            let _ = workers.sound.send(command);
        }
    }

    /// What the To-do and Notes pages show.
    pub fn set_lists(&self, todos: TodoList, notes: NotesState) {
        let mut model = self.model.borrow_mut();
        (model.todos, model.notes) = (todos, notes);
    }

    /// Takes what the workers reported. Returns the radios, when they changed.
    pub fn news(&self) -> Option<(Option<bool>, Option<bool>)> {
        let news = std::mem::take(&mut *self.inbox.lock().ok()?);
        let before = self.model.borrow().height();
        let mut radios = None;
        {
            let mut model = self.model.borrow_mut();
            if let Some(net) = news.net {
                radios = Some((net.wifi, net.bluetooth));
                if net.wifi != Some(true)
                    || net.blocked
                    || model.ask.as_ref().is_some_and(|(ssid, _)| {
                        !net.networks
                            .iter()
                            .any(|n| n.ssid == *ssid && n.secure && !n.known && !n.connected)
                    })
                {
                    model.ask = None;
                }
                model.net = net;
            }
            if let Some(mut sound) = news.sound {
                // A dragged slider is ahead of what Windows reports.
                match self.dragging.borrow().as_ref() {
                    Some((Slide::Volume, _)) => sound.volume = model.sound.volume,
                    Some((Slide::App(exe), _)) => {
                        let held = model.sound.sessions.iter().find(|s| s.exe == *exe);
                        if let (Some(held), Some(new)) =
                            (held, sound.sessions.iter_mut().find(|s| s.exe == *exe))
                        {
                            new.volume = held.volume;
                        }
                    }
                    _ => {}
                }
                model.sound = sound;
            }
            if let Some((mode, plans)) = news.schemes {
                (model.mode, model.plans) = (mode, plans);
            }
            if let Some(screens) = news.screens {
                model.screens = screens;
            }
            model.scroll = model.scroll.min(model.max_scroll());
        }
        if self.visible() {
            if self.model.borrow().height() != before {
                self.place();
            }
            self.invalidate();
        }
        radios
    }

    /// Flips a radio from the dock tile, without opening the panel.
    pub fn toggle_radio(&self, page: Page, on: bool) {
        self.start();
        match page {
            Page::Wifi => self.net(net::Cmd::WifiPower(on)),
            Page::Bluetooth => self.net(net::Cmd::BluetoothPower(on)),
            _ => {}
        }
    }

    pub fn page(&self) -> Page {
        self.model.borrow().page
    }

    /// Whether a click on the tile has just closed the panel by taking the focus.
    pub fn just_closed(&self) -> bool {
        self.closed_at
            .get()
            .is_some_and(|at| at.elapsed().as_millis() < 250)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &self,
        page: Page,
        layout: Layout,
        center: f32,
        work: RECT,
        mut material: Material,
        monitor: isize,
        motion: bool,
    ) {
        self.start();
        let scale = layout
            .dpi_scale
            .min((work.right - work.left) as f32 / WIDTH as f32)
            .min((work.bottom - work.top) as f32 / 580.0)
            .max(0.25);
        self.hide();
        let mut idle = self.idle.get();
        idle.mark_shown();
        self.idle.set(idle);
        self.scale.set(scale);
        self.motion.set(motion);
        self.glass.borrow_mut().clear(self.hwnd);
        material.scale = scale;
        self.placement.set(Some(Placement {
            center: layout.origin.x + (center * layout.scale).round() as i32,
            bottom: layout.origin.y - self.px(7),
            work,
            material,
        }));
        {
            let mut model = self.model.borrow_mut();
            model.monitor = monitor;
            model.battery = power::battery();
        }
        self.enter(page);
        if let Some(workers) = self.workers.borrow().as_ref() {
            let _ = workers.net.send(net::Cmd::Refresh);
            let _ = workers.sound.send(audio::Cmd::Watch(true));
            let _ = workers.schemes.send(power::Pick::Refresh);
            let _ = workers.brightness.send(power::Cmd::Refresh);
        }
        self.animate(true);
        self.place();
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            SetTimer(Some(self.hwnd), GLASS_TIMER, glass::STILL_INTERVAL_MS, None);
        }
        self.invalidate();
    }

    /// Sets up a page without moving the window.
    fn enter(&self, page: Page) {
        {
            let mut model = self.model.borrow_mut();
            model.page = page;
            model.scroll = 0;
            model.ask = None;
            model.draft.clear();
            model.editing = None;
        }
        self.hover.set(None);
        self.focus.set(None);
        self.pressed.set(None);
        self.controls.borrow_mut().clear();
        match page {
            Page::Wifi => self.net(net::Cmd::Scan),
            Page::Bluetooth => self.net(net::Cmd::Devices),
            _ => {}
        }
    }

    fn open(&self, page: Page) {
        self.enter(page);
        self.animate(false);
        self.place();
        self.invalidate();
    }

    fn animate(&self, opening: bool) {
        if !self.motion.get() {
            self.animation.set(None);
            return;
        }
        self.animation.set(Some((Instant::now(), opening)));
        unsafe {
            SetTimer(Some(self.hwnd), ANIMATE_TIMER, 10, None);
        }
    }

    /// How much of the animation is still to come, eased; and whether it is the opening one.
    fn remaining(&self) -> (f32, bool) {
        self.animation
            .get()
            .map_or((0.0, false), |(start, opening)| {
                let t = (start.elapsed().as_secs_f32() * 1000.0 / ANIMATION_MS).min(1.0);
                ((1.0 - t).powi(3), opening)
            })
    }

    pub fn animation_frame(&self) {
        let (left, opening) = self.remaining();
        if opening {
            self.move_window(left);
        }
        if left <= 0.0 {
            self.animation.set(None);
            unsafe {
                let _ = KillTimer(Some(self.hwnd), ANIMATE_TIMER);
            }
        }
        self.invalidate();
    }

    fn target(&self) -> Option<RECT> {
        let place = self.placement.get()?;
        let width = self.px(WIDTH);
        let height = self.px(self.model.borrow().height());
        let work = place.work;
        let left = (place.center - width / 2).clamp(work.left, (work.right - width).max(work.left));
        let top = (place.bottom - height).clamp(work.top, (work.bottom - height).max(work.top));
        Some(RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        })
    }

    /// Positions the window `left` of the way short of where it belongs.
    fn move_window(&self, left: f32) {
        let Some(target) = self.target() else { return };
        unsafe {
            let alpha = (255.0 * (1.0 - left)).round() as u8;
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                target.left,
                target.top + (left * self.px(18) as f32).round() as i32,
                target.right - target.left,
                target.bottom - target.top,
                SWP_SHOWWINDOW,
            );
        }
    }

    /// Sizes the window above its anchor and samples the glass behind it.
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
        self.move_window(self.remaining().0 * f32::from(u8::from(self.remaining().1)));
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
        // Battery level and charging change on their own.
        let battery = power::battery();
        if self.model.borrow().battery != battery {
            self.model.borrow_mut().battery = battery;
            self.invalidate();
        }
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn hide(&self) {
        if !self.visible() {
            return;
        }
        self.closed_at.set(Some(Instant::now()));
        self.dragging.replace(None);
        self.animation.set(None);
        self.model.borrow_mut().ask = None;
        self.sound(audio::Cmd::Watch(false));
        self.glass.borrow_mut().end_drag();
        let mut idle = self.idle.get();
        idle.mark_hidden(Instant::now());
        self.idle.set(idle);
        unsafe {
            let _ = KillTimer(Some(self.hwnd), GLASS_TIMER);
            let _ = KillTimer(Some(self.hwnd), ANIMATE_TIMER);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn trim_if_hidden(&self, now: Instant) -> bool {
        if self.visible() {
            return false;
        }
        let mut idle = self.idle.get();
        if !idle.should_release(now) {
            return false;
        }
        let buffer = self.buffer.borrow_mut().take().is_some();
        let glass = self.glass.borrow_mut().release_buffers(self.hwnd);
        idle.mark_released();
        self.idle.set(idle);
        buffer || glass
    }

    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale.get()).round() as i32
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn hit(&self, point: POINT) -> Option<usize> {
        // Later controls lie on top of earlier ones.
        self.controls.borrow().iter().rposition(|c| {
            (c.rect.left..c.rect.right).contains(&point.x)
                && (c.rect.top..c.rect.bottom).contains(&point.y)
        })
    }

    pub fn hover(&self, point: Option<POINT>) {
        let dragged = self.dragging.borrow().clone();
        if let (Some((slide, rect)), Some(point)) = (dragged, point) {
            self.drag(slide, rect, point);
            return;
        }
        let next = point.and_then(|p| self.hit(p));
        if self.hover.replace(next) != next {
            self.invalidate();
        }
    }

    fn drag(&self, slide: Slide, rect: RECT, point: POINT) {
        let knob = (rect.bottom - rect.top) as f32;
        let span = ((rect.right - rect.left) as f32 - knob).max(1.0);
        let level = ((point.x as f32 - rect.left as f32 - knob / 2.0) / span).clamp(0.0, 1.0);
        self.slide_to(&slide, level);
    }

    fn slide_to(&self, slide: &Slide, level: f32) {
        self.model.borrow_mut().set_level(slide, level);
        match slide {
            Slide::Volume => self.sound(audio::Cmd::Volume(level)),
            Slide::App(exe) => self.sound(audio::Cmd::Session(exe.clone(), level)),
            Slide::Brightness(monitor) => {
                if let Some(workers) = self.workers.borrow().as_ref() {
                    let _ = workers.brightness.send(power::Cmd::Set(*monitor, level));
                }
            }
        }
        self.invalidate();
    }

    /// Returns `true` when a slider is being dragged and the mouse should be captured.
    pub fn press(&self, point: POINT) -> bool {
        let index = self.hit(point);
        self.pressed.set(index);
        self.focus.set(None);
        let slider = index.and_then(|i| {
            let controls = self.controls.borrow();
            match &controls[i].act {
                Act::Slide(slide) => Some((slide.clone(), controls[i].rect)),
                _ => None,
            }
        });
        let Some((slide, rect)) = slider else {
            return false;
        };
        self.dragging.replace(Some((slide.clone(), rect)));
        self.drag(slide, rect, point);
        true
    }

    pub fn release(&self, point: POINT) -> Option<Command> {
        if self.dragging.replace(None).is_some() {
            self.pressed.set(None);
            return None;
        }
        let pressed = self.pressed.take()?;
        if self.hit(point) != Some(pressed) {
            return None;
        }
        let act = self.controls.borrow().get(pressed)?.act.clone();
        self.act(act)
    }

    pub fn cancel_drag(&self) {
        self.dragging.replace(None);
    }

    pub fn wheel(&self, delta: i16) {
        {
            let mut model = self.model.borrow_mut();
            let max = model.max_scroll();
            model.scroll = (model.scroll - i32::from(delta) * ROW / 120).clamp(0, max);
        }
        self.hover.set(None);
        self.invalidate();
    }

    pub fn key(&self, key: u16, shift: bool) -> Option<Command> {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let typing = self.model.borrow().ask.is_some();
        let (list, drafting) = {
            let model = self.model.borrow();
            let drafting = !model.draft.is_empty() || model.editing.is_some();
            (model.page.is_list(), drafting)
        };
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if list => {
                if drafting {
                    let mut model = self.model.borrow_mut();
                    model.draft.clear();
                    model.editing = None;
                } else {
                    self.hide();
                }
                self.invalidate();
            }
            VK_RETURN if list && drafting => return self.act(Act::Keep),
            VK_SPACE if list && drafting => {}
            VK_ESCAPE => {
                if typing {
                    self.model.borrow_mut().ask = None;
                    self.place();
                } else if self.page() == Page::Main {
                    self.hide();
                } else {
                    self.open(Page::Main);
                }
                self.invalidate();
            }
            VK_TAB => self.step(if shift { -1 } else { 1 }),
            VK_DOWN => self.step(1),
            VK_UP => self.step(-1),
            VK_LEFT => self.nudge(-0.05),
            VK_RIGHT => self.nudge(0.05),
            VK_RETURN if typing => return self.act(Act::Submit),
            VK_RETURN | VK_SPACE if !typing => {
                let act = self
                    .focus
                    .get()
                    .and_then(|i| self.controls.borrow().get(i).map(|c| c.act.clone()));
                return act.and_then(|act| self.act(act));
            }
            _ => {}
        }
        None
    }

    /// Text typed into the password field.
    pub fn character(&self, unit: u16) {
        const BACKSPACE: u16 = 8;
        const PASTE: u16 = 22;
        let list = self.page().is_list();
        if !list && self.model.borrow().ask.is_none() {
            return;
        }
        let pasted = (unit == PASTE)
            .then(|| crate::clipboard::read_text(self.hwnd))
            .flatten();
        if list {
            self.model.borrow_mut().type_into_draft(unit, pasted);
            // Typing takes over from whatever the arrows had picked.
            self.focus.set(None);
            self.invalidate();
            return;
        }
        let mut model = self.model.borrow_mut();
        let Some((_, password)) = model.ask.as_mut() else {
            return;
        };
        if unit == BACKSPACE {
            password.pop();
        } else if let Some(text) = pasted {
            password.extend(text.chars().filter(|c| !c.is_control()));
        } else if let Some(c) = char::from_u32(u32::from(unit)).filter(|c| !c.is_control()) {
            password.push(c);
        }
        // WPA passphrases end at 63 characters.
        if let Some((end, _)) = password.char_indices().nth(63) {
            password.truncate(end);
        }
        drop(model);
        self.invalidate();
    }

    fn step(&self, by: i32) {
        let count = self.controls.borrow().len() as i32;
        if count == 0 {
            return;
        }
        let next = self
            .focus
            .get()
            .map_or(if by > 0 { 0 } else { count - 1 }, |i| {
                (i as i32 + by).rem_euclid(count)
            });
        self.focus.set(Some(next as usize));
        self.invalidate();
    }

    fn nudge(&self, by: f32) {
        let slide =
            self.focus
                .get()
                .and_then(|i| match self.controls.borrow().get(i).map(|c| &c.act) {
                    Some(Act::Slide(slide)) => Some(slide.clone()),
                    _ => None,
                });
        let Some(slide) = slide else { return };
        let level = {
            let model = self.model.borrow();
            match &slide {
                Slide::Volume => model.sound.volume,
                Slide::Brightness(_) => model.screen().map_or(0.0, |s| s.level),
                Slide::App(exe) => model
                    .sound
                    .sessions
                    .iter()
                    .find(|s| s.exe == *exe)
                    .map_or(0.0, |s| s.volume),
            }
        };
        self.slide_to(&slide, (level + by).clamp(0.0, 1.0));
    }

    /// Changes to the lists; the dock saves what comes back.
    fn list_act(&self, act: &Act) -> Option<Command> {
        let mut model = self.model.borrow_mut();
        let changed = match *act {
            Act::Keep => model.keep(),
            Act::Tick(index) => model.todos.toggle(index),
            Act::ClearDone => model.todos.clear_completed() > 0,
            Act::Edit(index) => {
                if let Some(note) = model.notes.entries.get(index).cloned() {
                    (model.draft, model.editing) = (note, Some(index));
                }
                false
            }
            Act::Remove(index) => {
                model.draft.clear();
                model.editing = None;
                if model.page == Page::Todos {
                    model.todos.remove(index)
                } else {
                    model.notes.remove(index)
                }
            }
            _ => false,
        };
        model.scroll = model.scroll.min(model.max_scroll());
        changed.then(|| Command::Lists(model.todos.clone(), model.notes.clone()))
    }

    fn act(&self, act: Act) -> Option<Command> {
        let mut resize = false;
        if self.page().is_list() && !matches!(act, Act::Open(_) | Act::Launch(..)) {
            let command = self.list_act(&act);
            self.focus.set(None);
            self.invalidate();
            return command;
        }
        match act {
            // Handled above.
            Act::Tick(_) | Act::Remove(_) | Act::Edit(_) | Act::ClearDone | Act::Keep => {}
            Act::Open(page) => self.open(page),
            Act::Wifi(on) => {
                self.model.borrow_mut().ask = None;
                self.net(net::Cmd::WifiPower(on));
                if on {
                    self.net(net::Cmd::Scan);
                }
            }
            Act::Bluetooth(on) => {
                self.net(net::Cmd::BluetoothPower(on));
                if on {
                    self.net(net::Cmd::Devices);
                }
            }
            Act::Mute => {
                let muted = !self.model.borrow().sound.muted;
                self.model.borrow_mut().sound.muted = muted;
                self.sound(audio::Cmd::ToggleMute);
            }
            Act::Slide(_) => {}
            Act::Theme => return Some(Command::ToggleTheme),
            Act::Launch(name, target) => {
                self.hide();
                return Some(Command::Launch(name, target));
            }
            Act::Lock => {
                self.hide();
                unsafe {
                    let _ = windows::Win32::System::Shutdown::LockWorkStation();
                }
            }
            Act::Connect(ssid, ask) => {
                if ask {
                    self.model.borrow_mut().ask = Some((ssid, String::new()));
                    resize = true;
                } else {
                    self.net(net::Cmd::Connect(ssid, None));
                }
            }
            Act::Disconnect => self.net(net::Cmd::Disconnect),
            Act::Submit => {
                let ask = self.model.borrow_mut().ask.take_if(|(_, p)| p.len() >= 8);
                if let Some((ssid, password)) = ask {
                    self.net(net::Cmd::Connect(ssid, Some(password)));
                    resize = true;
                }
            }
            Act::Scan => self.net(net::Cmd::Scan),
            Act::Output(id) => {
                self.model.borrow_mut().sound.device = id.clone();
                self.sound(audio::Cmd::Device(id));
            }
            Act::MuteApp(exe, muted) => self.sound(audio::Cmd::SessionMute(exe, muted)),
            Act::Mode(mode) => {
                self.model.borrow_mut().mode = Some(mode);
                if let Some(workers) = self.workers.borrow().as_ref() {
                    let _ = workers.schemes.send(power::Pick::Mode(mode));
                }
            }
            Act::Plan(id) => {
                for plan in &mut self.model.borrow_mut().plans {
                    plan.active = plan.id == id;
                }
                if let Some(workers) = self.workers.borrow().as_ref() {
                    let _ = workers.schemes.send(power::Pick::Plan(id));
                }
            }
        }
        if resize {
            self.place();
        }
        self.invalidate();
        None
    }

    pub fn paint(&self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut ps);
            self.paint_contents(dc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    fn paint_contents(&self, dc: HDC) {
        let model = self.model.borrow();
        let (width, height) = (self.px(WIDTH), self.px(model.height()));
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
        let palette = Palette::current();
        unsafe {
            if let Some(glass) = self.glass.borrow().image() {
                let _ = BitBlt(target, 0, 0, width, height, Some(glass.dc), 0, 0, SRCCOPY);
            } else {
                buffer
                    .pixels()
                    .fill(glass::packed(theme::channels(palette.background)));
            }
        }
        // A new page slides in from the right.
        let (left, opening) = self.remaining();
        let shift = if opening {
            0
        } else {
            (left * self.px(26) as f32).round() as i32
        };
        let controls = draw(
            &model,
            &mut Painter::new(target, self.scale.get(), shift, palette).on(buffer),
            self.hover.get(),
            self.focus.get(),
        );
        self.controls.replace(controls);
        unsafe {
            let _ = BitBlt(dc, 0, 0, width, height, Some(target), 0, 0, SRCCOPY);
        }
    }
}

struct Painter {
    dc: HDC,
    scale: f32,
    shift: i32,
    palette: Palette,
    controls: Vec<Control>,
    hover: Option<usize>,
    focus: Option<usize>,
    fonts: Vec<((i32, i32, bool), HFONT)>,
    /// The pixels behind `dc`, for what GDI cannot draw: liquid glass.
    surface: Option<(*mut u32, i32, i32)>,
}

impl Drop for Painter {
    fn drop(&mut self) {
        for (_, font) in &self.fonts {
            unsafe {
                let _ = DeleteObject((*font).into());
            }
        }
    }
}

const WHITE: COLORREF = COLORREF(0x00ff_ffff);

impl Painter {
    fn new(dc: HDC, scale: f32, shift: i32, palette: Palette) -> Self {
        unsafe {
            SetBkMode(dc, TRANSPARENT);
        }
        Self {
            dc,
            scale,
            shift,
            palette,
            controls: Vec::new(),
            hover: None,
            focus: None,
            fonts: Vec::new(),
            surface: None,
        }
    }

    fn on(mut self, surface: &mut Dib) -> Self {
        let size = (surface.width, surface.height);
        self.surface = Some((surface.pixels().as_mut_ptr(), size.0, size.1));
        self
    }

    /// Something switched on: the accent as a bead of liquid glass where that
    /// finish is chosen, and flat colour otherwise.
    fn accent_fill(&mut self, area: [i32; 4], diameter: i32, lit: bool) {
        let selected = self.palette.selected;
        let surface = self
            .surface
            .filter(|_| glass::liquid() && !self.palette.high);
        let Some((pixels, width, height)) = surface else {
            let edge = if lit { self.palette.accent } else { selected };
            return self.round(area, diameter, selected, edge);
        };
        let r = self.rect(area);
        let bounds = [r.left, r.top, r.right, r.bottom].map(|v| v as f32);
        let radius = (self.px(diameter) as f32 * 0.5)
            .min((r.right - r.left).min(r.bottom - r.top) as f32 * 0.5);
        let mut color = theme::channels(selected);
        if lit {
            color = glass::mix(color, [255; 3], 0.14);
        }
        // Lists are drawn clipped, so keep to what GDI would paint.
        let mut clip = RECT::default();
        let clipped = unsafe {
            let _ = GdiFlush();
            GetClipBox(self.dc, &mut clip) != GDI_REGION_TYPE(0)
        };
        if !clipped {
            clip = r;
        }
        // The surface outlives the painter: both are locals of one paint.
        let pixels = unsafe { std::slice::from_raw_parts_mut(pixels, (width * height) as usize) };
        for y in r.top.max(clip.top).max(0)..r.bottom.min(clip.bottom).min(height) {
            for x in r.left.max(clip.left).max(0)..r.right.min(clip.right).min(width) {
                let point = [x as f32 + 0.5, y as f32 + 0.5];
                let (fill, alpha, d) = glass::bead(point, bounds, radius, color);
                let cover = (0.5 - d).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let pixel = &mut pixels[(y * width + x) as usize];
                    *pixel = crate::dock::over(*pixel, fill, (f32::from(alpha) * cover) as u32);
                }
            }
        }
    }

    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    fn rect(&self, [left, top, right, bottom]: [i32; 4]) -> RECT {
        RECT {
            left: self.px(left) + self.shift,
            top: self.px(top),
            right: self.px(right) + self.shift,
            bottom: self.px(bottom),
        }
    }

    fn round(&self, area: [i32; 4], diameter: i32, fill: COLORREF, edge: COLORREF) {
        theme::round(self.dc, self.rect(area), self.px(diameter), fill, edge, 1);
    }

    /// Registers a clickable area and says whether it should look lit.
    fn spot(&mut self, area: [i32; 4], label: &str, act: Act) -> bool {
        let index = self.controls.len();
        self.controls.push(Control {
            act,
            label: label.to_owned(),
            rect: self.rect(area),
        });
        self.hover == Some(index) || self.focus == Some(index)
    }

    /// The same, drawing the surface under it.
    fn button(&mut self, area: [i32; 4], diameter: i32, on: bool, label: &str, act: Act) {
        let lit = self.spot(area, label, act);
        if on {
            return self.accent_fill(area, diameter, lit);
        }
        let p = &self.palette;
        let fill = if lit { p.selection } else { p.card };
        let edge = if lit { p.accent } else { p.edge };
        self.round(area, diameter, fill, edge);
    }

    fn on_accent(&self) -> COLORREF {
        let [r, g, b] = glass::ink_on(theme::channels(self.palette.selected));
        COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
    }

    fn font(&mut self, size: i32, weight: i32, icons: bool) -> HFONT {
        let key = (size, weight, icons);
        if let Some((_, font)) = self.fonts.iter().find(|(k, _)| *k == key) {
            return *font;
        }
        let height = -self.px(size);
        let font = if icons {
            theme::icon_font(height)
        } else {
            theme::font(height, weight)
        };
        self.fonts.push((key, font));
        font
    }

    fn write(
        &mut self,
        label: &str,
        area: [i32; 4],
        font: HFONT,
        color: COLORREF,
        format: DRAW_TEXT_FORMAT,
    ) {
        let mut text = wide(label);
        text.pop();
        let mut rect = self.rect(area);
        unsafe {
            let previous = SelectObject(self.dc, font.into());
            SetTextColor(self.dc, color);
            crate::theme::draw_text(
                self.dc,
                &mut text,
                &mut rect,
                format | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(self.dc, previous);
        }
    }

    fn text(&mut self, label: &str, area: [i32; 4], size: i32, weight: i32, color: COLORREF) {
        let font = self.font(size, weight, false);
        self.write(label, area, font, color, DT_LEFT);
    }

    fn center(&mut self, label: &str, area: [i32; 4], size: i32, weight: i32, color: COLORREF) {
        let font = self.font(size, weight, false);
        self.write(label, area, font, color, DT_CENTER);
    }

    fn battery(&mut self, area: [i32; 4], battery: power::Battery) {
        crate::dock::battery_chip(
            self.dc,
            self.rect(area),
            self.scale,
            battery.percent,
            battery.charging || battery.plugged,
        );
    }

    fn icon(&mut self, glyph: char, area: [i32; 4], size: i32, color: COLORREF) {
        let font = self.font(size, 400, true);
        self.write(glyph.encode_utf8(&mut [0; 4]), area, font, color, DT_CENTER);
    }

    fn slider(&mut self, area: [i32; 4], level: f32, glyph: char, label: &str, slide: Slide) {
        let lit = self.spot(area, label, Act::Slide(slide));
        let [l, t, r, b] = area;
        let (track, ink, edge, accent) = (
            self.palette.track,
            self.palette.ink,
            self.palette.edge,
            self.palette.accent,
        );
        let knob = b - t;
        self.round(area, knob, track, if lit { accent } else { edge });
        let x = l + ((r - l - knob) as f32 * level.clamp(0.0, 1.0)).round() as i32;
        self.accent_fill([l, t, x + knob, b], knob, false);
        self.round([x + 3, t + 3, x + knob - 3, b - 3], knob, WHITE, WHITE);
        let on_fill = x > l + 8;
        self.icon(
            glyph,
            [l + 4, t, l + 36, b],
            15,
            if on_fill { WHITE } else { ink },
        );
    }

    fn head(&mut self, title: &str, switch: Option<(bool, Act)>) {
        let ink = self.palette.ink;
        self.button(
            [PAD, PAD, PAD + 34, PAD + 34],
            34,
            false,
            "Back",
            Act::Open(Page::Main),
        );
        self.icon(glyph::BACK, [PAD, PAD, PAD + 34, PAD + 34], 14, ink);
        self.text(
            title,
            [PAD + 46, PAD, WIDTH - PAD - 56, PAD + 34],
            16,
            600,
            ink,
        );
        if let Some((on, act)) = switch {
            let area = [WIDTH - PAD - 46, PAD + 5, WIDTH - PAD, PAD + 29];
            self.button(area, 24, on, title, act);
            let knob = if on { area[2] - 21 } else { area[0] + 3 };
            let color = if on { WHITE } else { ink };
            self.round(
                [knob, area[1] + 3, knob + 18, area[1] + 21],
                18,
                color,
                color,
            );
        }
    }

    /// A wide tile: the left part switches, the arrow leads further.
    #[allow(clippy::too_many_arguments)]
    fn wide_tile(
        &mut self,
        area: [i32; 4],
        icon: char,
        title: &str,
        sub: &str,
        on: bool,
        act: Act,
        more: Page,
    ) {
        let [l, t, r, b] = area;
        self.button(area, 34, on, &format!("{title}: {sub}"), act);
        let (ink, muted) = if on {
            let ink = self.on_accent();
            (ink, ink)
        } else {
            (self.palette.ink, self.palette.muted)
        };
        self.icon(icon, [l + 8, t, l + 36, b], 17, ink);
        self.text(title, [l + 42, t + 10, r - 30, t + 30], 13, 600, ink);
        self.text(sub, [l + 42, t + 30, r - 30, t + 48], 11, 400, muted);
        let arrow = [r - 30, t, r, b];
        if self.spot(arrow, &format!("{title}: more"), Act::Open(more)) {
            let (fill, edge) = (self.palette.selection, self.palette.accent);
            self.round([r - 29, t + 16, r - 5, b - 16], 24, fill, edge);
            self.icon(glyph::RIGHT, [r - 29, t, r - 5, b], 11, self.palette.ink);
        } else {
            self.icon(glyph::RIGHT, [r - 29, t, r - 5, b], 11, ink);
        }
    }

    fn small_tile(&mut self, area: [i32; 4], icon: char, label: &str, on: bool, act: Act) {
        let [l, t, r, b] = area;
        self.button(area, 30, on, label, act);
        let (ink, muted) = if on {
            let ink = self.on_accent();
            (ink, ink)
        } else {
            (self.palette.ink, self.palette.muted)
        };
        self.icon(icon, [l, t + 8, r, t + 34], 17, ink);
        self.center(label, [l + 3, b - 25, r - 3, b - 7], 10, 400, muted);
    }

    /// A row that is one of several choices.
    fn choice(&mut self, area: [i32; 4], label: &str, on: bool, act: Act) {
        let [l, t, r, b] = area;
        self.button(area, 24, false, label, act);
        let ink = self.palette.ink;
        self.text(
            label,
            [l + 14, t, r - 36, b],
            13,
            if on { 600 } else { 400 },
            ink,
        );
        if on {
            let accent = self.palette.accent;
            self.icon(glyph::CHECK, [r - 32, t, r - 10, b], 14, accent);
        }
    }

    fn empty(&mut self, area: [i32; 4], icon: char, title: &str, sub: &str) {
        let [l, t, r, b] = area;
        let middle = (t + b) / 2;
        let (ink, muted) = (self.palette.ink, self.palette.muted);
        self.icon(icon, [l, middle - 62, r, middle - 18], 34, muted);
        self.center(title, [l, middle - 10, r, middle + 14], 13, 600, ink);
        self.center(sub, [l, middle + 14, r, middle + 34], 11, 400, muted);
    }

    fn footer(&mut self, height: i32, left: Option<(&str, Act)>, settings: (&str, &'static str)) {
        let top = height - PAD - FOOT;
        let ink = self.palette.ink;
        let mut from = PAD;
        if let Some((label, act)) = left {
            let area = [PAD, top, PAD + 112, top + FOOT];
            self.button(area, 30, false, label, act);
            self.icon(
                glyph::REFRESH,
                [PAD + 6, top, PAD + 34, top + FOOT],
                13,
                ink,
            );
            self.text(label, [PAD + 36, top, PAD + 110, top + FOOT], 12, 600, ink);
            from = PAD + 120;
        }
        let area = [from, top, WIDTH - PAD, top + FOOT];
        self.button(
            area,
            30,
            false,
            settings.0,
            Act::Launch("Windows Settings", settings.1),
        );
        self.center(settings.0, area, 12, 600, ink);
    }

    /// Draws a scrolling list: rows outside it are neither seen nor clickable.
    fn clipped(&mut self, area: [i32; 4], draw: impl FnOnce(&mut Self)) {
        let clip = self.rect(area);
        let first = self.controls.len();
        unsafe {
            let saved = SaveDC(self.dc);
            IntersectClipRect(
                self.dc,
                clip.left - self.shift,
                clip.top,
                clip.right,
                clip.bottom,
            );
            draw(self);
            let _ = RestoreDC(self.dc, saved);
        }
        for control in &mut self.controls[first..] {
            control.rect.top = control.rect.top.max(clip.top);
            control.rect.bottom = control.rect.bottom.min(clip.bottom).max(control.rect.top);
        }
    }
}

fn percent(level: f32) -> String {
    format!("{}%", (level * 100.0).round() as i32)
}

fn mode_name(mode: power::Mode) -> &'static str {
    match mode {
        power::Mode::Efficiency => "Efficiency",
        power::Mode::Balanced => "Balanced",
        power::Mode::Performance => "Performance",
    }
}

fn draw(
    model: &Model,
    p: &mut Painter,
    hover: Option<usize>,
    focus: Option<usize>,
) -> Vec<Control> {
    (p.hover, p.focus) = (hover, focus);
    match model.page {
        Page::Main => main_page(model, p),
        Page::Wifi => wifi_page(model, p),
        Page::Bluetooth => bluetooth_page(model, p),
        Page::Sound => sound_page(model, p),
        Page::Power => power_page(model, p),
        Page::Todos | Page::Notes => list_page(model, p),
    }
    std::mem::take(&mut p.controls)
}

fn list_page(model: &Model, p: &mut Painter) {
    let todos = model.page == Page::Todos;
    let (ink, muted, accent) = (p.palette.ink, p.palette.muted, p.palette.accent);
    let title = if todos { "To-do" } else { "Notes" };
    p.text(
        title,
        [PAD + 6, PAD, WIDTH - PAD - 110, PAD + 34],
        16,
        600,
        ink,
    );
    if todos && model.todos.completed_count() > 0 {
        let area = [WIDTH - PAD - 100, PAD + 2, WIDTH - PAD, PAD + 32];
        p.button(area, 30, false, "Clear done", Act::ClearDone);
        p.center("Clear done", area, 12, 600, ink);
    }

    let area = model.list_rect();
    let [l, t, r, _] = area;
    let count = if todos {
        model.todos.items.len()
    } else {
        model.notes.entries.len()
    };
    if count == 0 {
        let (icon, head, sub) = if todos {
            (glyph::TODO, "All done", "Type below and press Enter")
        } else {
            (glyph::NOTE, "No notes yet", "Type below and press Enter")
        };
        p.empty(area, icon, head, sub);
    }
    p.clipped(area, |p| {
        for i in 0..count {
            let top = t + i as i32 * ITEM - model.scroll;
            let row = [l, top + 2, r, top + ITEM - 2];
            let (text, done) = if todos {
                let item = &model.todos.items[i];
                (item.text.as_str(), item.done)
            } else {
                (model.notes.entries[i].as_str(), false)
            };
            let act = if todos { Act::Tick(i) } else { Act::Edit(i) };
            p.button(row, 24, model.editing == Some(i) && !todos, text, act);
            let ink = if model.editing == Some(i) && !todos {
                WHITE
            } else if done {
                muted
            } else {
                ink
            };
            if todos {
                let tick = [l + 10, top + 12, l + 30, top + 32];
                let (fill, edge) = if done {
                    (accent, accent)
                } else {
                    (p.palette.card, muted)
                };
                p.round(tick, 12, fill, edge);
                if done {
                    p.icon(glyph::CHECK, tick, 11, WHITE);
                }
            } else {
                p.icon(glyph::EDIT, [l + 10, top, l + 30, top + ITEM], 13, ink);
            }
            p.text(text, [l + 40, top, r - 40, top + ITEM], 13, 400, ink);
            let close = [r - 36, top + 8, r - 8, top + 36];
            if p.spot(close, &format!("Delete {text}"), Act::Remove(i)) {
                let fill = p.palette.selection;
                p.round(close, 28, fill, accent);
            }
            p.icon(glyph::CLOSE, close, 10, ink);
        }
    });

    // The field, which always has the keyboard.
    let top = model.height() - PAD - FOOT;
    let field = [PAD, top, WIDTH - PAD - 44, top + FOOT];
    let (card, ink) = (p.palette.card, p.palette.ink);
    p.round(field, 30, card, accent);
    let inside = [PAD + 14, top, WIDTH - PAD - 54, top + FOOT];
    if model.draft.is_empty() {
        let hint = if todos { "Add a to-do" } else { "Write a note" };
        p.text(hint, inside, 12, 400, muted);
    } else {
        // A long line keeps its end, where the typing is, in view.
        let length = model.draft.chars().count();
        let shown: String = if length > 34 {
            std::iter::once('…')
                .chain(model.draft.chars().skip(length - 33))
                .collect()
        } else {
            model.draft.clone()
        };
        p.text(&format!("{shown}|"), inside, 12, 400, ink);
    }
    let add = [WIDTH - PAD - 36, top, WIDTH - PAD, top + FOOT];
    let (icon, label) = if model.editing.is_some() {
        (glyph::CHECK, "Save")
    } else {
        (glyph::ADD, "Add")
    };
    p.button(add, 36, false, label, Act::Keep);
    p.icon(icon, add, 14, ink);
}

fn main_page(model: &Model, p: &mut Painter) {
    let net = &model.net;
    let half = (WIDTH - PAD * 2 - 8) / 2;
    let columns = [(PAD, PAD + half), (PAD + half + 8, WIDTH - PAD)];

    let wifi = net.wifi.unwrap_or(false);
    let name = match net.wifi {
        None if net.online => net.name.as_str(),
        None => "Not available",
        Some(false) => "Off",
        Some(true) if net.wireless && !net.name.is_empty() => net.name.as_str(),
        Some(true) => "Not connected",
    };
    p.wide_tile(
        [columns[0].0, PAD, columns[0].1, PAD + 58],
        glyph::WIFI,
        "Wi-Fi",
        name,
        wifi,
        net.wifi.map_or(Act::Open(Page::Wifi), |on| Act::Wifi(!on)),
        Page::Wifi,
    );

    let bluetooth = net.bluetooth.unwrap_or(false);
    let device = net.devices.iter().find(|d| d.connected);
    let sub = match (net.bluetooth, device) {
        (None, _) => "Not available",
        (Some(false), _) => "Off",
        (_, Some(device)) => device.name.as_str(),
        _ => "On",
    };
    p.wide_tile(
        [columns[1].0, PAD, columns[1].1, PAD + 58],
        glyph::BLUETOOTH,
        "Bluetooth",
        sub,
        bluetooth,
        net.bluetooth
            .map_or(Act::Open(Page::Bluetooth), |on| Act::Bluetooth(!on)),
        Page::Bluetooth,
    );

    let sound = &model.sound;
    let out = sound.devices.iter().find(|d| d.id == sound.device);
    let headphones = out.is_some_and(|d| d.headphones);
    let top = PAD + 66;
    p.wide_tile(
        [columns[0].0, top, columns[0].1, top + 58],
        if headphones {
            glyph::HEADPHONES
        } else {
            glyph::SPEAKER
        },
        "Sound",
        out.map_or("No output", |d| d.name.as_str()),
        !sound.muted && out.is_some(),
        Act::Mute,
        Page::Sound,
    );
    let plan = model
        .mode
        .map(mode_name)
        .or_else(|| {
            model
                .plans
                .iter()
                .find(|x| x.active)
                .map(|x| x.name.as_str())
        })
        .unwrap_or("Plans");
    p.wide_tile(
        [columns[1].0, top, columns[1].1, top + 58],
        glyph::GAUGE,
        "Power",
        plan,
        model.mode == Some(power::Mode::Efficiency),
        Act::Open(Page::Power),
        Page::Power,
    );

    let mut y = PAD + 136;
    if let Some(screen) = model.screen() {
        p.slider(
            [PAD, y, WIDTH - PAD, y + 36],
            screen.level,
            glyph::SUN,
            "Brightness",
            Slide::Brightness(screen.monitor),
        );
        y += 46;
    }
    let muted = sound.muted || sound.volume <= 0.001;
    p.slider(
        [PAD, y, WIDTH - PAD, y + 36],
        if muted { 0.0 } else { sound.volume },
        if muted { glyph::MUTE } else { glyph::SPEAKER },
        "Volume",
        Slide::Volume,
    );
    y += 46;

    let dark = theme::is_dark();
    let tiles = [
        (glyph::MOON, "Dark mode", dark, Act::Theme),
        (
            glyph::NIGHT,
            "Night light",
            false,
            Act::Launch("Night light", "ms-settings:nightlight"),
        ),
        (
            glyph::CROP,
            "Screenshot",
            false,
            Act::Launch("Screenshot", "ms-screenclip:"),
        ),
        (
            glyph::BELL,
            "Focus",
            false,
            Act::Launch("Focus", "ms-settings:quiethours"),
        ),
        (
            glyph::HOTSPOT,
            "Hotspot",
            false,
            Act::Launch("Mobile hotspot", "ms-settings:network-mobilehotspot"),
        ),
        (
            glyph::AIRPLANE,
            "Airplane",
            false,
            Act::Launch("Airplane mode", "ms-settings:network-airplanemode"),
        ),
        (
            glyph::CAST,
            "Cast",
            false,
            Act::Launch("Cast", "ms-settings-connectabledevices:devicediscovery"),
        ),
        (
            glyph::ACCESS,
            "Access",
            false,
            Act::Launch("Accessibility", "ms-settings:easeofaccess"),
        ),
    ];
    let w = (WIDTH - PAD * 2 - 24) / 4;
    for (i, (icon, label, on, act)) in tiles.into_iter().enumerate() {
        let x = PAD + (i as i32 % 4) * (w + 8);
        let top = y + (i as i32 / 4) * 70;
        p.small_tile([x, top, x + w, top + 62], icon, label, on, act);
    }

    let top = model.height() - PAD - FOOT;
    let (ink, muted_ink) = (p.palette.ink, p.palette.muted);
    if let Some(battery) = model.battery {
        p.battery([PAD, top, PAD + 44, top + FOOT], battery);
        let state = if battery.charging {
            "Charging".to_owned()
        } else if battery.plugged {
            "Plugged in".to_owned()
        } else {
            battery.minutes.map_or_else(
                || "On battery".to_owned(),
                |m| format!("{}h {:02}m left", m / 60, m % 60),
            )
        };
        p.text(
            &state,
            [PAD + 52, top, WIDTH - PAD - 168, top + FOOT],
            12,
            400,
            muted_ink,
        );
    }
    let footer = [
        (glyph::TODO, "To-do", Act::Open(Page::Todos)),
        (glyph::NOTE, "Notes", Act::Open(Page::Notes)),
        (glyph::LOCK, "Lock", Act::Lock),
        (
            glyph::SETTINGS,
            "Settings",
            Act::Launch("Windows Settings", "ms-settings:"),
        ),
    ];
    for (i, (icon, label, act)) in footer.into_iter().enumerate() {
        let x = WIDTH - PAD - 36 - (3 - i as i32) * 42;
        p.button([x, top, x + 36, top + FOOT], 36, false, label, act);
        p.icon(icon, [x, top, x + 36, top + FOOT], 15, ink);
    }
}

fn wifi_page(model: &Model, p: &mut Painter) {
    let net = &model.net;
    let on = net.wifi.unwrap_or(false);
    p.head("Wi-Fi", net.wifi.map(|on| (on, Act::Wifi(!on))));
    let area = model.list_rect();
    let [l, t, r, _] = area;
    if net.wifi.is_none() {
        p.empty(
            area,
            glyph::WIFI,
            "No Wi-Fi adapter",
            "This PC has no wireless radio",
        );
    } else if !on {
        p.empty(
            area,
            glyph::WIFI,
            "Wi-Fi is off",
            "Turn it on to see networks",
        );
    } else if net.blocked {
        p.empty(
            area,
            glyph::WIFI,
            "Windows hides the network list",
            "Allow location access for desktop apps",
        );
        let button = [l + 80, area[3] - 44, r - 80, area[3] - 8];
        p.button(
            button,
            30,
            false,
            "Location settings",
            Act::Launch("Location", "ms-settings:privacy-location"),
        );
        let ink = p.palette.ink;
        p.center("Location settings", button, 12, 600, ink);
    } else if net.networks.is_empty() {
        p.empty(area, glyph::WIFI, "Looking for networks…", "");
    } else {
        p.clipped(area, |p| {
            let (ink, muted, accent, warn) = (
                p.palette.ink,
                p.palette.muted,
                p.palette.accent,
                p.palette.warning,
            );
            let mut y = t - model.scroll;
            for network in &net.networks {
                let act = if network.connected {
                    Act::Disconnect
                } else {
                    Act::Connect(network.ssid.clone(), network.secure && !network.known)
                };
                p.button([l, y + 2, r, y + ROW - 2], 26, false, &network.ssid, act);
                let icon_ink = if network.connected { accent } else { ink };
                p.icon(glyph::WIFI, [l + 8, y, l + 36, y + ROW], 16, icon_ink);
                let status = if network.connected {
                    Some(("Connected · click to disconnect", muted))
                } else if net.failed.as_deref() == Some(network.ssid.as_str()) {
                    Some(("Could not connect", warn))
                } else if network.known {
                    Some(("Saved", muted))
                } else {
                    None
                };
                if let Some((status, color)) = status {
                    p.text(&network.ssid, [l + 44, y + 6, r - 36, y + 27], 13, 600, ink);
                    p.text(status, [l + 44, y + 27, r - 36, y + 44], 11, 400, color);
                } else {
                    p.text(&network.ssid, [l + 44, y, r - 36, y + ROW], 13, 400, ink);
                }
                if network.secure {
                    p.icon(glyph::LOCK, [r - 32, y, r - 10, y + ROW], 11, muted);
                }
                y += ROW;
                if let Some((_, password)) = model.ask.as_ref().filter(|a| a.0 == network.ssid) {
                    let field = [l, y + 4, r - 92, y + 42];
                    let (control, edge) = (p.palette.control, p.palette.accent);
                    p.round(field, 22, control, edge);
                    let inner = [l + 14, y + 4, r - 104, y + 42];
                    if password.is_empty() {
                        p.text("Type the password", inner, 12, 400, muted);
                    } else {
                        let dots = "•".repeat(password.chars().count().min(26));
                        p.text(&dots, inner, 16, 400, ink);
                    }
                    let join = [r - 84, y + 4, r, y + 42];
                    let ready = password.len() >= 8;
                    p.button(join, 24, ready, "Connect", Act::Submit);
                    p.center("Connect", join, 12, 600, if ready { WHITE } else { muted });
                    y += 46;
                }
            }
        });
    }
    p.footer(
        model.height(),
        on.then_some((
            if net.scanning {
                "Searching…"
            } else {
                "Refresh"
            },
            Act::Scan,
        )),
        ("Network settings", "ms-settings:network-wifi"),
    );
}

fn bluetooth_page(model: &Model, p: &mut Painter) {
    let net = &model.net;
    let on = net.bluetooth.unwrap_or(false);
    p.head(
        "Bluetooth",
        net.bluetooth.map(|on| (on, Act::Bluetooth(!on))),
    );
    let area = model.list_rect();
    let [l, t, r, _] = area;
    if net.bluetooth.is_none() {
        p.empty(
            area,
            glyph::BLUETOOTH,
            "No Bluetooth adapter",
            "This PC has no Bluetooth radio",
        );
    } else if !on {
        p.empty(
            area,
            glyph::BLUETOOTH,
            "Bluetooth is off",
            "Turn it on to see your devices",
        );
    } else if net.devices.is_empty() {
        p.empty(
            area,
            glyph::BLUETOOTH,
            "No paired devices",
            "Pair one in Bluetooth settings",
        );
    } else {
        p.clipped(area, |p| {
            let (ink, muted, accent) = (p.palette.ink, p.palette.muted, p.palette.accent);
            let (card, edge) = (p.palette.card, p.palette.edge);
            let mut y = t - model.scroll;
            for device in &net.devices {
                p.round([l, y + 2, r, y + ROW - 2], 26, card, edge);
                let icon_ink = if device.connected { accent } else { muted };
                p.icon(glyph::BLUETOOTH, [l + 8, y, l + 36, y + ROW], 16, icon_ink);
                p.text(&device.name, [l + 44, y + 6, r - 56, y + 27], 13, 600, ink);
                let status = if device.connected {
                    "Connected"
                } else {
                    "Paired"
                };
                p.text(status, [l + 44, y + 27, r - 56, y + 44], 11, 400, muted);
                if let Some(battery) = device.battery {
                    p.text(
                        &format!("{battery}%"),
                        [r - 48, y, r - 8, y + ROW],
                        12,
                        600,
                        muted,
                    );
                }
                y += ROW;
            }
        });
    }
    p.footer(
        model.height(),
        None,
        ("Pair or manage devices", "ms-settings:bluetooth"),
    );
}

fn sound_page(model: &Model, p: &mut Painter) {
    p.head("Sound", None);
    let area = model.list_rect();
    let [l, t, r, _] = area;
    let sound = &model.sound;
    p.clipped(area, |p| {
        let (ink, muted) = (p.palette.ink, p.palette.muted);
        let mut y = t - model.scroll;
        p.text("Play through", [l + 4, y, r, y + 26], 12, 600, muted);
        y += 28;
        for device in &sound.devices {
            p.choice(
                [l, y + 2, r, y + 42],
                &device.name,
                device.id == sound.device,
                Act::Output(device.id.clone()),
            );
            y += 44;
        }
        y += 12;
        p.text("Apps", [l + 4, y, r, y + 26], 12, 600, muted);
        y += 28;
        if sound.sessions.is_empty() {
            p.text("Nothing is playing", [l + 4, y, r, y + 40], 12, 400, muted);
        }
        for session in &sound.sessions {
            let name = if session.exe.is_empty() {
                "System sounds".to_owned()
            } else {
                std::path::Path::new(&session.exe)
                    .file_stem()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
            };
            let mute = [l, y + 14, l + 34, y + 48];
            p.button(
                mute,
                34,
                false,
                &format!("Mute {name}"),
                Act::MuteApp(session.exe.clone(), !session.muted),
            );
            let icon = if session.muted {
                glyph::MUTE
            } else {
                glyph::SPEAKER
            };
            p.icon(icon, mute, 14, ink);
            p.text(&name, [l + 44, y + 4, r - 56, y + 24], 12, 600, ink);
            let level = if session.muted {
                "Muted".to_owned()
            } else {
                percent(session.volume)
            };
            p.text(&level, [r - 44, y + 4, r, y + 24], 11, 400, muted);
            p.slider(
                [l + 44, y + 28, r, y + 48],
                if session.muted { 0.0 } else { session.volume },
                ' ',
                &name,
                Slide::App(session.exe.clone()),
            );
            y += 56;
        }
    });
    p.footer(
        model.height(),
        None,
        ("Sound settings", "ms-settings:sound"),
    );
}

fn power_page(model: &Model, p: &mut Painter) {
    p.head("Power", None);
    let (ink, muted) = (p.palette.ink, p.palette.muted);
    let (card, edge) = (p.palette.card, p.palette.edge);
    let (l, r) = (PAD, WIDTH - PAD);
    let mut y = LIST_TOP;
    if let Some(battery) = model.battery {
        p.round([l, y, r, y + 64], 32, card, edge);
        p.battery([l + 12, y + 10, l + 56, y + 54], battery);
        p.text(
            &format!("{}%", battery.percent),
            [l + 68, y + 10, r - 10, y + 36],
            17,
            600,
            ink,
        );
        let status = if battery.charging {
            "Charging".to_owned()
        } else if battery.plugged {
            "Plugged in".to_owned()
        } else {
            battery.minutes.map_or_else(
                || "On battery".to_owned(),
                |m| format!("{}h {:02}m left", m / 60, m % 60),
            )
        };
        p.text(&status, [l + 68, y + 36, r - 10, y + 54], 12, 400, muted);
        y += 76;
    }
    if let Some(mode) = model.mode {
        p.text("Mode", [l + 4, y, r, y + 26], 12, 600, muted);
        y += 28;
        let w = (r - l - 12) / 3;
        for (i, choice) in [
            power::Mode::Efficiency,
            power::Mode::Balanced,
            power::Mode::Performance,
        ]
        .into_iter()
        .enumerate()
        {
            let x = l + i as i32 * (w + 6);
            let area = [x, y, x + w, y + 40];
            let on = choice == mode;
            p.button(area, 26, on, mode_name(choice), Act::Mode(choice));
            p.center(
                mode_name(choice),
                area,
                11,
                600,
                if on { WHITE } else { ink },
            );
        }
        y += 52;
    }
    p.text("Plan", [l + 4, y, r, y + 26], 12, 600, muted);
    y += 28;
    for plan in model.plans.iter().take(5) {
        p.choice(
            [l, y + 2, r, y + 42],
            &plan.name,
            plan.active,
            Act::Plan(plan.id),
        );
        y += 44;
    }
    p.footer(
        model.height(),
        None,
        ("Power settings", "ms-settings:powersleep"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Model {
        let network = |ssid: &str, secure, known, connected| net::Wifi {
            ssid: ssid.into(),
            signal: 70,
            secure,
            known,
            connected,
            profile: ssid.into(),
        };
        let device = |id: &str, name: &str, headphones| audio::Device {
            id: id.into(),
            name: name.into(),
            headphones,
        };
        Model {
            net: Net {
                online: true,
                name: "glassdrift".into(),
                wireless: true,
                wifi: Some(true),
                bluetooth: Some(true),
                networks: vec![
                    network("glassdrift", true, true, true),
                    network("Guest", true, false, false),
                    network("Studio", false, false, false),
                ],
                devices: vec![net::Bluetooth {
                    name: "glassdrift buds".into(),
                    connected: true,
                    battery: Some(64),
                }],
                ..Default::default()
            },
            sound: audio::Sound {
                volume: 0.45,
                muted: false,
                device: "a".into(),
                devices: vec![device("a", "Speakers", false), device("b", "Headset", true)],
                sessions: vec![audio::Session {
                    exe: r"C:\player.exe".into(),
                    volume: 0.4,
                    muted: false,
                    playing: true,
                }],
            },
            battery: Some(power::Battery {
                percent: 83,
                charging: false,
                plugged: false,
                saver: false,
                minutes: Some(266),
            }),
            mode: Some(power::Mode::Balanced),
            plans: vec![power::Plan {
                id: 1,
                name: "Balanced".into(),
                active: true,
            }],
            screens: vec![power::Screen {
                monitor: 1,
                level: 0.8,
            }],
            monitor: 1,
            todos: {
                let mut todos = TodoList::default();
                todos.add("Polish the glass theme");
                todos.add("Write the release notes");
                todos.add("Try the new shortcuts");
                todos.toggle(1);
                todos
            },
            notes: {
                let mut notes = NotesState::default();
                notes.add("glassdrift: softer shadows");
                notes.add("Try a teal accent next");
                notes
            },
            ..Default::default()
        }
    }

    fn render(model: &Model, preview: Option<&std::path::Path>) -> Vec<Control> {
        let (width, height) = (WIDTH, model.height());
        let mut dib = Dib::new(width, height).unwrap();
        let palette = Palette::current();
        dib.pixels()
            .fill(glass::packed(theme::channels(palette.background)));
        let controls = draw(
            model,
            &mut Painter::new(dib.dc, 1.0, 0, palette),
            None,
            None,
        );
        if let Some(path) = preview {
            unsafe {
                let _ = GdiFlush();
            }
            let rgb: Vec<u8> = dib.pixels().iter().flat_map(|p| glass::rgb(*p)).collect();
            let file = std::fs::File::create(path).unwrap();
            let mut encoder = png::Encoder::new(file, width as u32, height as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgb)
                .unwrap();
        }
        controls
    }

    /// A page on its glass, standing at the foot of a wallpaper.
    fn picture(model: &Model, path: &std::path::Path) {
        let (size, canvas) = ([WIDTH, model.height()], [460, 620]);
        let origin = [(canvas[0] - size[0]) / 2, canvas[1] - size[1] - 30];
        let mut dib = Dib::new(size[0], size[1]).unwrap();
        glass::stage::glass(&mut dib, origin, canvas, RADIUS as f32);
        let mut painter = Painter::new(dib.dc, 1.0, 0, Palette::current()).on(&mut dib);
        draw(model, &mut painter, None, None);
        drop(painter);
        unsafe {
            let _ = GdiFlush();
        }
        glass::stage::save(path, dib.pixels(), size, origin, canvas, RADIUS as f32);
    }

    #[test]
    #[ignore = "renders README frames from synthetic data; run with --test-threads=1"]
    fn render_readme_frames() {
        theme::register_fonts();
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        theme::set_accent("#f472b6");
        theme::configure(
            crate::settings::Appearance::Dark,
            crate::settings::GlassFinish::Liquid,
        );
        let pages = [
            Page::Main,
            Page::Wifi,
            Page::Bluetooth,
            Page::Sound,
            Page::Power,
            Page::Todos,
            Page::Notes,
        ];
        for (i, page) in pages.into_iter().enumerate() {
            let mut model = sample();
            model.page = page;
            picture(&model, &folder.join(format!("readme-quick-{i}.png")));
        }
        let mut model = sample();
        model.page = Page::Todos;
        for (i, step) in ["", "Ship", "Ship v0.3", "add", "tick", "note"]
            .into_iter()
            .enumerate()
        {
            match step {
                "add" => assert!(model.keep()),
                "tick" => assert!(model.todos.toggle(0)),
                "note" => model.page = Page::Notes,
                typed => model.draft = typed.to_owned(),
            }
            picture(&model, &folder.join(format!("readme-list-{i}.png")));
        }
    }

    #[test]
    fn every_page_keeps_its_controls_inside_the_panel() {
        theme::register_fonts();
        let folder = std::env::var_os("GLASSDRIFT_PREVIEWS").map(std::path::PathBuf::from);
        for page in [
            Page::Main,
            Page::Wifi,
            Page::Bluetooth,
            Page::Sound,
            Page::Power,
            Page::Todos,
            Page::Notes,
        ] {
            let mut model = sample();
            model.page = page;
            if page == Page::Wifi {
                model.ask = Some(("Guest".into(), "secret123".into()));
            }
            let preview = folder
                .as_ref()
                .map(|f| f.join(format!("quick-{page:?}.png")));
            let controls = render(&model, preview.as_deref());
            assert!(!controls.is_empty());
            for control in controls {
                let r = control.rect;
                assert!(
                    r.left >= 0 && r.right <= WIDTH && r.top >= 0 && r.bottom <= model.height(),
                    "{page:?}: {} is outside",
                    control.label
                );
            }
        }
    }

    #[test]
    fn brightness_slider_only_for_the_screen_the_panel_is_on() {
        let mut model = sample();
        let with = model.height();
        model.monitor = 2;
        assert!(model.screen().is_none());
        assert_eq!(model.height(), with - 46);
    }

    #[test]
    fn typing_adds_to_dos_and_replaces_the_note_being_edited() {
        let mut model = sample();
        model.page = Page::Todos;
        for unit in " Call mum".encode_utf16() {
            model.type_into_draft(unit, None);
        }
        assert!(model.keep());
        assert_eq!(model.todos.items.last().unwrap().text, "Call mum");
        assert!(model.draft.is_empty() && !model.keep());

        model.page = Page::Notes;
        model.editing = Some(0);
        model.type_into_draft(22, Some("New\r\ncode".into()));
        assert!(model.keep());
        assert_eq!(model.notes.entries[0], "New code");
        assert_eq!(model.notes.entries.len(), 2);
    }

    #[test]
    fn long_network_lists_scroll_instead_of_growing() {
        let mut model = sample();
        model.page = Page::Wifi;
        let height = model.height();
        model.net.networks = vec![net::Wifi::default(); 20];
        assert_eq!(model.height(), height);
        assert!(model.max_scroll() > 0);
    }
}
