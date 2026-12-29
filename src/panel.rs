use crate::{
    apps::{App, OpenWindow},
    dock::{Dib, Layout},
    glass::{self, LiveGlass, Material},
    icons::{self, Icon},
    theme, wide,
    widget_icons::Icon as WidgetIcon,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::SetWindowSubclass;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

pub const QUERY: usize = 101;
pub const RESULTS: usize = 102;
pub const DRAG_FRAME: usize = 1;
/// Posted by the icon thread when Quick Access row icons finish loading.
pub const ICONS: u32 = WM_APP + 59;
const MAX_CACHED_ICONS: usize = 256;
const WIDTH: f32 = 600.0;
/// Height with results; before anything is typed only the bar shows.
const HEIGHT: f32 = 418.0;
const BAR: f32 = 68.0;
/// The search field's right edge and the round buttons after it.
const FIELD_RIGHT: f32 = 408.0;
const BUTTON: f32 = 38.0;

/// The ways to browse without typing: what each puts in the search field, and its icon.
pub const BROWSE: [(&str, WidgetIcon); 4] = [
    ("apps: ", WidgetIcon::Grid),
    ("files: ", WidgetIcon::FolderClock),
    ("windows: ", WidgetIcon::AppWindow),
    ("clips: ", WidgetIcon::ListChecks),
];

/// The left edge of a browse button, in logical pixels.
fn button_left(index: usize) -> f32 {
    420.0 + 44.0 * index as f32
}

#[derive(Clone)]
pub enum Row {
    App { app: App, category: &'static str },
    Window { window: OpenWindow, name: String },
    Clipboard { text: String },
    Calculation { expression: String, value: String },
}

impl Row {
    pub fn app(&self) -> Option<&App> {
        match self {
            Self::App { app, .. } => Some(app),
            Self::Window { .. } => None,
            Self::Clipboard { .. } => None,
            Self::Calculation { .. } => None,
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::App { app, .. } => &app.name,
            Self::Window { window, .. } => &window.title,
            Self::Clipboard { text } => text.lines().next().unwrap_or(text),
            Self::Calculation { value, .. } => value,
        }
    }

    fn category(&self) -> &str {
        match self {
            Self::App { category, .. } => category,
            Self::Window { name, .. } => name,
            Self::Clipboard { .. } => "Clipboard",
            Self::Calculation { expression, .. } => expression,
        }
    }

    fn same_item(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::App { app: left, .. }, Self::App { app: right, .. }) => {
                left.key() == right.key()
            }
            (Self::Window { window: left, .. }, Self::Window { window: right, .. }) => {
                left.handle == right.handle && left.pid == right.pid
            }
            (Self::Clipboard { text: left }, Self::Clipboard { text: right }) => left == right,
            (
                Self::Calculation {
                    expression: le,
                    value: lv,
                },
                Self::Calculation {
                    expression: re,
                    value: rv,
                },
            ) => le == re && lv == rv,
            _ => false,
        }
    }

    fn file_directory(&self) -> Option<&str> {
        let app = self.app()?;
        if !matches!(self.category(), "File" | "Recent document") && !app.is_document() {
            return None;
        }
        std::path::Path::new(app.location()?).parent()?.to_str()
    }
}

type LoadedIcons = Arc<Mutex<Vec<(String, i32, Option<Icon>)>>>;

pub struct Panel {
    pub hwnd: HWND,
    pub edit: HWND,
    pub list: HWND,
    pub prior: Cell<HWND>,
    pub open: Cell<bool>,
    pub menu_open: Cell<bool>,
    rows: RefCell<Vec<Row>>,
    icons: RefCell<HashMap<String, Option<Icon>>>,
    loaded_icons: LoadedIcons,
    wanted_icons: RefCell<Option<mpsc::Sender<(String, App, i32)>>>,
    icon_size: Cell<i32>,
    material: Cell<Material>,
    glass: RefCell<LiveGlass>,
    chrome_buffer: RefCell<Option<Dib>>,
    results_buffer: RefCell<Option<Dib>>,
    current_clip: Cell<[i32; 4]>,
    font: RefCell<Fonts>,
    palette: RefCell<Palette>,
    geometry: Cell<Geometry>,
    floating: Cell<Option<[i32; 2]>>,
    /// Set for a keyboard opening: the pointer, naming the screen to centre on.
    centered: Cell<Option<POINT>>,
    drag: Cell<Option<Drag>>,
    animation: Cell<Animation>,
    region: Cell<Option<[i32; 4]>>,
    opacity: Cell<u8>,
    applied_alpha: Cell<Option<u8>>,
    status: RefCell<String>,
    edit_glass: Cell<HBRUSH>,
    refreshing: Cell<bool>,
    idle: Cell<crate::perf::BufferIdleTracker>,
}

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: f32,
    anchor: POINT,
    monitor: RECT,
}

impl Geometry {
    fn bounds(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.width,
            bottom: self.y + self.height,
        }
    }
}

fn backdrop_buffer(slot: &mut Option<Dib>, width: i32, height: i32) -> Option<&mut Dib> {
    if width <= 0 || height <= 0 {
        return None;
    }
    if slot
        .as_ref()
        .is_none_or(|dib| dib.width != width || dib.height != height)
    {
        *slot = Dib::new(width, height).ok();
    }
    slot.as_mut()
}

pub(crate) fn paint_buffered(hwnd: HWND, buffer: &RefCell<Option<Dib>>, draw: impl FnOnce(HDC)) {
    let mut paint = PAINTSTRUCT::default();
    let mut rect = RECT::default();
    unsafe {
        let dc = BeginPaint(hwnd, &mut paint);
        let _ = GetClientRect(hwnd, &mut rect);
        let mut buffer = buffer.borrow_mut();
        if let Some(frame) = backdrop_buffer(&mut buffer, rect.right, rect.bottom) {
            draw(frame.dc);
            let _ = BitBlt(
                dc,
                0,
                0,
                rect.right,
                rect.bottom,
                Some(frame.dc),
                0,
                0,
                SRCCOPY,
            );
        } else {
            draw(dc);
        }
        let _ = EndPaint(hwnd, &paint);
    }
}

#[derive(Clone, Copy)]
struct Drag {
    pointer: POINT,
    origin: [i32; 2],
    moved: bool,
}

#[derive(Clone, Copy, Default)]
struct Animation {
    progress: f32,
    previous: Option<Instant>,
}

impl Panel {
    pub fn new(
        hwnd: HWND,
        instance: HINSTANCE,
        subclass: windows::Win32::UI::Shell::SUBCLASSPROC,
    ) -> Result<Self> {
        // These standard controls are parented to the panel on the UI thread.
        unsafe {
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                WC_EDITW,
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(QUERY as *mut _)),
                Some(instance),
                None,
            )?;
            let list = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                WC_LISTBOXW,
                w!("Search results"),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | WINDOW_STYLE(
                        (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT)
                            as u32,
                    ),
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(RESULTS as *mut _)),
                Some(instance),
                None,
            )?;
            for control in [edit, list] {
                if !SetWindowSubclass(control, subclass, 1, 0).as_bool() {
                    return Err(windows::core::Error::from_win32());
                }
            }
            SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(512)), None);
            theme::style_edit(edit, w!("Search apps and files"));
            Ok(Self {
                hwnd,
                edit,
                list,
                prior: Cell::new(HWND::default()),
                open: Cell::new(false),
                menu_open: Cell::new(false),
                rows: RefCell::new(Vec::new()),
                icons: RefCell::new(HashMap::new()),
                loaded_icons: Arc::new(Mutex::new(Vec::new())),
                wanted_icons: RefCell::new(None),
                icon_size: Cell::new(icon_size(1.0)),
                font: RefCell::new(Fonts::new(1.0)),
                palette: RefCell::new(Palette::new(false)),
                geometry: Cell::new(Geometry {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    scale: 1.0,
                    anchor: POINT::default(),
                    monitor: RECT::default(),
                }),
                floating: Cell::new(None),
                centered: Cell::new(None),
                drag: Cell::new(None),
                animation: Cell::new(Animation::default()),
                region: Cell::new(None),
                opacity: Cell::new(245),
                applied_alpha: Cell::new(None),
                material: Cell::new(Material {
                    scale: 1.0,
                    contrast: false,
                    opacity: 84,
                    tint: 65,
                }),
                glass: RefCell::new(LiveGlass::new()),
                chrome_buffer: RefCell::new(None),
                results_buffer: RefCell::new(None),
                current_clip: Cell::new([0; 4]),
                status: RefCell::new(String::new()),
                edit_glass: Cell::new(HBRUSH::default()),
                refreshing: Cell::new(false),
                idle: Cell::new(crate::perf::BufferIdleTracker::new()),
            })
        }
    }

    /// Spotlight-style placement in the middle of the screen under `pointer`;
    /// `None` returns to the dock's search button or the dragged position.
    pub fn set_centered(&self, pointer: Option<POINT>) {
        self.centered.set(pointer);
    }

    pub fn drag_header(&self, point: POINT) -> bool {
        self.open.get()
            && (0..(BAR * self.geometry.get().scale) as i32).contains(&point.y)
            && self.button_at(point).is_none()
    }

    /// The browse button under a client point.
    pub fn button_at(&self, point: POINT) -> Option<usize> {
        let scale = self.geometry.get().scale.max(0.01);
        let (x, y) = (point.x as f32 / scale, point.y as f32 / scale);
        let top = (BAR - BUTTON) / 2.0;
        (0..BROWSE.len()).find(|&index| {
            let left = button_left(index);
            (left..left + BUTTON).contains(&x) && (top..top + BUTTON).contains(&y)
        })
    }

    pub fn begin_drag(&self, pointer: POINT) {
        let geometry = self.geometry.get();
        self.drag.set(Some(Drag {
            pointer,
            origin: [geometry.x, geometry.y],
            moved: false,
        }));
        if self.animation.get().progress < 1.0 {
            self.animation.set(Animation {
                progress: 1.0,
                previous: None,
            });
            self.apply_frame();
        }
    }

    pub fn drag_to(&self, pointer: POINT) {
        let Some(mut drag) = self.drag.get() else {
            return;
        };
        let dx = pointer.x - drag.pointer.x;
        let dy = pointer.y - drag.pointer.y;
        if !drag.moved && dx.abs().max(dy.abs()) < 3 {
            return;
        }
        let mut geometry = self.geometry.get();
        let monitor = unsafe { MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut x = drag.origin[0] + dx;
        let mut y = drag.origin[1] + dy;
        if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
            let work = info.rcWork;
            x = x.clamp(work.left, (work.right - geometry.width).max(work.left));
            y = y.clamp(work.top, (work.bottom - geometry.height).max(work.top));
            geometry.monitor = info.rcMonitor;
        }
        if (x, y) == (geometry.x, geometry.y) {
            return;
        }
        if !drag.moved {
            if !self.material.get().contrast {
                self.glass.borrow_mut().begin_drag(geometry.bounds());
                unsafe {
                    SetTimer(Some(self.hwnd), DRAG_FRAME, glass::DRAG_INTERVAL_MS, None);
                }
            }
            drag.moved = true;
            self.drag.set(Some(drag));
        }
        // Move the composed surface as a unit, including the native edit and list.
        geometry.x = x;
        geometry.y = y;
        self.geometry.set(geometry);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOSENDCHANGING,
            );
        }
        if self.glass.borrow().drag_ready() {
            self.draw_drag_frame();
        }
    }

    /// Ends a drag; true when the panel was actually moved.
    pub fn finish_drag(&self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.stop_drag_frames();
        if drag.moved {
            let geometry = self.geometry.get();
            self.floating.set(Some([geometry.x, geometry.y]));
            self.centered.set(None);
        }
        drag.moved
    }

    fn stop_drag_frames(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), DRAG_FRAME);
        }
        self.glass.borrow_mut().end_drag();
    }

    pub fn draw_drag_frame(&self) {
        if !self.drag.get().is_some_and(|drag| drag.moved) {
            return;
        }
        let geometry = self.geometry.get();
        let material = self.material.get();
        let had_image = self.glass.borrow().has_image();
        let changed = self.glass.borrow_mut().capture(
            self.hwnd,
            geometry.bounds(),
            material.contrast,
            geometry.scale,
            if geometry.height <= (BAR * geometry.scale).ceil() as i32 {
                BAR / 2.0
            } else {
                24.0
            },
            None,
        );
        let has_image = self.glass.borrow().has_image();
        if had_image != has_image {
            self.apply_frame();
        }
        if changed {
            self.repaint_glass(true);
        }
    }

    pub fn position(&self, layout: Layout, dock_work: RECT, mut material: Material) {
        if self.drag.get().is_some() {
            return;
        }
        let centered = self.centered.get();
        let floating = self.floating.get().filter(|_| centered.is_none());
        let current = self.geometry.get();
        let anchored_open = self.open.get() && floating.is_none() && centered.is_none();
        let search = if anchored_open {
            current.anchor
        } else {
            layout.search_anchor()
        };
        let reference =
            centered.unwrap_or_else(|| floating.map_or(search, |[x, y]| POINT { x, y }));
        // A dragged or centred panel belongs to the screen it is on, not the dock's.
        let free = floating.is_some() || centered.is_some();
        let monitor = unsafe { MonitorFromPoint(reference, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut display_scale = layout.dpi_scale;
        let has_monitor = unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() };
        let work = if free && has_monitor {
            let (mut x, mut y) = (96, 96);
            if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() } {
                display_scale = x as f32 / 96.0;
            }
            info.rcWork
        } else {
            dock_work
        };
        let scale = display_scale.min((work.bottom - work.top).max(1) as f32 / (HEIGHT + 86.0));
        let px = |value: f32| (scale * value).round() as i32;
        let width = px(WIDTH).min(work.right - work.left);
        // The bar keeps its place when the results open below it.
        let expanded = !self.query().trim().is_empty();
        let full_height = px(HEIGHT);
        let height = if expanded { full_height } else { px(BAR) };
        let middle = centered.map(|_| {
            [
                work.left + (work.right - work.left - width) / 2,
                // A little above the middle, where the eyes are.
                work.top + (work.bottom - work.top - full_height) * 35 / 100,
            ]
        });
        let [x, y] = middle.or(floating).unwrap_or(if anchored_open {
            [current.x, current.y]
        } else {
            [
                search.x - (width as f32 * 0.68) as i32,
                layout.origin.y - height - px(6.0),
            ]
        });
        let x = x.clamp(work.left, work.right - width);
        let y = y.clamp(work.top, work.bottom - height);
        let anchor = if free {
            POINT {
                x: x + width / 2,
                y: y + height,
            }
        } else {
            search
        };
        let next = Geometry {
            x,
            y,
            width,
            height,
            scale,
            anchor,
            monitor: if has_monitor { info.rcMonitor } else { work },
        };
        let contrast = material.contrast;
        material.scale = scale;
        if current == next
            && self.material.get() == material
            && (!self.open.get() || contrast || self.glass.borrow().has_image())
        {
            return;
        }
        let previous = self.geometry.replace(next);
        self.material.set(material);
        self.opacity.set(if contrast {
            255
        } else {
            209 + (u16::from(material.opacity) * 46 / 100) as u8
        });
        if previous.scale != scale {
            self.font.replace(Fonts::new(scale));
        }
        let next_icon_size = icon_size(scale);
        let icon_size_changed = self.icon_size.replace(next_icon_size) != next_icon_size;
        if icon_size_changed {
            self.icons.borrow_mut().clear();
            if let Ok(mut loaded) = self.loaded_icons.lock() {
                loaded.clear();
            }
            if self.open.get() {
                self.request_row_icons();
            }
        }
        if self.palette.borrow().contrast != contrast
            || self.palette.borrow().dark != theme::is_dark()
        {
            self.palette.replace(Palette::new(contrast));
        }
        unsafe {
            if previous.width != width || previous.scale != scale {
                let font = self.font.borrow().body.0 as usize;
                for child in [self.edit, self.list] {
                    SendMessageW(child, WM_SETFONT, Some(WPARAM(font)), Some(LPARAM(1)));
                }
                let _ = MoveWindow(
                    self.edit,
                    px(52.0),
                    px(23.0),
                    px(FIELD_RIGHT - 66.0),
                    px(22.0),
                    true,
                );
                let _ = MoveWindow(
                    self.list,
                    px(16.0),
                    px(76.0),
                    (width - px(32.0)).max(1),
                    px(306.0),
                    true,
                );
                SendMessageW(
                    self.list,
                    LB_SETITEMHEIGHT,
                    None,
                    Some(LPARAM(px(34.0) as isize)),
                );
            }
            let _ = ShowWindow(self.list, if expanded { SW_SHOWNA } else { SW_HIDE });
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        if self.open.get() {
            self.capture();
        }
        self.glass.borrow_mut().end_drag();
        self.apply_frame();
    }

    pub fn query(&self) -> String {
        let mut buffer = [0; 513];
        let count = unsafe { GetWindowTextW(self.edit, &mut buffer) }.max(0) as usize;
        String::from_utf16_lossy(&buffer[..count])
    }

    pub fn reset_query(&self) {
        self.set_query("");
    }

    pub fn set_query(&self, query: &str) {
        let text = wide(query);
        unsafe {
            let _ = SetWindowTextW(self.edit, windows::core::PCWSTR(text.as_ptr()));
            let end = (text.len() - 1) as isize;
            SendMessageW(
                self.edit,
                EM_SETSEL,
                Some(WPARAM(end as usize)),
                Some(LPARAM(end)),
            );
        }
    }

    pub fn update_rows(&self, rows: Vec<Row>, status: String, keep_selection: bool) {
        if self.refreshing.replace(true) {
            return;
        }
        let selection = keep_selection
            .then(|| self.selected_row())
            .flatten()
            .and_then(|selected| rows.iter().position(|row| row.same_item(&selected)))
            .unwrap_or(0);
        let status_changed = *self.status.borrow() != status;
        self.status.replace(status);
        let unchanged = {
            let old = self.rows.borrow();
            old.len() == rows.len()
                && old.iter().zip(&rows).all(|(a, b)| {
                    a.title() == b.title() && a.category() == b.category() && a.same_item(b)
                })
        };
        self.rows.replace(rows);
        self.request_row_icons();
        if unchanged {
            unsafe {
                if !keep_selection && SendMessageW(self.list, LB_GETCURSEL, None, None).0 > 0 {
                    SendMessageW(self.list, LB_SETCURSEL, Some(WPARAM(0)), None);
                }
                if status_changed {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            self.refreshing.set(false);
            return;
        }
        let names: Vec<_> = self
            .rows
            .borrow()
            .iter()
            .map(|row| match row.file_directory() {
                Some(path) => wide(&format!("{} · {path}", row.title())),
                None => wide(row.title()),
            })
            .collect();
        unsafe {
            SendMessageW(self.list, WM_SETREDRAW, None, None);
            SendMessageW(self.list, LB_RESETCONTENT, None, None);
            for name in &names {
                SendMessageW(
                    self.list,
                    LB_ADDSTRING,
                    None,
                    Some(LPARAM(name.as_ptr() as isize)),
                );
            }
            if !names.is_empty() {
                SendMessageW(self.list, LB_SETCURSEL, Some(WPARAM(selection)), None);
            }
            SendMessageW(self.list, WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ = InvalidateRect(Some(self.list), None, false);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        self.refreshing.set(false);
    }

    fn selected_row(&self) -> Option<Row> {
        let index = unsafe { SendMessageW(self.list, LB_GETCURSEL, None, None).0 };
        self.rows.borrow().get(index as usize).cloned()
    }

    pub fn selected(&self) -> Option<App> {
        self.selected_row()?.app().cloned()
    }

    pub fn selected_window(&self) -> Option<OpenWindow> {
        match self.selected_row()? {
            Row::Window { window, .. } => Some(window),
            Row::App { .. } | Row::Clipboard { .. } | Row::Calculation { .. } => None,
        }
    }

    pub fn selected_clipboard_text(&self) -> Option<String> {
        match self.selected_row()? {
            Row::Clipboard { text } => Some(text),
            Row::Calculation { value, .. } => Some(value),
            _ => None,
        }
    }

    pub fn navigate(&self, delta: isize) {
        let len = self.rows.borrow().len() as isize;
        if len > 0 {
            unsafe {
                let index = SendMessageW(self.list, LB_GETCURSEL, None, None).0;
                let next = (index + delta).clamp(0, len - 1) as usize;
                SendMessageW(self.list, LB_SETCURSEL, Some(WPARAM(next)), None);
                let _ = InvalidateRect(Some(self.list), None, false);
            }
        }
    }

    pub fn select_at(&self, pointer: windows::Win32::Foundation::POINT) {
        let mut point = pointer;
        unsafe {
            if ScreenToClient(self.list, &mut point).as_bool() {
                let encoded = LPARAM(
                    (u32::from(point.x as u16) | (u32::from(point.y as u16) << 16)) as isize,
                );
                let hit = SendMessageW(self.list, LB_ITEMFROMPOINT, None, Some(encoded)).0 as u32;
                if hit >> 16 == 0 {
                    SendMessageW(
                        self.list,
                        LB_SETCURSEL,
                        Some(WPARAM((hit & 0xffff) as usize)),
                        None,
                    );
                }
            }
        }
    }

    pub fn show(&self, animate: bool) {
        {
            let mut tracker = self.idle.get();
            tracker.mark_shown();
            self.idle.set(tracker);
        }
        self.open.set(true);
        self.capture();
        if !animate {
            self.animation.set(Animation {
                progress: 1.0,
                previous: None,
            });
        } else {
            let mut animation = self.animation.get();
            animation.previous = Some(Instant::now());
            self.animation.set(animation);
        }
        self.apply_frame();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.edit));
        }
    }

    pub fn close(&self, animate: bool, restore: bool) {
        self.drag.set(None);
        self.stop_drag_frames();
        self.open.set(false);
        if animate {
            let mut animation = self.animation.get();
            animation.previous = Some(Instant::now());
            self.animation.set(animation);
        } else {
            self.animation.set(Animation::default());
            {
                let mut tracker = self.idle.get();
                tracker.mark_hidden(Instant::now());
                self.idle.set(tracker);
            }
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        let prior = self.prior.get();
        if restore && !prior.is_invalid() {
            unsafe {
                let _ = SetForegroundWindow(prior);
            }
        }
    }

    pub fn tick(&self) -> bool {
        let mut animation = self.animation.get();
        let Some(previous) = animation.previous else {
            return false;
        };
        let now = Instant::now();
        let step = now.duration_since(previous).as_secs_f32() / 0.30;
        let target = if self.open.get() { 1.0 } else { 0.0 };
        animation.progress = if self.open.get() {
            (animation.progress + step).min(1.0)
        } else {
            (animation.progress - step).max(0.0)
        };
        let moving = animation.progress != target;
        animation.previous = moving.then_some(now);
        self.animation.set(animation);
        if animation.progress == 0.0 && !moving {
            {
                let mut tracker = self.idle.get();
                tracker.mark_hidden(now);
                self.idle.set(tracker);
            }
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        } else {
            self.apply_frame();
        }
        moving
    }

    pub fn trim_if_hidden(&self, now: Instant) -> bool {
        if self.open.get() || unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            return false;
        }
        let mut tracker = self.idle.get();
        if !tracker.should_release(now) {
            return false;
        }
        let chrome = self.chrome_buffer.borrow_mut().take().is_some();
        let results = self.results_buffer.borrow_mut().take().is_some();
        let glass = self.glass.borrow_mut().release_buffers(self.hwnd);
        tracker.mark_released();
        self.idle.set(tracker);
        chrome || results || glass
    }

    fn apply_frame(&self) {
        let geometry = self.geometry.get();
        let progress = self.animation.get().progress;
        // Normalize the step response of a critically damped spring. Reversing
        // progress uses the same curve and keeps the current clip and alpha continuous.
        let t = progress * 7.0;
        let eased =
            ((1.0 - (1.0 + t) * (-t).exp()) / (1.0 - 8.0 * (-7.0f32).exp())).clamp(0.0, 1.0);
        let seed = (21.0 * geometry.scale).round() as i32;
        let anchor_x = (geometry.anchor.x - geometry.x).clamp(0, geometry.width);
        let target_travel = (geometry.anchor.y - (geometry.y + geometry.height) + seed / 2).max(0);
        let travel = ((1.0 - eased) * target_travel as f32).round() as i32;
        let left = ((anchor_x - seed / 2).max(0) as f32 * (1.0 - eased)).round() as i32;
        let right_start = (anchor_x + seed / 2).min(geometry.width);
        let right =
            (right_start as f32 + (geometry.width - right_start) as f32 * eased).round() as i32;
        let top = ((geometry.height - seed).max(0) as f32 * (1.0 - eased)).round() as i32;
        // The bare bar is a pill.
        let resting = if geometry.height <= (BAR * geometry.scale).ceil() as i32 {
            BAR
        } else {
            38.0
        };
        let radius = ((12.0 + (resting - 12.0) * eased) * geometry.scale).round() as i32;
        let clip = if self.centered.get().is_some() {
            // In the middle of the screen it grows from its own centre.
            let inset = |side: i32| ((1.0 - eased) * side as f32 * 0.04).round() as i32;
            let (x, y) = (inset(geometry.width), inset(geometry.height));
            [x, y, geometry.width - x + 1, geometry.height - y + 1]
        } else {
            [left, top, right.max(left + 1) + 1, geometry.height + 1]
        };
        self.current_clip.set(clip);
        let resting_alpha = if self.glass.borrow().has_image() {
            255
        } else {
            self.opacity.get()
        };
        let alpha = (f32::from(resting_alpha) * (0.12 + 0.88 * eased)) as u8;
        unsafe {
            if self.region.get() != Some(clip) {
                let region = CreateRoundRectRgn(clip[0], clip[1], clip[2], clip[3], radius, radius);
                if !region.is_invalid() {
                    if SetWindowRgn(self.hwnd, Some(region), true) != 0 {
                        self.region.set(Some(clip));
                    } else {
                        let _ = DeleteObject(region.into());
                    }
                }
            }
            if self.applied_alpha.get() != Some(alpha)
                && SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA).is_ok()
            {
                self.applied_alpha.set(Some(alpha));
            }
            let mut rect = RECT::default();
            let top = geometry.y + travel;
            if GetWindowRect(self.hwnd, &mut rect).is_err()
                || rect
                    != (RECT {
                        left: geometry.x,
                        top,
                        right: geometry.x + geometry.width,
                        bottom: top + geometry.height,
                    })
            {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    geometry.x,
                    top,
                    geometry.width,
                    geometry.height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
    }

    pub fn capture(&self) -> bool {
        if self.drag.get().is_some() {
            return false;
        }
        let geometry = self.geometry.get();
        let material = self.material.get();
        let visible = unsafe { IsWindowVisible(self.hwnd).as_bool() };
        if material.contrast || !self.open.get() {
            // Keep the current image until the closing animation is out of view.
            if !material.contrast && visible {
                return false;
            }
            let changed = self.glass.borrow_mut().clear(self.hwnd);
            if changed && self.open.get() {
                self.apply_frame();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            return changed;
        }
        if visible && self.animation.get().previous.is_some() {
            return false;
        }
        let had_image = self.glass.borrow().has_image();
        let changed = self.glass.borrow_mut().capture(
            self.hwnd,
            geometry.bounds(),
            false,
            geometry.scale,
            if geometry.height <= (BAR * geometry.scale).ceil() as i32 {
                BAR / 2.0
            } else {
                24.0
            },
            None,
        );
        let has_image = self.glass.borrow().has_image();
        if had_image != has_image {
            self.apply_frame();
        }
        if changed {
            self.repaint_glass(false);
        }
        changed
    }

    fn repaint_glass(&self, urgent: bool) {
        unsafe {
            // The edit paints its own piece of the glass, so it follows new frames.
            let _ = InvalidateRect(Some(self.edit), None, true);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            let _ = InvalidateRect(Some(self.list), None, false);
            if urgent {
                let _ = UpdateWindow(self.hwnd);
                let _ = UpdateWindow(self.list);
            }
        }
    }

    pub fn paint_results(&self) {
        paint_buffered(self.list, &self.results_buffer, |dc| {
            self.paint_results_contents(dc)
        });
    }

    pub fn paint_results_contents(&self, dc: HDC) {
        let mut rect = RECT::default();
        let scale = self.geometry.get().scale;
        unsafe {
            let _ = GetClientRect(self.list, &mut rect);
            // Under the glass too: a sample taken while collapsed is shorter.
            FillRect(dc, &rect, self.palette.borrow().background_brush);
            if let Some(dib) = self.glass.borrow().image() {
                let _ = BitBlt(
                    dc,
                    0,
                    0,
                    rect.right,
                    rect.bottom,
                    Some(dib.dc),
                    (16.0 * scale).round() as i32,
                    (76.0 * scale).round() as i32,
                    SRCCOPY,
                );
            }
            let first = SendMessageW(self.list, LB_GETTOPINDEX, None, None).0.max(0) as usize;
            let selected = SendMessageW(self.list, LB_GETCURSEL, None, None).0 as usize;
            let row_height = SendMessageW(self.list, LB_GETITEMHEIGHT, None, None)
                .0
                .max(1) as i32;
            for (index, row) in self.rows.borrow().iter().enumerate().skip(first) {
                let top = (index - first) as i32 * row_height;
                if top >= rect.bottom {
                    break;
                }
                self.draw_row(
                    dc,
                    RECT {
                        top,
                        bottom: (top + row_height).min(rect.bottom),
                        ..rect
                    },
                    row,
                    index == selected,
                );
            }
        }
    }

    pub fn paint_for_capture(&self, dc: HDC) {
        self.paint_contents(dc);
    }

    pub fn control_color(&self, dc: HDC, edit: bool) -> isize {
        let palette = self.palette.borrow();
        if edit
            && !palette.contrast
            && self.glass.borrow().image().is_some()
            && let Some(brush) = self.glass_behind_edit()
        {
            unsafe {
                SetTextColor(dc, palette.ink);
                SetBkMode(dc, TRANSPARENT);
            }
            return brush.0 as isize;
        }
        let (color, brush) = if edit {
            (palette.input, palette.input_brush)
        } else {
            (palette.background, palette.background_brush)
        };
        unsafe {
            SetTextColor(dc, palette.ink);
            SetBkColor(dc, color);
        }
        brush.0 as isize
    }

    /// A brush showing the piece of glass the search field sits on, which is as
    /// close to a transparent edit control as Windows gets.
    fn glass_behind_edit(&self) -> Option<HBRUSH> {
        let mut at = RECT::default();
        unsafe {
            GetWindowRect(self.edit, &mut at).ok()?;
            let mut origin = POINT {
                x: at.left,
                y: at.top,
            };
            ScreenToClient(self.hwnd, &mut origin).ok().ok()?;
            let (width, height) = (at.right - at.left, at.bottom - at.top);
            let crop = Dib::new(width.max(1), height.max(1)).ok()?;
            let glass = self.glass.borrow();
            BitBlt(
                crop.dc,
                0,
                0,
                width,
                height,
                Some(glass.image()?.dc),
                origin.x,
                origin.y,
                SRCCOPY,
            )
            .ok()?;
            let bitmap = GetCurrentObject(crop.dc, OBJ_BITMAP);
            // The brush keeps its own copy of the pixels.
            let brush = CreatePatternBrush(HBITMAP(bitmap.0));
            if brush.is_invalid() {
                return None;
            }
            let old = self.edit_glass.replace(brush);
            if !old.is_invalid() {
                let _ = DeleteObject(old.into());
            }
            Some(brush)
        }
    }

    pub fn paint(&self) {
        paint_buffered(self.hwnd, &self.chrome_buffer, |dc| self.paint_contents(dc));
    }

    fn paint_contents(&self, dc: HDC) {
        let geometry = self.geometry.get();
        let palette = self.palette.borrow();
        let fonts = self.font.borrow();
        unsafe {
            let mut bounds = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut bounds);
            FillRect(dc, &bounds, palette.background_brush);
            if let Some(dib) = self.glass.borrow().image() {
                let _ = BitBlt(
                    dc,
                    0,
                    0,
                    bounds.right,
                    bounds.bottom,
                    Some(dib.dc),
                    0,
                    0,
                    SRCCOPY,
                );
            }
            let px = |value: f32| (geometry.scale * value).round() as i32;
            let shell = theme::Palette::new(palette.contrast);
            let border = RECT {
                left: px(16.0),
                right: px(FIELD_RIGHT),
                top: px(14.0),
                bottom: px(54.0),
            };
            // Glass needs no box around the field; high contrast and no-glass do.
            if palette.contrast || self.glass.borrow().image().is_none() {
                theme::field(dc, border, self.edit, &shell, geometry.scale);
            }
            icon(
                dc,
                WidgetIcon::Search,
                [px(28.0), px(25.0)],
                px(18.0),
                palette.muted,
            );
            let query = self.query();
            for (index, (prefix, glyph)) in BROWSE.iter().enumerate() {
                let active = query.starts_with(prefix.trim_end());
                let left = px(button_left(index));
                let top = px((BAR - BUTTON) / 2.0);
                let circle = RECT {
                    left,
                    top,
                    right: left + px(BUTTON),
                    bottom: top + px(BUTTON),
                };
                let fill = if active {
                    shell.selected
                } else {
                    shell.control
                };
                theme::round(dc, circle, px(BUTTON), fill, shell.rim, 1);
                let inset = (px(BUTTON) - px(18.0)) / 2;
                icon(
                    dc,
                    *glyph,
                    [left + inset, top + inset],
                    px(18.0),
                    if active {
                        COLORREF(0x00ff_ffff)
                    } else {
                        palette.ink
                    },
                );
            }
            if bounds.bottom > px(BAR) {
                let status = self.status.borrow();
                text(
                    dc,
                    fonts.small,
                    palette.muted,
                    &status,
                    RECT {
                        left: px(20.0),
                        top: px(388.0),
                        right: bounds.right - px(20.0),
                        bottom: px(410.0),
                    },
                    DT_LEFT,
                );
            }
        }
    }

    fn draw_row(&self, dc: HDC, mut bounds: RECT, row: &Row, selected: bool) {
        let palette = self.palette.borrow();
        let fonts = self.font.borrow();
        let scale = self.geometry.get().scale;
        unsafe {
            if selected {
                theme::round(
                    dc,
                    bounds,
                    (16.0 * scale).round() as i32,
                    palette.selection,
                    if palette.contrast {
                        palette.accent
                    } else {
                        palette.selection
                    },
                    1,
                );
            }
            bounds.left += (12.0 * scale).round() as i32;
            bounds.right -= (12.0 * scale).round() as i32;
            let size = icon_size(scale);
            let gap = (9.0 * scale).round() as i32;
            let top = bounds.top + ((bounds.bottom - bounds.top - size) / 2);
            match row {
                Row::Calculation { .. } => {
                    self::icon(
                        dc,
                        WidgetIcon::Calculator,
                        [bounds.left, top],
                        size,
                        palette.accent,
                    );
                    bounds.left += size + gap;
                }
                Row::App { app, .. } => {
                    let loaded = self.icons.borrow();
                    if let Some(Some(image)) = loaded.get(&app.key()) {
                        draw_icon(dc, image, [bounds.left, top], size);
                        bounds.left += size + gap;
                    } else if app.name.eq_ignore_ascii_case("calculator") {
                        self::icon(
                            dc,
                            WidgetIcon::Calculator,
                            [bounds.left, top],
                            size,
                            palette.accent,
                        );
                        bounds.left += size + gap;
                    } else if app.location().is_some() {
                        // Reserve the icon slot so titles stay aligned while loading.
                        bounds.left += size + gap;
                    }
                }
                Row::Window { .. } | Row::Clipboard { .. } => {}
            }
            let category = RECT {
                left: bounds.right - (114.0 * scale).round() as i32,
                ..bounds
            };
            bounds.right = category.left - (10.0 * scale).round() as i32;
            text(
                dc,
                fonts.small,
                palette.muted,
                row.category(),
                category,
                DT_RIGHT,
            );
            if let Some(directory) = row.file_directory() {
                let split = bounds.top + (18.0 * scale).round() as i32;
                text(
                    dc,
                    fonts.body,
                    palette.ink,
                    row.title(),
                    RECT {
                        bottom: split,
                        ..bounds
                    },
                    DT_LEFT,
                );
                text(
                    dc,
                    fonts.small,
                    palette.muted,
                    directory,
                    RECT {
                        top: split,
                        ..bounds
                    },
                    DT_LEFT | DT_PATH_ELLIPSIS,
                );
            } else {
                text(dc, fonts.body, palette.ink, row.title(), bounds, DT_LEFT);
            }
        }
    }

    /// Takes icons finished by the background loader thread and repaints results.
    pub fn take_icons(&self) {
        let Ok(mut loaded) = self.loaded_icons.lock() else {
            return;
        };
        let current_size = self.icon_size.get();
        let mut changed = false;
        let mut cache = self.icons.borrow_mut();
        for (key, size, icon) in loaded.drain(..) {
            if size == current_size {
                let had_some = cache.get(&key).is_some_and(Option::is_some);
                let has_some = icon.is_some();
                cache.insert(key, icon);
                if had_some != has_some || has_some {
                    changed = true;
                }
            }
        }
        drop(cache);
        drop(loaded);
        if changed && self.open.get() {
            unsafe {
                let _ = InvalidateRect(Some(self.list), None, false);
            }
        }
    }

    fn request_row_icons(&self) {
        let size = icon_size(self.geometry.get().scale);
        if self.icon_size.replace(size) != size {
            self.icons.borrow_mut().clear();
            if let Ok(mut loaded) = self.loaded_icons.lock() {
                loaded.clear();
            }
        }
        let rows = self.rows.borrow();
        let mut cache = self.icons.borrow_mut();
        if cache.len() > MAX_CACHED_ICONS {
            let active: HashSet<String> = rows
                .iter()
                .filter_map(|row| row.app().map(App::key))
                .collect();
            cache.retain(|key, _| active.contains(key));
        }
        let missing: Vec<(String, App)> = rows
            .iter()
            .filter_map(|row| {
                let app = row.app()?;
                app.location()?;
                let key = app.key();
                if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(key.clone()) {
                    entry.insert(None);
                    Some((key, app.clone()))
                } else {
                    None
                }
            })
            .collect();
        drop(cache);
        drop(rows);
        if missing.is_empty() {
            return;
        }
        let mut wanted = self.wanted_icons.borrow_mut();
        let sender = wanted.get_or_insert_with(|| {
            let (sender, asked) = mpsc::channel::<(String, App, i32)>();
            let loaded = self.loaded_icons.clone();
            let window = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                let _apartment = crate::apps::Apartment::enter();
                let mut next = asked.recv().ok();
                let mut held = 0;
                while let Some((key, app, req_size)) = next {
                    let icon = icons::load(&app, req_size, None).map(|icon| shrunk(icon, req_size));
                    if let Ok(mut loaded) = loaded.lock() {
                        loaded.push((key, req_size, icon));
                    }
                    held += 1;
                    next = asked.try_recv().ok();
                    if next.is_none() || held == 9 {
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
        for (key, app) in missing {
            let _ = sender.send((key, app, size));
        }
    }
}

fn icon_size(scale: f32) -> i32 {
    (26.0 * scale).round().max(18.0) as i32
}

fn shrunk(icon: Icon, size: i32) -> Icon {
    let side = size.max(1) as usize;
    if icon.width == side && icon.height == side {
        return icon;
    }
    let mut pixels = vec![0; side * side];
    crate::dock::blit_smooth(
        &mut pixels,
        [size.max(1), size.max(1)],
        &icon.pixels,
        [icon.width, icon.height],
        [0.0, 0.0],
        size.max(1) as f32,
    );
    Icon {
        width: side,
        height: side,
        pixels,
    }
}

/// Draws a premultiplied BGRA app/file icon with its top left corner at `[x, y]`.
fn draw_icon(dc: HDC, icon: &Icon, [x, y]: [i32; 2], size: i32) {
    if size <= 0 || icon.pixels.is_empty() || icon.width == 0 || icon.height == 0 {
        return;
    }
    let Ok(mut image) = Dib::new(size, size) else {
        return;
    };
    let side = size as usize;
    if icon.width == side && icon.height == side {
        image.pixels().copy_from_slice(&icon.pixels);
    } else {
        image.pixels().fill(0);
        crate::dock::blit_smooth(
            image.pixels(),
            [size, size],
            &icon.pixels,
            [icon.width, icon.height],
            [0.0, 0.0],
            size as f32,
        );
    }
    unsafe {
        let _ = GdiFlush();
        let _ = AlphaBlend(
            dc,
            x,
            y,
            size,
            size,
            image.dc,
            0,
            0,
            size,
            size,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            },
        );
    }
}

/// Draws a tinted icon with its top left corner at `at`.
fn icon(dc: HDC, glyph: WidgetIcon, [x, y]: [i32; 2], size: i32, color: COLORREF) {
    let Some(pixels) = crate::widget_icons::pixels(glyph, size, theme::channels(color)) else {
        return;
    };
    let Ok(mut image) = Dib::new(size, size) else {
        return;
    };
    image.pixels().copy_from_slice(&pixels);
    unsafe {
        let _ = GdiFlush();
        let _ = AlphaBlend(
            dc,
            x,
            y,
            size,
            size,
            image.dc,
            0,
            0,
            size,
            size,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            },
        );
    }
}

unsafe fn text(
    dc: HDC,
    font: HFONT,
    color: COLORREF,
    value: &str,
    mut bounds: RECT,
    alignment: DRAW_TEXT_FORMAT,
) {
    if value.is_empty() {
        return;
    }
    let mut value = wide(value);
    let length = value.len() - 1;
    unsafe {
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, color);
        let ellipsis = if alignment.contains(DT_PATH_ELLIPSIS) {
            DRAW_TEXT_FORMAT(0)
        } else {
            DT_END_ELLIPSIS
        };
        crate::theme::draw_text(
            dc,
            &mut value[..length],
            &mut bounds,
            alignment | DT_VCENTER | DT_SINGLELINE | ellipsis | DT_NOPREFIX,
        );
        SelectObject(dc, old);
    }
}

struct Fonts {
    body: HFONT,
    small: HFONT,
}

impl Fonts {
    fn new(scale: f32) -> Self {
        let px = |value: f32| -(value * scale).round() as i32;
        Self {
            body: theme::font(px(theme::BODY as f32), 400),
            small: theme::font(px(theme::CAPTION as f32), 400),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for font in [self.body, self.small] {
                let _ = DeleteObject(font.into());
            }
        }
    }
}

struct Palette {
    background: COLORREF,
    input: COLORREF,
    ink: COLORREF,
    muted: COLORREF,
    accent: COLORREF,
    selection: COLORREF,
    background_brush: HBRUSH,
    input_brush: HBRUSH,
    contrast: bool,
    dark: bool,
}

impl Palette {
    fn new(contrast: bool) -> Self {
        let theme = theme::Palette::new(contrast);
        unsafe {
            Self {
                background: theme.background,
                input: theme.control,
                ink: theme.ink,
                muted: theme.muted,
                accent: theme.accent,
                selection: theme.selection,
                contrast,
                dark: theme::is_dark(),
                background_brush: CreateSolidBrush(theme.background),
                input_brush: CreateSolidBrush(theme.control),
            }
        }
    }
}

impl Drop for Palette {
    fn drop(&mut self) {
        unsafe {
            for brush in [self.background_brush, self.input_brush] {
                let _ = DeleteObject(brush.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn inert(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        _: usize,
    ) -> windows::Win32::Foundation::LRESULT {
        unsafe { windows::Win32::UI::Shell::DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    #[test]
    fn icon_size_scales_and_clamps_minimum() {
        assert_eq!(icon_size(0.5), 18);
        assert_eq!(icon_size(1.0), 26);
        assert_eq!(icon_size(1.5), 39);
        assert_eq!(icon_size(2.0), 52);
    }

    #[test]
    fn shrunk_resizes_and_preserves_exact_size() {
        let exact = Icon {
            width: 26,
            height: 26,
            pixels: vec![0xff00_1122; 26 * 26],
        };
        let kept = shrunk(exact, 26);
        assert_eq!((kept.width, kept.height), (26, 26));
        assert_eq!(kept.pixels[0], 0xff00_1122);

        let large = Icon {
            width: 52,
            height: 52,
            pixels: vec![0xffaa_bbcc; 52 * 52],
        };
        let resized = shrunk(large, 26);
        assert_eq!((resized.width, resized.height), (26, 26));
        assert_eq!(resized.pixels.len(), 26 * 26);
        assert_eq!(resized.pixels[0], 0xffaa_bbcc);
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
        let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) };
        let instance: HINSTANCE = instance.unwrap().into();
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("search preview"),
                WS_POPUP,
                0,
                0,
                WIDTH as i32,
                HEIGHT as i32,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .unwrap();
        let panel = Panel::new(window, instance, Some(inert)).unwrap();
        for (frame, typed) in ["", "c", "ca", "12*(3+4)"].into_iter().enumerate() {
            panel.set_query(typed);
            let height = if typed.is_empty() { BAR } else { HEIGHT } as i32;
            panel.geometry.set(Geometry {
                x: 0,
                y: 0,
                width: WIDTH as i32,
                height,
                scale: 1.0,
                anchor: POINT::default(),
                monitor: RECT::default(),
            });
            panel.font.replace(Fonts::new(1.0));
            panel.palette.replace(Palette::new(false));
            let rows = match typed {
                "" => Vec::new(),
                "12*(3+4)" => vec![Row::Calculation {
                    expression: typed.into(),
                    value: "84".into(),
                }],
                _ => ["Calculator", "Calendar", "Camera"]
                    .into_iter()
                    .filter(|name| name.to_lowercase().starts_with(typed))
                    .map(|name| Row::App {
                        app: crate::apps::action(name, "glassdrift:preview"),
                        category: "App",
                    })
                    .collect(),
            };
            let status = if rows.is_empty() {
                String::new()
            } else {
                "\u{2191} \u{2193} Select    Enter Open".into()
            };
            panel.update_rows(rows, status, false);
            let width = WIDTH as i32;
            let (canvas, origin) = ([660, 478], [(660 - width) / 2, 30]);
            let mut page = Dib::new(width, HEIGHT as i32).unwrap();
            let mut backdrop = Dib::new(width, height).unwrap();
            crate::glass::stage::glass(&mut backdrop, origin, canvas, 30.0);
            panel.glass.borrow_mut().show_image(backdrop);
            unsafe {
                let _ = MoveWindow(window, 0, 0, width, height, false);
                let _ = MoveWindow(panel.edit, 52, 23, FIELD_RIGHT as i32 - 66, 22, false);
                let _ = MoveWindow(panel.list, 16, 76, width - 32, 306, false);
                let font = panel.font.borrow().body.0 as usize;
                for child in [panel.edit, panel.list] {
                    SendMessageW(child, WM_SETFONT, Some(WPARAM(font)), Some(LPARAM(0)));
                }
                SendMessageW(panel.list, LB_SETITEMHEIGHT, None, Some(LPARAM(34)));
            }
            panel.paint_contents(page.dc);
            unsafe {
                // The child controls paint themselves over the chrome.
                let _ = SetViewportOrgEx(page.dc, 52, 23, None);
                let text = if typed.is_empty() {
                    "Search apps and files"
                } else {
                    typed
                };
                let color = if typed.is_empty() {
                    panel.palette.borrow().muted
                } else {
                    panel.palette.borrow().ink
                };
                super::text(
                    page.dc,
                    panel.font.borrow().body,
                    color,
                    text,
                    RECT {
                        left: 2,
                        top: 0,
                        right: 320,
                        bottom: 22,
                    },
                    DT_LEFT,
                );
                if !typed.is_empty() {
                    let _ = SetViewportOrgEx(page.dc, 16, 76, None);
                    let row_height = 34;
                    for (index, row) in panel.rows.borrow().iter().enumerate() {
                        let top = index as i32 * row_height;
                        panel.draw_row(
                            page.dc,
                            RECT {
                                left: 0,
                                top,
                                right: width - 32,
                                bottom: top + row_height,
                            },
                            row,
                            index == 0,
                        );
                    }
                }
                let _ = SetViewportOrgEx(page.dc, 0, 0, None);
                let _ = GdiFlush();
            }
            crate::glass::stage::save(
                &folder.join(format!("readme-search-{frame}.png")),
                &page.pixels()[..(width * height) as usize],
                [width, height],
                origin,
                canvas,
                30.0,
            );
        }
        unsafe {
            let _ = DestroyWindow(window);
        }
    }
}
