use crate::{
    dock::Dib,
    glass::{self, LiveGlass},
    settings::{Settings, Shortcut},
    theme::{self, Palette, rgb},
    wide,
    widget_icons::{self, Icon as WidgetIcon},
    widget_tiles::{self, TileCanvas},
    widgets::{Visualizer, Widget, WidgetView, Widgets},
};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*};
use windows::core::{PCWSTR, Result, w};

pub const COMMAND: u32 = WM_APP + 20;
pub const DRAG: u32 = WM_APP + 21;
pub const DROP: u32 = WM_APP + 22;

pub const OPACITY_DOWN: usize = 10;
pub const TINT_DOWN: usize = 12;
pub const SIZE_DOWN: usize = 14;
pub const SAMPLE: usize = 20;
pub const MOTION: usize = 21;
pub const CONTRAST: usize = 22;
pub const RECENT: usize = 23;
pub const EDIT_DOCK: usize = 24;
pub const RESTORE: usize = 25;
pub const AUTO_HIDE: usize = 26;
pub const AUTO_HIDE_OVERLAP: usize = 27;
pub const CLIPBOARD: usize = 28;
pub const HIDE_TASKBAR: usize = 29;
pub const SHORTCUT: usize = 30;
pub const TASKBAR: usize = 34;
pub const WALLPAPER: usize = 35;
pub const AUTO_WIDTH: usize = 36;
pub const DISPLAY: usize = 37;
pub const UPDATES: usize = 38;
pub const TOOLS: usize = 39;
pub const THEME: usize = 200;
pub const THEME_END: usize = THEME + APPEARANCES.len() - 1;
pub const GLASS: usize = 203;
pub const GLASS_END: usize = GLASS + FINISHES.len() - 1;
pub const ACCENT: usize = 210;
pub const ACCENT_END: usize = ACCENT + crate::accent::CHOICES.len() - 1;
pub const APPEARANCES: [crate::settings::Appearance; 3] = [
    crate::settings::Appearance::System,
    crate::settings::Appearance::Light,
    crate::settings::Appearance::Dark,
];
pub const FINISHES: [crate::settings::GlassFinish; 3] = [
    crate::settings::GlassFinish::Liquid,
    crate::settings::GlassFinish::Frosted,
    crate::settings::GlassFinish::Solid,
];
pub const WIDGET: usize = 40;
pub const WIDGET_END: usize = WIDGET + Widget::ALL.len() - 1;
pub const CALENDAR: usize = 300;

const SETTINGS_TAB: usize = 1;
const WIDGETS_TAB: usize = 2;
const CLOSE: usize = 3;
const ALL_WIDGETS: usize = 4;
const PINNED_WIDGETS: usize = 5;
const SEARCH: usize = 6;
const CATEGORIES: [&str; 13] = [
    "AI",
    "Productivity",
    "Finance",
    "System",
    "Media & Audio",
    "Analytics",
    "Developer",
    "Online & Mail",
    "Social",
    "Apps & Files",
    "Weather",
    "Stocks",
    "Clocks",
];
const FIRST_CATEGORY: usize = 310;
const LAST_CATEGORY: usize = FIRST_CATEGORY + CATEGORIES.len() - 1;
const PREVIOUS_PAGE: usize = 330;
const NEXT_PAGE: usize = 331;
// Widget buttons must not run into the other control ids.
const _: () = assert!(WIDGET_END < THEME && ACCENT_END < CALENDAR);
const GALLERY_COLUMNS: usize = 3;
const GALLERY_PAGE_SIZE: usize = GALLERY_COLUMNS * 3;
const GALLERY_CARD_WIDTH: i32 = 318;
const GALLERY_CARD_HEIGHT: i32 = 142;
const CONTENT_WIDTH: i32 = 1030;
const CONTENT_HEIGHT: i32 = 640;
const SIDEBAR: i32 = 290;
/// How much of the theme's surface covers the glass behind the settings window.
/// Liquid keeps it thin, so the glass is seen.
fn veil() -> f32 {
    match (glass::liquid(), theme::is_dark()) {
        (true, true) => 0.40,
        (true, false) => 0.55,
        (false, _) => 0.78,
    }
}
const MOVE_THRESHOLD: i32 = 3;
const BEHAVIOR_FIRST_Y: i32 = 156;
const BEHAVIOR_ROW_GAP: i32 = 37;
const MATERIAL_FIRST_Y: i32 = 324;
const MATERIAL_ROW_GAP: i32 = 42;
const SEARCH_FIELD: [i32; 4] = [24, 170, 266, 208];
const PREVIEW_TIMER: usize = 1;
const GLASS_TIMER: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Settings,
    Widgets,
}

#[derive(Clone)]
struct View {
    page: Page,
    pinned_only: bool,
    category: Option<&'static str>,
    query: String,
    opacity: u8,
    tint: u8,
    size: u8,
    toggles: [bool; 8],
    hidden: usize,
    editing: bool,
    shortcut: Shortcut,
    widgets: [bool; Widget::ALL.len()],
    values: [WidgetView; Widget::ALL.len()],
    widget_scroll: usize,
    high_contrast: bool,
    appearance: crate::settings::Appearance,
    finish: crate::settings::GlassFinish,
    accent: String,
    display: String,
}

impl Default for View {
    fn default() -> Self {
        Self {
            page: Page::Settings,
            pinned_only: false,
            category: None,
            query: String::new(),
            opacity: 84,
            tint: 65,
            size: 29,
            toggles: [false; 8],
            hidden: 0,
            editing: false,
            shortcut: Shortcut::default(),
            widgets: [false; Widget::ALL.len()],
            values: Widget::ALL.map(|kind| {
                Widgets::default().view(kind, Visualizer::default(), Default::default())
            }),
            widget_scroll: 0,
            high_contrast: false,
            appearance: crate::settings::Appearance::System,
            finish: crate::settings::GlassFinish::Liquid,
            accent: String::new(),
            display: "primary".into(),
        }
    }
}

fn behavior_row(id: usize) -> usize {
    match id {
        AUTO_HIDE => 4,
        AUTO_HIDE_OVERLAP => 5,
        CLIPBOARD => 6,
        HIDE_TASKBAR => 7,
        _ => id - SAMPLE,
    }
}

impl View {
    fn matching_widgets(&self) -> impl Iterator<Item = usize> + '_ {
        let query = self.query.trim().to_lowercase();
        Widget::ALL
            .iter()
            .enumerate()
            .filter_map(move |(i, widget)| {
                let matches = *widget != Widget::Clock
                    && (!self.pinned_only || self.widgets[i])
                    && self
                        .category
                        .is_none_or(|category| widget.category() == category)
                    && (widget.name().to_lowercase().contains(&query)
                        || widget.category().to_lowercase().contains(&query));
                matches.then_some(i)
            })
    }

    fn gallery_pages(&self) -> usize {
        self.matching_widgets()
            .count()
            .div_ceil(GALLERY_PAGE_SIZE)
            .max(1)
    }

    fn visible_widgets(&self) -> impl Iterator<Item = usize> + '_ {
        self.matching_widgets()
            .skip(self.widget_scroll * GALLERY_PAGE_SIZE)
            .take(GALLERY_PAGE_SIZE)
    }

    fn toggle(&self, id: usize) -> bool {
        self.toggles[behavior_row(id)]
    }
}

pub struct Studio {
    pub hwnd: HWND,
    controls: Vec<(usize, HWND)>,
    view: RefCell<View>,
    scale: Cell<f32>,
    edit_font: RefCell<(i32, Font)>,
    edit_brush: Brush,
    high_edit_brush: Brush,
    dark_edit_brush: Brush,
    drag: Cell<Option<(usize, POINT)>>,
    move_drag: Cell<Option<(POINT, POINT, bool)>>,
    floating: Cell<Option<[i32; 2]>>,
    anchor: Cell<Option<(RECT, i32, f32)>>,
    glass: RefCell<LiveGlass>,
    chrome: RefCell<Option<Dib>>,
    bounds: Cell<RECT>,
    idle: Cell<crate::perf::BufferIdleTracker>,
}

impl Studio {
    pub fn new(instance: HINSTANCE, owner: HWND, proc: WNDPROC) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftStudio");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance,
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CONTROLPARENT | WS_EX_COMPOSITED,
                class,
                w!("GlassDrift Settings and Widgets"),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                CONTENT_WIDTH + SIDEBAR,
                CONTENT_HEIGHT,
                Some(owner),
                None,
                Some(instance),
                None,
            )?;
            let result = (|| {
                let mut controls = Vec::new();
                let font = Font::new(15, 500);
                let mut ids = vec![
                    SETTINGS_TAB,
                    WIDGETS_TAB,
                    CLOSE,
                    ALL_WIDGETS,
                    PINNED_WIDGETS,
                    SEARCH,
                    PREVIOUS_PAGE,
                    NEXT_PAGE,
                    10,
                    11,
                    12,
                    13,
                    14,
                    15,
                    20,
                    21,
                    22,
                    23,
                    24,
                    25,
                    AUTO_HIDE,
                    AUTO_HIDE_OVERLAP,
                    CLIPBOARD,
                    HIDE_TASKBAR,
                    30,
                    31,
                    32,
                    34,
                    35,
                    AUTO_WIDTH,
                    DISPLAY,
                    UPDATES,
                    TOOLS,
                    CALENDAR,
                ];
                ids.extend(WIDGET..=WIDGET_END);
                ids.extend(THEME..=THEME_END);
                ids.extend(GLASS..=GLASS_END);
                ids.extend(ACCENT..=ACCENT_END);
                ids.extend(FIRST_CATEGORY..=LAST_CATEGORY);
                for id in ids {
                    let edit = id == SEARCH;
                    let control = CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        if edit { w!("Edit") } else { w!("Button") },
                        w!(""),
                        WS_CHILD
                            | WS_TABSTOP
                            | WINDOW_STYLE(if edit {
                                ES_AUTOHSCROLL as u32
                            } else {
                                BS_OWNERDRAW as u32
                            }),
                        0,
                        0,
                        1,
                        1,
                        Some(hwnd),
                        Some(HMENU(id as *mut _)),
                        Some(instance),
                        None,
                    )?;
                    if edit {
                        SendMessageW(control, WM_SETFONT, Some(WPARAM(font.0.0 as usize)), None);
                        theme::style_edit(control, w!("Find a widget"));
                    }
                    controls.push((id, control));
                }
                Ok(Self {
                    hwnd,
                    controls,
                    view: RefCell::new(View::default()),
                    scale: Cell::new(1.0),
                    edit_font: RefCell::new((15, font)),
                    edit_brush: Brush(CreateSolidBrush(rgb(255, 255, 255))),
                    high_edit_brush: Brush(CreateSolidBrush(rgb(0, 0, 0))),
                    dark_edit_brush: Brush(CreateSolidBrush(
                        Palette::for_appearance(false, true).control,
                    )),
                    drag: Cell::new(None),
                    move_drag: Cell::new(None),
                    floating: Cell::new(None),
                    anchor: Cell::new(None),
                    glass: RefCell::new(LiveGlass::new()),
                    chrome: RefCell::new(None),
                    bounds: Cell::new(RECT::default()),
                    idle: Cell::new(crate::perf::BufferIdleTracker::new()),
                })
            })();
            if result.is_err() {
                let _ = DestroyWindow(hwnd);
            }
            result
        }
    }

    pub fn show(&self, page: Page, area: RECT, dock_y: i32, scale: f32) {
        {
            let mut tracker = self.idle.get();
            tracker.mark_shown();
            self.idle.set(tracker);
        }
        self.anchor.set(Some((area, dock_y, scale)));
        // An open window stays on the screen it is on, wherever the dock is.
        let here = self.where_it_is();
        let (area, scale) = here.map_or((area, scale), |(_, area, scale)| (area, scale));
        let (content_width, height) = (CONTENT_WIDTH, CONTENT_HEIGHT);
        let scale = scale
            .min((area.right - area.left - 24) as f32 / (content_width + SIDEBAR) as f32)
            .min((area.bottom - area.top - 24) as f32 / height as f32)
            .max(0.3);
        self.scale.set(scale);
        let w = self.px(content_width + SIDEBAR);
        let h = self.px(height);
        let kept = here.map(|(corner, ..)| corner).or(self.floating.get());
        let [x, y] = kept.unwrap_or([
            (area.left + area.right - w) / 2,
            (dock_y - h - self.px(29)).clamp(area.top, (area.bottom - h).max(area.top)),
        ]);
        let x = x.clamp(area.left, (area.right - w).max(area.left));
        let y = y.clamp(area.top, (area.bottom - h).max(area.top));
        self.view.borrow_mut().page = page;
        self.layout();
        let next_bounds = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let was_visible = unsafe { IsWindowVisible(self.hwnd).as_bool() };
        let same_bounds = self.bounds.replace(next_bounds) == next_bounds;
        if !was_visible
            || !same_bounds
            || !self.glass.borrow().has_image()
            || self.view.borrow().high_contrast
        {
            self.capture_background(false);
        }
        unsafe {
            let rounding = self.px(40);
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, rounding, rounding);
            if SetWindowRgn(self.hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.control(if page == Page::Widgets {
                SEARCH
            } else {
                SETTINGS_TAB
            })));
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
            SetTimer(Some(self.hwnd), PREVIEW_TIMER, 1_000, None);
            SetTimer(Some(self.hwnd), GLASS_TIMER, glass::STILL_INTERVAL_MS, None);
        }
    }

    pub fn hide(&self) {
        self.drag.set(None);
        self.move_drag.set(None);
        self.glass.borrow_mut().end_drag();
        {
            let mut tracker = self.idle.get();
            tracker.mark_hidden(std::time::Instant::now());
            self.idle.set(tracker);
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), PREVIEW_TIMER);
            let _ = KillTimer(Some(self.hwnd), GLASS_TIMER);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn trim_if_hidden(&self, now: std::time::Instant) -> bool {
        if unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            return false;
        }
        let mut tracker = self.idle.get();
        if !tracker.should_release(now) {
            return false;
        }
        let chrome = self.chrome.borrow_mut().take().is_some();
        let glass = self.glass.borrow_mut().release_buffers(self.hwnd);
        tracker.mark_released();
        self.idle.set(tracker);
        chrome || glass
    }

    /// The visible window's top left corner, with the work area and DPI scale of
    /// the screen it is on.
    fn where_it_is(&self) -> Option<([i32; 2], RECT, f32)> {
        let mut window = RECT::default();
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if !IsWindowVisible(self.hwnd).as_bool() {
                return None;
            }
            GetWindowRect(self.hwnd, &mut window).ok()?;
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return None;
            }
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            Some(([window.left, window.top], info.rcWork, x as f32 / 96.0))
        }
    }

    fn capture_background(&self, urgent: bool) {
        let rect = self.bounds.get();
        let high_contrast = self.view.borrow().high_contrast;
        let scale = self.scale.get();
        let divider = Some(self.px(SIDEBAR) - 1);
        let changed =
            self.glass
                .borrow_mut()
                .capture(self.hwnd, rect, high_contrast, scale, 20.0, divider);
        if changed {
            self.invalidate_glass(urgent);
        }
    }

    fn invalidate_glass(&self, urgent: bool) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            for &(id, control) in &self.controls {
                if id != SEARCH && IsWindowVisible(control).as_bool() {
                    let _ = InvalidateRect(Some(control), None, false);
                }
            }
            if urgent {
                let _ = UpdateWindow(self.hwnd);
            }
        }
    }

    fn finish_move_drag(&self, moved: bool) {
        self.glass.borrow_mut().end_drag();
        unsafe {
            let _ = SetTimer(Some(self.hwnd), GLASS_TIMER, glass::STILL_INTERVAL_MS, None);
        }
        if moved {
            let bounds = self.bounds.get();
            self.floating.set(Some([bounds.left, bounds.top]));
            self.capture_background(true);
        }
    }

    fn invalidate_surface(&self) {
        unsafe {
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
    }

    pub fn sync(
        &self,
        settings: &Settings,
        values: [WidgetView; Widget::ALL.len()],
        editing: bool,
        contrast: bool,
    ) {
        let mut view = self.view.borrow_mut();
        view.opacity = settings.opacity;
        view.tint = settings.tint;
        view.size = settings.icon_size;
        view.toggles = [
            settings.sample_backdrop,
            settings.reduced_motion,
            settings.high_contrast,
            settings.show_recent_apps,
            settings.auto_hide_fullscreen,
            settings.auto_hide_overlap,
            settings.clipboard_history,
            settings.hide_taskbar,
        ];
        view.hidden = settings.hidden_apps.len();
        view.appearance = settings.appearance;
        view.finish = settings.glass_finish;
        view.accent = settings.accent.clone();
        view.shortcut = settings.shortcut;
        view.editing = editing;
        view.widgets = Widget::ALL.map(|kind| {
            settings
                .pins
                .iter()
                .any(|pin| Widget::of(pin) == Some(kind))
        });
        let contrast_changed = view.high_contrast != contrast;
        view.widget_scroll = view.widget_scroll.min(view.gallery_pages() - 1);
        view.values = values;
        view.high_contrast = contrast;
        view.display = settings.dock_display.clone();
        drop(view);
        if unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
            if contrast_changed {
                self.capture_background(false);
            }
            self.layout();
        }
    }

    pub fn refresh_previews(&self, values: [WidgetView; Widget::ALL.len()]) {
        let mut view = self.view.borrow_mut();
        if view.values != values {
            view.values = values;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    /// The widgets on the library page that is showing, for live data.
    pub fn visible_widget_kinds(&self) -> Vec<Widget> {
        if !self.widgets_visible() {
            return Vec::new();
        }
        self.view
            .borrow()
            .visible_widgets()
            .map(|index| Widget::ALL[index])
            .collect()
    }

    pub fn widgets_visible(&self) -> bool {
        self.view.borrow().page == Page::Widgets && unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    fn control(&self, id: usize) -> HWND {
        self.controls
            .iter()
            .find(|(key, _)| *key == id)
            .expect("control ID registered")
            .1
    }

    fn px(&self, value: i32) -> i32 {
        (value as f32 * self.scale.get()).round() as i32
    }

    fn layout(&self) {
        let state = self.view.borrow().clone();
        let gallery = state.page == Page::Widgets;
        let active_widgets: Vec<_> = state.visible_widgets().collect();
        let font_size = self.px(15);
        if self.edit_font.borrow().0 != font_size {
            let font = Font::new(font_size, 500);
            unsafe {
                SendMessageW(
                    self.control(SEARCH),
                    WM_SETFONT,
                    Some(WPARAM(font.0.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            self.edit_font.replace((font_size, font));
        }
        for &(id, control) in &self.controls {
            let bounds = match id {
                SETTINGS_TAB => Some([24, 72, 242, 36]),
                WIDGETS_TAB => Some([24, 114, 242, 36]),
                CLOSE => Some([CONTENT_WIDTH - 60, 24, 36, 36]),
                SEARCH if gallery => {
                    let [left, top, right, _] = SEARCH_FIELD;
                    Some([left + 34, top + 9, right - left - 44, 20])
                }
                ALL_WIDGETS if gallery => Some([24, 220, 242, 36]),
                PINNED_WIDGETS if gallery => Some([24, 262, 242, 36]),
                FIRST_CATEGORY..=LAST_CATEGORY if gallery => {
                    // Thirteen categories sit in two columns to fit the sidebar.
                    let slot = (id - FIRST_CATEGORY) as i32;
                    Some([24 + 125 * (slot % 2), 312 + 40 * (slot / 2), 117, 34])
                }
                AUTO_WIDTH if !gallery => Some([24, 170, 242, 36]),
                UPDATES if !gallery => Some([24, 214, 242, 36]),
                TOOLS if !gallery => Some([24, 258, 242, 36]),
                CALENDAR if gallery => Some([860, 594, 146, 34]),
                PREVIOUS_PAGE if gallery => Some([397, 594, 90, 34]),
                NEXT_PAGE if gallery => Some([543, 594, 90, 34]),
                10..=15 if !gallery => {
                    let row = (id - 10) as i32 / 2;
                    let x = if id % 2 == 0 { 333 } else { 435 };
                    Some([x, MATERIAL_FIRST_Y + MATERIAL_ROW_GAP * row, 34, 34])
                }
                SAMPLE..=RECENT | AUTO_HIDE | AUTO_HIDE_OVERLAP | CLIPBOARD | HIDE_TASKBAR
                    if !gallery =>
                {
                    let row = behavior_row(id);
                    Some([
                        927,
                        BEHAVIOR_FIRST_Y + BEHAVIOR_ROW_GAP * row as i32,
                        55,
                        27,
                    ])
                }
                THEME..=THEME_END if !gallery => {
                    Some([179 + 102 * (id - THEME) as i32, 148, 96, 34])
                }
                GLASS..=GLASS_END if !gallery => {
                    Some([179 + 102 * (id - GLASS) as i32, 192, 96, 34])
                }
                // "Auto" and "Windows" are named buttons; the fixed colours are dots.
                ACCENT..=ACCENT_END if !gallery => Some(match id - ACCENT {
                    named @ 0..=1 => [281 + 102 * named as i32, 232, 96, 30],
                    dot => [48 + 44 * (dot - 2) as i32, 268, 32, 32],
                }),
                DISPLAY if !gallery => Some([48, 462, 431, 36]),
                EDIT_DOCK if !gallery => Some([551, 462, 208, 36]),
                RESTORE if !gallery => Some([771, 462, 211, 36]),
                30 if !gallery => Some([315, 582, 135, 36]),
                31 if !gallery => Some([456, 582, 150, 36]),
                32 if !gallery => Some([612, 582, 108, 36]),
                TASKBAR if !gallery => Some([24, 582, 164, 36]),
                WALLPAPER if !gallery => Some([842, 582, 164, 36]),
                WIDGET..=WIDGET_END if gallery => active_widgets
                    .iter()
                    .position(|&i| i == id - WIDGET)
                    .map(|slot| {
                        let [x, y, w, h] = gallery_card(slot);
                        [x + w - 84, y + h - 36, 74, 27]
                    }),
                _ => None,
            };
            unsafe {
                if let Some([x, y, w, h]) = bounds {
                    let x = if matches!(
                        id,
                        SETTINGS_TAB
                            | WIDGETS_TAB
                            | ALL_WIDGETS
                            | PINNED_WIDGETS
                            | SEARCH
                            | AUTO_WIDTH
                            | UPDATES
                            | TOOLS
                            | FIRST_CATEGORY..=LAST_CATEGORY
                    ) {
                        x
                    } else {
                        x + SIDEBAR
                    };
                    let _ = MoveWindow(
                        control,
                        self.px(x),
                        self.px(y),
                        self.px(w),
                        self.px(h),
                        false,
                    );
                    if id != SEARCH {
                        let mut caption = label(id, &state);
                        if let WIDGET..=WIDGET_END = id {
                            caption.push(' ');
                            caption.push_str(Widget::ALL[id - WIDGET].name());
                        } else if id == CLOSE {
                            caption = "Close".into();
                        }
                        let caption = wide(&caption);
                        let _ = SetWindowTextW(control, PCWSTR(caption.as_ptr()));
                        let enabled = match id {
                            RESTORE => state.hidden > 0,
                            PREVIOUS_PAGE => state.widget_scroll > 0,
                            NEXT_PAGE => state.widget_scroll + 1 < state.gallery_pages(),
                            _ => true,
                        };
                        let _ = EnableWindow(control, enabled);
                    }
                    let _ = ShowWindow(control, SW_SHOWNA);
                    let _ = InvalidateRect(Some(control), None, false);
                } else {
                    let _ = ShowWindow(control, SW_HIDE);
                }
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn message(&self, message: u32, wp: WPARAM, lp: LPARAM, dock: HWND) -> Option<LRESULT> {
        match message {
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_CLOSE => self.hide(),
            WM_PAINT => {
                crate::panel::paint_buffered(self.hwnd, &self.chrome, |dc| self.paint(dc));
            }
            WM_PRINTCLIENT => self.paint(HDC(wp.0 as *mut _)),
            WM_CTLCOLOREDIT => {
                let palette = Palette::new(self.view.borrow().high_contrast);
                let dc = HDC(wp.0 as *mut _);
                unsafe {
                    SetTextColor(dc, palette.ink);
                    SetBkColor(dc, palette.control);
                }
                let brush = if self.view.borrow().high_contrast {
                    &self.high_edit_brush
                } else if theme::is_dark() {
                    &self.dark_edit_brush
                } else {
                    &self.edit_brush
                };
                return Some(LRESULT(brush.0.0 as isize));
            }
            WM_DRAWITEM if wp.0 != 0 => {
                // The struct belongs to the synchronous WM_DRAWITEM notification.
                self.draw_button(unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) });
                return Some(LRESULT(1));
            }
            WM_COMMAND => {
                let id = wp.0 & 0xffff;
                match id {
                    SETTINGS_TAB | WIDGETS_TAB => {
                        let page = if id == SETTINGS_TAB {
                            Page::Settings
                        } else {
                            Page::Widgets
                        };
                        let changed = self.view.borrow().page != page;
                        if changed && let Some((area, dock_y, scale)) = self.anchor.get() {
                            self.show(page, area, dock_y, scale);
                        }
                    }
                    CLOSE => self.hide(),
                    ALL_WIDGETS | PINNED_WIDGETS | FIRST_CATEGORY..=LAST_CATEGORY => {
                        let mut view = self.view.borrow_mut();
                        view.pinned_only = id == PINNED_WIDGETS;
                        view.category = id
                            .checked_sub(FIRST_CATEGORY)
                            .and_then(|index| CATEGORIES.get(index))
                            .copied();
                        view.widget_scroll = 0;
                        drop(view);
                        self.layout();
                    }
                    PREVIOUS_PAGE | NEXT_PAGE => self.scroll_gallery(id == NEXT_PAGE),
                    SEARCH if wp.0 >> 16 == EN_CHANGE as usize => {
                        let mut text = [0; 128];
                        let len = unsafe { GetWindowTextW(self.control(SEARCH), &mut text) }.max(0)
                            as usize;
                        let mut view = self.view.borrow_mut();
                        view.query = String::from_utf16_lossy(&text[..len]);
                        view.widget_scroll = 0;
                        drop(view);
                        self.layout();
                    }
                    SEARCH => self.invalidate_surface(),
                    _ => send(dock, COMMAND, id),
                }
            }
            WM_TIMER if wp.0 == PREVIEW_TIMER => {
                crate::perf::record_timer(crate::perf::TimerKind::StudioGlass);
                let view = self.view.borrow();
                if view.page == Page::Widgets
                    && self.drag.get().is_none()
                    && self.move_drag.get().is_none()
                {
                    send(dock, COMMAND, 0);
                }
            }
            WM_TIMER if wp.0 == GLASS_TIMER => {
                crate::perf::record_timer(crate::perf::TimerKind::StudioGlass);
                if self.drag.get().is_none() {
                    let dragging = self.glass.borrow().is_dragging();
                    self.capture_background(dragging);
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16;
                if delta != 0 {
                    self.scroll_gallery(delta < 0);
                }
            }
            WM_LBUTTONDOWN => {
                let (x, y) = self.logical_point(lp);
                let view = self.view.borrow();
                if y <= 62 {
                    let bounds = self.bounds.get();
                    self.move_drag.set(Some((
                        cursor(),
                        POINT {
                            x: bounds.left,
                            y: bounds.top,
                        },
                        false,
                    )));
                    unsafe { SetCapture(self.hwnd) };
                } else if view.page == Page::Widgets {
                    let x = x - SIDEBAR;
                    let slot = (0..GALLERY_PAGE_SIZE).find(|&slot| {
                        let [left, top, width, height] = gallery_card(slot);
                        (left..left + width).contains(&x) && (top..top + height).contains(&y)
                    });
                    if let Some(index) = slot.and_then(|i| view.visible_widgets().nth(i)) {
                        self.drag.set(Some((index, cursor())));
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    }
                }
            }
            WM_MOUSEMOVE if self.move_drag.get().is_some() => {
                let Some((pointer, origin, mut moved)) = self.move_drag.get() else {
                    return Some(LRESULT(0));
                };
                let now = cursor();
                let dx = now.x - pointer.x;
                let dy = now.y - pointer.y;
                if !moved && dx.abs().max(dy.abs()) < MOVE_THRESHOLD {
                    return Some(LRESULT(0));
                }
                let was_moved = moved;
                moved = true;
                let previous_bounds = self.bounds.get();
                let width = previous_bounds.right - previous_bounds.left;
                let height = previous_bounds.bottom - previous_bounds.top;
                let monitor = unsafe { MonitorFromPoint(now, MONITOR_DEFAULTTONEAREST) };
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let (mut x, mut y) = (origin.x + dx, origin.y + dy);
                if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
                    x = x.clamp(
                        info.rcWork.left,
                        (info.rcWork.right - width).max(info.rcWork.left),
                    );
                    y = y.clamp(
                        info.rcWork.top,
                        (info.rcWork.bottom - height).max(info.rcWork.top),
                    );
                }
                let next_bounds = RECT {
                    left: x,
                    top: y,
                    right: x + width,
                    bottom: y + height,
                };
                self.bounds.set(next_bounds);
                self.move_drag.set(Some((pointer, origin, moved)));
                if !was_moved {
                    if !self.view.borrow().high_contrast {
                        self.glass.borrow_mut().begin_drag(previous_bounds);
                    }
                    unsafe {
                        let _ =
                            SetTimer(Some(self.hwnd), GLASS_TIMER, glass::DRAG_INTERVAL_MS, None);
                    }
                }
                if next_bounds != previous_bounds {
                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd,
                            None,
                            x,
                            y,
                            0,
                            0,
                            SWP_NOSIZE
                                | SWP_NOZORDER
                                | SWP_NOACTIVATE
                                | SWP_NOREDRAW
                                | SWP_NOSENDCHANGING,
                        );
                    }
                    if self.glass.borrow().drag_ready() {
                        self.capture_background(true);
                    }
                }
            }
            WM_MOUSEMOVE if self.drag.get().is_some() => send(dock, DRAG, 0),
            WM_LBUTTONUP => {
                if let Some((_, _, moved)) = self.move_drag.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.finish_move_drag(moved);
                    return Some(LRESULT(0));
                }
                if let Some((widget, start)) = self.drag.replace(None) {
                    let end = cursor();
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if (end.x - start.x).abs().max((end.y - start.y).abs()) >= self.px(9) {
                        send(dock, DROP, widget);
                    } else {
                        send(dock, DRAG, 1);
                    }
                }
            }
            WM_CAPTURECHANGED => {
                if let Some((_, _, moved)) = self.move_drag.take() {
                    self.finish_move_drag(moved);
                }
                self.drag.set(None);
                send(dock, DRAG, 1);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn scroll_gallery(&self, forward: bool) {
        let mut view = self.view.borrow_mut();
        if view.page != Page::Widgets {
            return;
        }
        let next = if forward {
            (view.widget_scroll + 1).min(view.gallery_pages() - 1)
        } else {
            view.widget_scroll.saturating_sub(1)
        };
        if next != view.widget_scroll {
            view.widget_scroll = next;
            drop(view);
            self.layout();
        }
    }

    fn logical_point(&self, lp: LPARAM) -> (i32, i32) {
        (
            (f32::from(lp.0 as i16) / self.scale.get()) as i32,
            (f32::from((lp.0 >> 16) as i16) / self.scale.get()) as i32,
        )
    }

    fn paint(&self, dc: HDC) {
        let view = self.view.borrow();
        let p = Palette::new(view.high_contrast);
        let s = self.scale.get();
        let (content_width, content_height) = (CONTENT_WIDTH, CONTENT_HEIGHT);
        let surface = Paint { dc, scale: s };
        let glass = self.glass.borrow();
        if let Some(background) = glass.image().filter(|_| !view.high_contrast) {
            unsafe {
                let _ = BitBlt(
                    dc,
                    0,
                    0,
                    background.width,
                    background.height,
                    Some(background.dc),
                    0,
                    0,
                    SRCCOPY,
                );
            }
            // A window full of small text needs a body of its own: over a white
            // page the bare glass has no edge and nothing to read against.
            theme::veil(
                dc,
                surface.rect([0, 0, content_width + SIDEBAR, content_height]),
                theme::skin().surface,
                veil(),
            );
            theme::outline(
                dc,
                surface.rect([0, 0, content_width + SIDEBAR, content_height]),
                (40.0 * s).round() as i32,
                theme::skin().line,
            );
            surface.card([SIDEBAR, 0, SIDEBAR + 1, content_height], 0, p.edge, p.edge);
        } else {
            surface.card(
                [0, 0, content_width + SIDEBAR, content_height],
                0,
                p.background,
                p.background,
            );
        }
        if view.high_contrast || !glass.has_image() {
            surface.card([0, 0, SIDEBAR, content_height], 0, p.header, p.edge);
        }
        drop(glass);
        surface.card([28, 24, 60, 56], 28, p.selected, p.selected);
        surface.icon(
            NavIcon::Brand,
            36,
            32,
            if view.high_contrast {
                p.accent
            } else {
                rgb(255, 255, 255)
            },
        );
        surface.text("GlassDrift", [68, 24, 246, 56], 18, 600, p.ink, DT_LEFT);
        surface.card([24, 160, 266, 161], 0, p.edge, p.edge);
        if view.page == Page::Widgets {
            theme::field(dc, surface.rect(SEARCH_FIELD), self.control(SEARCH), &p, s);
            surface.icon(NavIcon::Search, 34, 181, p.muted);
        }
        let saved = unsafe { SaveDC(dc) };
        unsafe {
            let _ = SetViewportOrgEx(dc, self.px(SIDEBAR), 0, None);
        }
        if view.page == Page::Settings {
            surface.text("Dock settings", [24, 23, 740, 54], 24, 600, p.ink, DT_LEFT);
            surface.text(
                "Changes apply immediately.",
                [24, 58, 740, 80],
                13,
                400,
                p.muted,
                DT_LEFT,
            );
            for bounds in [[24, 96, 503, 520], [527, 96, 1006, 520]] {
                surface.card(bounds, 40, p.card, p.rim);
            }
            surface.text("Appearance", [48, 108, 400, 138], 18, 600, p.ink, DT_LEFT);
            for (name, y) in [("Theme", 148), ("Glass", 192)] {
                surface.text(name, [48, y, 170, y + 34], 14, 400, p.ink, DT_LEFT);
            }
            surface.text(
                "Accent colour",
                [48, 232, 270, 262],
                14,
                400,
                p.ink,
                DT_LEFT,
            );
            surface.card([48, 312, 479, 313], 0, p.edge, p.edge);
            surface.text(
                "Dock behavior",
                [551, 108, 900, 138],
                18,
                600,
                p.ink,
                DT_LEFT,
            );
            for (i, (name, value)) in [
                ("Glass opacity", format!("{}%", view.opacity)),
                ("Glass tint", format!("{}%", view.tint)),
                ("Icon size", format!("{}", view.size)),
            ]
            .into_iter()
            .enumerate()
            {
                let y = MATERIAL_FIRST_Y + MATERIAL_ROW_GAP * i as i32;
                surface.text(name, [48, y, 320, y + 34], 14, 400, p.ink, DT_LEFT);
                surface.text(&value, [369, y, 435, y + 34], 14, 600, p.accent, DT_CENTER);
            }
            for (i, text) in [
                "Sample dock glass",
                "Reduce motion",
                "High contrast",
                "Show recently closed apps",
                "Auto-hide in full-screen apps",
                "Auto-hide when a window covers the dock",
                "Keep clipboard history in memory",
                "Hide the Windows taskbar",
            ]
            .into_iter()
            .enumerate()
            {
                let y = BEHAVIOR_FIRST_Y + BEHAVIOR_ROW_GAP * i as i32;
                surface.text(text, [551, y, 900, y + 27], 14, 400, p.ink, DT_LEFT);
            }
            surface.card([24, 540, 1006, 541], 0, p.edge, p.edge);
            surface.text(
                "QUICK ACCESS SHORTCUT",
                [315, 552, 720, 574],
                12,
                500,
                p.muted,
                DT_CENTER,
            );
        } else {
            surface.text("Widget library", [24, 23, 740, 54], 24, 600, p.ink, DT_LEFT);
            let count = view.matching_widgets().count();
            let pinned = view.widgets.iter().filter(|&&pinned| pinned).count();
            surface.text(
                &format!("{count} widgets · {pinned} on dock"),
                [24, 58, 740, 80],
                13,
                400,
                p.muted,
                DT_LEFT,
            );
            self.paint_gallery(&view, &p, &surface);
        }
        unsafe {
            let _ = RestoreDC(dc, saved);
        }
    }

    fn paint_gallery(&self, view: &View, palette: &Palette, surface: &Paint) {
        let mut visible = view.visible_widgets().enumerate().peekable();
        if visible.peek().is_none() {
            surface.text(
                "No matching widgets",
                [24, 250, 1006, 326],
                20,
                600,
                palette.ink,
                DT_CENTER,
            );
        }
        for (slot, index) in visible {
            let [x, y, w, h] = gallery_card(slot);
            let widget = &view.values[index];
            let pinned = view.widgets[index];
            surface.card(
                [x, y, x + w, y + h],
                30,
                palette.card,
                if pinned { palette.accent } else { palette.edge },
            );
            let [width, height] = widget_tiles::PREVIEW_SIZE;
            let left = x + (w - width) / 2;
            let top = y + 12;
            surface.card(
                [left, top, left + width, top + height],
                26,
                palette.preview,
                palette.edge,
            );
            widget_tiles::preview(
                &mut GalleryTile {
                    surface,
                    origin: [left, top],
                },
                widget,
                view.high_contrast,
            );
            surface.text(
                widget.kind.name(),
                [x + 14, y + 97, x + w - 92, y + 120],
                14,
                600,
                palette.ink,
                DT_LEFT,
            );
            let caption = match widget.kind {
                Widget::ScreenTime => "Tracks while pinned",
                Widget::SystemMonitor => "Live CPU, GPU and RAM",
                kind => kind.category(),
            };
            surface.text(
                caption,
                [x + 14, y + 118, x + w - 92, y + 137],
                11,
                400,
                palette.muted,
                DT_LEFT,
            );
        }
        surface.card([24, 578, 1006, 579], 0, palette.edge, palette.edge);
        surface.text(
            "Drag a tile to the dock or select Add.",
            [24, 594, 384, 628],
            12,
            400,
            palette.muted,
            DT_LEFT,
        );
        surface.text(
            &format!("{} / {}", view.widget_scroll + 1, view.gallery_pages()),
            [487, 594, 543, 628],
            12,
            500,
            palette.muted,
            DT_CENTER,
        );
    }

    fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let v = self.view.borrow();
        let p = Palette::new(v.high_contrast);
        let id = item.CtlID as usize;
        let selected = match id {
            SETTINGS_TAB => v.page == Page::Settings,
            WIDGETS_TAB => v.page == Page::Widgets,
            ALL_WIDGETS => !v.pinned_only && v.category.is_none(),
            FIRST_CATEGORY..=LAST_CATEGORY => v.category == Some(CATEGORIES[id - FIRST_CATEGORY]),
            PINNED_WIDGETS => v.pinned_only,
            SAMPLE..=RECENT | AUTO_HIDE | AUTO_HIDE_OVERLAP | CLIPBOARD | HIDE_TASKBAR => {
                v.toggle(id)
            }
            EDIT_DOCK => v.editing,
            SHORTCUT..=32 => SHORTCUTS[id - SHORTCUT] == v.shortcut,
            WIDGET..=WIDGET_END => !v.widgets[id - WIDGET],
            DISPLAY => false,
            THEME..=THEME_END => APPEARANCES[id - THEME] == v.appearance,
            GLASS..=GLASS_END => FINISHES[id - GLASS] == v.finish,
            ACCENT..=ACCENT_END => crate::accent::CHOICES[id - ACCENT] == v.accent,
            _ => false,
        };
        self.draw_shell_button(item, &v, &p, selected);
    }

    fn draw_shell_button(
        &self,
        item: &DRAWITEMSTRUCT,
        view: &View,
        palette: &Palette,
        selected: bool,
    ) {
        let id = item.CtlID as usize;
        let r = item.rcItem;
        let bounds = [r.left, r.top, r.right, r.bottom];
        let surface = Paint {
            dc: item.hDC,
            scale: 1.0,
        };
        if view.high_contrast || !self.copy_shell_background(item) {
            surface.card(bounds, 0, palette.background, palette.background);
        }

        let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
        let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
        if matches!(
            id,
            SAMPLE..=RECENT | AUTO_HIDE | AUTO_HIDE_OVERLAP | CLIPBOARD | HIDE_TASKBAR
        ) {
            let height = r.bottom - r.top;
            theme::round(
                item.hDC,
                r,
                height,
                if selected {
                    palette.accent
                } else {
                    palette.track
                },
                if focused { palette.ink } else { palette.edge },
                if focused { self.px(2) } else { 1 },
            );
            let inset = self.px(4).max(2);
            let size = height - inset * 2;
            let left = if selected {
                r.right - inset - size
            } else {
                r.left + inset
            };
            let knob = RECT {
                left,
                top: r.top + inset,
                right: left + size,
                bottom: r.top + inset + size,
            };
            let color = if view.high_contrast {
                if selected { rgb(0, 0, 0) } else { palette.ink }
            } else {
                palette.control
            };
            theme::round(item.hDC, knob, size, color, color, 1);
            return;
        }
        if (ACCENT + 2..=ACCENT_END).contains(&id) {
            let choice = crate::accent::CHOICES[id - ACCENT];
            let [red, green, blue] = crate::accent::resolve(choice);
            let color = rgb(red.into(), green.into(), blue.into());
            let side = (r.right - r.left).min(r.bottom - r.top);
            if selected || focused {
                let ring = if selected {
                    palette.ink
                } else {
                    palette.accent
                };
                theme::round(item.hDC, r, side, palette.card, ring, self.px(2));
            }
            let inset = self.px(4);
            let dot = RECT {
                left: r.left + inset,
                top: r.top + inset,
                right: r.right - inset,
                bottom: r.bottom - inset,
            };
            theme::round(item.hDC, dot, side - inset * 2, color, color, 1);
            return;
        }
        let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
        let fill = match (selected, pressed, view.high_contrast) {
            (true, _, _) => palette.selected,
            (false, true, _) => palette.preview,
            (false, false, _) => palette.control,
        };
        let edge = if focused {
            palette.accent
        } else if selected {
            fill
        } else {
            palette.rim
        };
        surface.card(bounds, r.bottom - r.top, fill, edge);
        let ink = if selected {
            rgb(255, 255, 255)
        } else if disabled {
            palette.muted
        } else {
            palette.ink
        };
        let caption = label(id, view);
        let icon = match id {
            SETTINGS_TAB => Some(NavIcon::Settings),
            WIDGETS_TAB => Some(NavIcon::Apps),
            AUTO_WIDTH => Some(NavIcon::Fit),
            DISPLAY => Some(NavIcon::Display),
            CLOSE => Some(NavIcon::Close),
            _ => None,
        };
        if let Some(icon) = icon {
            let nav = matches!(id, SETTINGS_TAB | WIDGETS_TAB);
            let icon_size = self.px(16);
            let gap = self.px(8);
            let x = if nav {
                r.left + self.px(16)
            } else {
                let text_width = surface.text_width(&caption, self.px(14), 500);
                ((r.left + r.right - icon_size - gap - text_width) / 2).max(r.left + gap)
            };
            let y = (r.top + r.bottom - icon_size) / 2;
            let icon_ink = if selected || matches!(id, AUTO_WIDTH | CLOSE) {
                ink
            } else {
                palette.accent
            };
            Paint {
                dc: item.hDC,
                scale: self.scale.get(),
            }
            .icon_at(icon, x, y, icon_ink);
            if id != CLOSE {
                surface.text(
                    &caption,
                    [x + icon_size + gap, r.top, r.right - gap, r.bottom],
                    self.px(14),
                    if selected { 600 } else { 500 },
                    ink,
                    DT_LEFT,
                );
            }
        } else if (SHORTCUT..=32).contains(&id) {
            surface.text(
                &caption,
                bounds,
                self.px(theme::CAPTION),
                if selected { 600 } else { 400 },
                ink,
                DT_CENTER,
            );
        } else if matches!(
            id,
            ALL_WIDGETS | PINNED_WIDGETS | FIRST_CATEGORY..=LAST_CATEGORY
        ) {
            surface.text(
                &caption,
                [r.left + self.px(16), r.top, r.right - self.px(8), r.bottom],
                self.px(theme::BODY),
                if selected { 600 } else { 400 },
                ink,
                DT_LEFT,
            );
        } else {
            let size = match id {
                10..=15 => 18,
                _ => 14,
            };
            surface.text(&caption, bounds, self.px(size), 500, ink, DT_CENTER);
        }
    }

    fn copy_shell_background(&self, item: &DRAWITEMSTRUCT) -> bool {
        let background = self.chrome.borrow();
        let Some(background) = background.as_ref() else {
            return false;
        };
        let mut window = RECT::default();
        unsafe {
            if GetWindowRect(item.hwndItem, &mut window).is_err() {
                return false;
            }
            let mut origin = POINT {
                x: window.left,
                y: window.top,
            };
            if !ScreenToClient(self.hwnd, &mut origin).as_bool() {
                return false;
            }
            let r = item.rcItem;
            BitBlt(
                item.hDC,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(background.dc),
                origin.x + r.left,
                origin.y + r.top,
                SRCCOPY,
            )
            .is_ok()
        }
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

const DIALOG_INPUT: u16 = 102;
const DIALOG_INPUT_LIMIT: usize = 8_192;

struct GlassDialog {
    /// Whether to stand on glass, and the glass once taken.
    glass: bool,
    behind: Option<Dib>,
    palette: Palette,
    background: Brush,
    field: Brush,
    input: Option<String>,
    title_font: Option<Font>,
}

pub fn show_notice(owner: HWND, title: &str, message: &str) {
    let _ = show_dialog(owner, title, message, None, false, false);
}

pub fn prompt(owner: HWND, title: &str, label: &str, current: &str) -> Option<String> {
    show_dialog(owner, title, label, Some(current), false, false)
}

pub fn prompt_secret(owner: HWND, title: &str, label: &str) -> Option<String> {
    show_dialog(owner, title, label, Some(""), true, false)
}

/// A prompt that stays above other windows, for steps followed in a browser.
pub fn prompt_on_top(owner: HWND, title: &str, steps: &str) -> Option<String> {
    show_dialog(owner, title, steps, Some(""), false, true)
}

fn show_dialog(
    owner: HWND,
    title: &str,
    message: &str,
    input: Option<&str>,
    secret: bool,
    on_top: bool,
) -> Option<String> {
    const TITLE: u16 = 100;
    const BODY: u16 = 101;
    // Dialog units: about 4 per average character and 8 per line.
    let lines: usize = message
        .lines()
        .map(|line| line.chars().count().div_ceil(54).max(1))
        .sum();
    let body = (lines.clamp(2, 20) * 9) as u16;
    let mut controls = vec![(TITLE, 0x82, 0, [16, 11, 260, 16], title)];
    let height = if let Some(current) = input {
        let mut input_style = WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
        if secret {
            input_style |= ES_PASSWORD as u32;
        }
        controls.extend([
            (BODY, 0x82, 0, [16, 31, 256, body.max(26)], message),
            (
                DIALOG_INPUT,
                0x81,
                input_style,
                [23, 40 + body.max(26), 242, 10],
                current,
            ),
            (
                IDCANCEL.0 as u16,
                0x80,
                WS_TABSTOP.0 | BS_OWNERDRAW as u32,
                [150, 64 + body.max(26), 60, 18],
                "Cancel",
            ),
            (
                IDOK.0 as u16,
                0x80,
                WS_TABSTOP.0 | BS_OWNERDRAW as u32,
                [216, 64 + body.max(26), 60, 18],
                "Save",
            ),
        ]);
        92 + body.max(26)
    } else {
        controls.extend([
            (
                BODY,
                0x81,
                (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
                [16, 30, 256, body],
                message,
            ),
            (
                IDOK.0 as u16,
                0x80,
                WS_TABSTOP.0 | BS_OWNERDRAW as u32,
                [216, 38 + body, 60, 18],
                "OK",
            ),
        ]);
        66 + body
    };
    let topmost = if on_top { DS_SYSMODAL } else { 0 };
    let style = (DS_CENTER | DS_SETFONT | topmost) as u32 | WS_POPUP.0;
    let mut words = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        controls.len() as u16,
        0,
        0,
        292,
        height,
        0,
        0,
    ];
    words.extend(wide(title));
    words.push(10);
    words.extend(unsafe { theme::FONT_FACE.as_wide() });
    words.push(0);

    for (id, class, style, rect, text) in controls {
        if words.len() % 2 != 0 {
            words.push(0);
        }
        let style = style | WS_CHILD.0 | WS_VISIBLE.0;
        words.extend([style as u16, (style >> 16) as u16, 0, 0]);
        words.extend(rect);
        words.extend([id, 0xffff, class]);
        words.extend(wide(text));
        words.push(0);
    }
    let template: Vec<u32> = words
        .chunks(2)
        .map(|pair| u32::from(pair[0]) | (u32::from(*pair.get(1).unwrap_or(&0)) << 16))
        .collect();
    let palette = Palette::current();
    let mut state = GlassDialog {
        glass: input.is_some(),
        behind: None,
        background: Brush(unsafe { CreateSolidBrush(palette.card) }),
        field: Brush(unsafe { CreateSolidBrush(palette.control) }),
        palette,
        input: input.map(str::to_owned),
        title_font: None,
    };
    let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }.ok()?;
    let result = unsafe {
        DialogBoxIndirectParamW(
            Some(instance.into()),
            template.as_ptr().cast(),
            Some(owner),
            Some(notice_proc),
            LPARAM(&mut state as *mut GlassDialog as isize),
        )
    };
    (result == IDOK.0 as isize).then_some(state.input).flatten()
}

/// The desktop the dialog is about to cover, as glass. Taken before it shows.
#[cfg(not(test))]
fn dialog_glass(window: HWND) -> Option<Dib> {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    let mut area = RECT::default();
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetWindowRect(window, &mut area).ok()?;
        GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .ok()
        .ok()?;
    }
    let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(window) } as f32 / 96.0;
    theme::glass_image(area, monitor.rcMonitor, scale, 8.0)
}

/// Pictures made by tests stand on the drawn wallpaper, never on the screen.
#[cfg(test)]
fn dialog_glass(window: HWND) -> Option<Dib> {
    let mut client = RECT::default();
    unsafe { GetClientRect(window, &mut client) }.ok()?;
    let mut image = Dib::new(client.right, client.bottom).ok()?;
    crate::glass::stage::glass(
        &mut image,
        [40, 30],
        [client.right + 80, client.bottom + 60],
        12.0,
    );
    Some(image)
}

/// Copies the glass under `child` into its own surface.
unsafe fn glass_under(behind: &Dib, window: HWND, child: HWND, dc: HDC) {
    let mut bounds = RECT::default();
    unsafe {
        if GetWindowRect(child, &mut bounds).is_err() {
            return;
        }
        let mut corner = POINT {
            x: bounds.left,
            y: bounds.top,
        };
        let _ = ScreenToClient(window, &mut corner);
        let _ = BitBlt(
            dc,
            0,
            0,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            Some(behind.dc),
            corner.x,
            corner.y,
            SRCCOPY,
        );
    }
}

fn paint_dialog(window: HWND, dc: HDC, dialog: &GlassDialog) {
    let palette = &dialog.palette;
    let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(window) } as f32 / 96.0;
    let px = |value: f32| (value * scale).round() as i32;
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut client);
        if let Some(behind) = &dialog.behind {
            let _ = BitBlt(
                dc,
                0,
                0,
                client.right,
                client.bottom,
                Some(behind.dc),
                0,
                0,
                SRCCOPY,
            );
        } else {
            let brush = Brush(CreateSolidBrush(palette.card));
            FillRect(dc, &client, brush.0);
        }
        let Ok(edit) = GetDlgItem(Some(window), i32::from(DIALOG_INPUT)) else {
            return;
        };
        let mut bounds = RECT::default();
        if GetWindowRect(edit, &mut bounds).is_err() {
            return;
        }
        let mut corners = [
            POINT {
                x: bounds.left,
                y: bounds.top,
            },
            POINT {
                x: bounds.right,
                y: bounds.bottom,
            },
        ];
        for corner in &mut corners {
            let _ = ScreenToClient(window, corner);
        }
        let frame = RECT {
            left: corners[0].x - px(12.0),
            top: corners[0].y - px(9.0),
            right: corners[1].x + px(12.0),
            bottom: corners[1].y + px(9.0),
        };
        theme::field(dc, frame, edit, palette, scale);
    }
}

unsafe extern "system" fn notice_proc(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        if message == WM_INITDIALOG {
            SetWindowLongPtrW(window, GWLP_USERDATA, lp.0);
            theme::round_window(window, &Palette::current());
            if let Some(dialog) = (lp.0 as *mut GlassDialog).as_mut()
                && let Ok(title) = GetDlgItem(Some(window), 100)
            {
                let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(window) as i32;
                let font = Font::new(theme::SECTION * dpi / 96, 600);
                SendMessageW(title, WM_SETFONT, Some(WPARAM(font.0.0 as usize)), None);
                dialog.title_font = Some(font);
            }
            if let Some(dialog) = (lp.0 as *mut GlassDialog).as_mut()
                && dialog.glass
                && theme::liquid_glass(&dialog.palette)
            {
                dialog.behind = dialog_glass(window);
                if let Some(behind) = &dialog.behind {
                    theme::veil(
                        behind.dc,
                        RECT {
                            left: 0,
                            top: 0,
                            right: behind.width,
                            bottom: behind.height,
                        },
                        theme::channels(dialog.palette.card),
                        0.45,
                    );
                }
            }
            SendMessageW(window, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
            if let Ok(edit) = GetDlgItem(Some(window), i32::from(DIALOG_INPUT)) {
                theme::style_edit(edit, PCWSTR::null());
                SendMessageW(edit, EM_LIMITTEXT, Some(WPARAM(DIALOG_INPUT_LIMIT)), None);
                SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                let _ = SetFocus(Some(edit));
                return 0;
            }
            if let Ok(ok) = GetDlgItem(Some(window), IDOK.0) {
                let _ = SetFocus(Some(ok));
                return 0;
            }
            return 1;
        }
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut GlassDialog;
        let Some(dialog) = state.as_ref() else {
            return 0;
        };
        let palette = &dialog.palette;
        match message {
            WM_ERASEBKGND => {
                paint_dialog(window, HDC(wp.0 as *mut _), dialog);
                1
            }
            WM_NCHITTEST => {
                // The borderless dialog moves by its background.
                SetWindowLongPtrW(window, WINDOW_LONG_PTR_INDEX(0), HTCAPTION as isize);
                1
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                let dc = HDC(wp.0 as *mut _);
                SetTextColor(dc, palette.ink);
                if message == WM_CTLCOLOREDIT {
                    SetBkColor(dc, palette.control);
                    dialog.field.0.0 as isize
                } else if let Some(behind) = &dialog.behind
                    && message == WM_CTLCOLORSTATIC
                {
                    glass_under(behind, window, HWND(lp.0 as *mut _), dc);
                    SetBkMode(dc, TRANSPARENT);
                    GetStockObject(NULL_BRUSH).0 as isize
                } else {
                    SetBkColor(dc, palette.card);
                    dialog.background.0.0 as isize
                }
            }
            WM_DRAWITEM if matches!(wp.0, 1 | 2) && lp.0 != 0 => {
                let item = &*(lp.0 as *const DRAWITEMSTRUCT);
                let scale = windows::Win32::UI::HiDpi::GetDpiForWindow(window) as f32 / 96.0;
                let paint = Paint {
                    dc: item.hDC,
                    scale: 1.0,
                };
                let rect = item.rcItem;
                let bounds = [rect.left, rect.top, rect.right, rect.bottom];
                let primary = wp.0 == IDOK.0 as usize;
                let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
                let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
                let fill = match (primary, pressed) {
                    (true, _) => palette.selected,
                    (false, true) => palette.preview,
                    (false, false) => palette.control,
                };
                if let Some(behind) = &dialog.behind {
                    glass_under(behind, window, item.hwndItem, item.hDC);
                } else {
                    paint.card(bounds, 0, palette.card, palette.card);
                }
                theme::round(
                    item.hDC,
                    rect,
                    rect.bottom - rect.top,
                    fill,
                    if focused {
                        palette.accent
                    } else if primary {
                        fill
                    } else {
                        palette.edge
                    },
                    if focused {
                        (2.0 * scale).round() as i32
                    } else {
                        1
                    },
                );
                paint.text(
                    if !primary {
                        "Cancel"
                    } else if dialog.input.is_some() {
                        "Save"
                    } else {
                        "OK"
                    },
                    bounds,
                    (14.0 * scale).round() as i32,
                    600,
                    if primary {
                        rgb(255, 255, 255)
                    } else {
                        palette.ink
                    },
                    DT_CENTER,
                );
                1
            }
            WM_COMMAND if wp.0 & 0xffff == usize::from(DIALOG_INPUT) => {
                let _ = InvalidateRect(Some(window), None, true);
                1
            }
            WM_COMMAND if matches!(wp.0 as i32 & 0xffff, 1 | 2) => {
                let command = wp.0 as i32 & 0xffff;
                if command == IDOK.0
                    && let Ok(edit) = GetDlgItem(Some(window), i32::from(DIALOG_INPUT))
                {
                    let mut units = vec![
                        0;
                        (GetWindowTextLengthW(edit).max(0) as usize)
                            .min(DIALOG_INPUT_LIMIT)
                            + 1
                    ];
                    let length = GetWindowTextW(edit, &mut units);
                    (*state).input = Some(String::from_utf16_lossy(&units[..length as usize]));
                }
                let _ = EndDialog(window, command as isize);
                1
            }
            WM_CLOSE => {
                let _ = EndDialog(window, 0);
                1
            }
            _ => 0,
        }
    }
}

pub fn tooltip_colors(contrast: bool) -> (COLORREF, COLORREF) {
    let palette = Palette::new(contrast);
    (palette.card, palette.ink)
}

pub const SHORTCUTS: [Shortcut; 3] = [
    Shortcut::CtrlAltSpace,
    Shortcut::CtrlShiftSpace,
    Shortcut::CtrlAltK,
];

fn label(id: usize, v: &View) -> String {
    match id {
        SETTINGS_TAB => "Dock Settings",
        WIDGETS_TAB => "All Widgets",
        CLOSE => "×",
        ALL_WIDGETS => "All widgets",
        PINNED_WIDGETS => "On dock",
        FIRST_CATEGORY..=LAST_CATEGORY => CATEGORIES[id - FIRST_CATEGORY],
        PREVIOUS_PAGE => "Previous",
        NEXT_PAGE => "Next",
        10 | 12 | 14 => "−",
        11 | 13 | 15 => "+",
        SAMPLE..=RECENT | AUTO_HIDE | AUTO_HIDE_OVERLAP | CLIPBOARD | HIDE_TASKBAR => {
            if v.toggle(id) { "On" } else { "Off" }
        }
        EDIT_DOCK => {
            if v.editing {
                "Done editing"
            } else {
                "Edit dock"
            }
        }
        RESTORE if v.hidden == 0 => "No hidden apps",
        RESTORE => return format!("Restore hidden apps ({})", v.hidden),
        SHORTCUT..=32 => SHORTCUTS[id - SHORTCUT].label(),
        TASKBAR => "Windows taskbar",
        WALLPAPER => "Photo wallpaper",
        AUTO_WIDTH => "Fit width to apps",
        UPDATES => "Check for updates",
        TOOLS => "Backup & Shortcuts",
        DISPLAY if v.display == "all" => "Display: All screens",
        THEME..=THEME_END => ["System", "Light", "Dark"][id - THEME],
        GLASS..=GLASS_END => ["Liquid", "Frosted", "Solid"][id - GLASS],
        ACCENT..=ACCENT_END => match crate::accent::CHOICES[id - ACCENT] {
            "" => "Auto",
            "windows" => "Windows",
            hex => return format!("Accent {hex}"),
        },
        DISPLAY if v.display == "primary" => "Display: Primary screen",
        DISPLAY => return format!("Display: {}", v.display.trim_start_matches("monitor:")),
        CALENDAR => "Open calendar",
        WIDGET..=WIDGET_END if !v.widgets[id - WIDGET] => "Add",
        WIDGET..=WIDGET_END => {
            if v.widgets[id - WIDGET] {
                "Remove"
            } else {
                "Add to dock"
            }
        }
        _ => "",
    }
    .into()
}

fn gallery_card(slot: usize) -> [i32; 4] {
    let col = (slot % GALLERY_COLUMNS) as i32;
    let row = (slot / GALLERY_COLUMNS) as i32;
    [
        24 + col * (GALLERY_CARD_WIDTH + 14),
        104 + row * (GALLERY_CARD_HEIGHT + 14),
        GALLERY_CARD_WIDTH,
        GALLERY_CARD_HEIGHT,
    ]
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
fn send(dock: HWND, msg: u32, value: usize) {
    unsafe {
        let _ = PostMessageW(Some(dock), msg, WPARAM(value), LPARAM(0));
    }
}
enum NavIcon {
    Brand,
    Settings,
    Apps,
    Fit,
    Display,
    Close,
    Search,
}

struct Paint {
    dc: HDC,
    scale: f32,
}
impl Paint {
    fn icon(&self, icon: NavIcon, x: i32, y: i32, color: COLORREF) {
        self.icon_at(
            icon,
            (x as f32 * self.scale).round() as i32,
            (y as f32 * self.scale).round() as i32,
            color,
        );
    }

    fn icon_at(&self, icon: NavIcon, x: i32, y: i32, color: COLORREF) {
        let px = |value: i32| (value as f32 * self.scale).round() as i32;
        let line = |points: &[[i32; 2]]| {
            let mut actual = [POINT::default(); 5];
            for (point, &[dx, dy]) in actual.iter_mut().zip(points) {
                *point = POINT {
                    x: x + px(dx),
                    y: y + px(dy),
                };
            }
            unsafe {
                let _ = Polyline(self.dc, &actual[..points.len()]);
            }
        };
        unsafe {
            let pen = CreatePen(PS_SOLID, px(1).max(1), color);
            let old = SelectObject(self.dc, pen.into());
            match icon {
                NavIcon::Brand => {
                    for offset in [4, 7, 10, 13] {
                        line(&[[3, offset], [14, offset]]);
                        line(&[[offset, 3], [offset, 14]]);
                    }
                }
                NavIcon::Settings => {
                    for (y, knob) in [(4, 6), (8, 11), (12, 7)] {
                        line(&[[2, y], [14, y]]);
                        line(&[[knob, y - 2], [knob, y + 2]]);
                    }
                }
                NavIcon::Apps => {
                    for dy in [4, 8, 12] {
                        for dx in [4, 8, 12] {
                            line(&[[dx, dy], [dx + 2, dy]]);
                        }
                    }
                }
                NavIcon::Fit => {
                    line(&[[5, 3], [2, 3], [2, 6]]);
                    line(&[[11, 3], [14, 3], [14, 6]]);
                    line(&[[2, 10], [2, 13], [5, 13]]);
                    line(&[[14, 10], [14, 13], [11, 13]]);
                    line(&[[5, 6], [11, 6], [11, 10], [5, 10], [5, 6]]);
                }
                NavIcon::Display => {
                    line(&[[2, 3], [14, 3], [14, 11], [2, 11], [2, 3]]);
                    line(&[[8, 11], [8, 14]]);
                    line(&[[5, 14], [11, 14]]);
                }
                NavIcon::Search => {
                    line(&[[4, 2], [8, 2], [11, 5], [11, 8], [8, 11]]);
                    line(&[[8, 11], [4, 11], [2, 8], [2, 5], [4, 2]]);
                    line(&[[10, 10], [14, 14]]);
                }
                NavIcon::Close => {
                    line(&[[4, 4], [12, 12]]);
                    line(&[[12, 4], [4, 12]]);
                }
            }
            SelectObject(self.dc, old);
            let _ = DeleteObject(pen.into());
        }
    }

    fn rect(&self, [x, y, w, h]: [i32; 4]) -> RECT {
        let s = |n| (n as f32 * self.scale).round() as i32;
        RECT {
            left: s(x),
            top: s(y),
            right: s(w),
            bottom: s(h),
        }
    }
    fn card(&self, bounds: [i32; 4], corner: i32, color: COLORREF, outline: COLORREF) {
        let r = self.rect(bounds);
        if corner == 0 {
            unsafe {
                let brush = Brush(CreateSolidBrush(color));
                FillRect(self.dc, &r, brush.0);
            }
            return;
        }
        let diameter = (corner as f32 * self.scale).round() as i32;
        theme::round(self.dc, r, diameter, color, outline, 1);
    }
    fn text(
        &self,
        value: &str,
        bounds: [i32; 4],
        size: i32,
        weight: i32,
        color: COLORREF,
        alignment: DRAW_TEXT_FORMAT,
    ) {
        self.draw_text(
            value,
            bounds,
            Font::new(self.scaled(size), weight),
            color,
            alignment,
        );
    }

    fn text_width(&self, value: &str, size: i32, weight: i32) -> i32 {
        let units = wide(value);
        let font = Font::new(self.scaled(size), weight);
        let mut extent = SIZE::default();
        unsafe {
            let old = SelectObject(self.dc, font.0.into());
            let _ = GetTextExtentPoint32W(self.dc, &units[..units.len() - 1], &mut extent);
            SelectObject(self.dc, old);
        }
        extent.cx
    }

    fn scaled(&self, size: i32) -> i32 {
        (self.scale * size as f32).round() as i32
    }

    fn draw_text(
        &self,
        value: &str,
        bounds: [i32; 4],
        font: Font,
        color: COLORREF,
        alignment: DRAW_TEXT_FORMAT,
    ) {
        if value.is_empty() {
            return;
        }
        let mut units = wide(value);
        let len = units.len() - 1;
        let mut r = self.rect(bounds);
        unsafe {
            let old = SelectObject(self.dc, font.0.into());
            SetTextColor(self.dc, color);
            SetBkMode(self.dc, TRANSPARENT);
            crate::theme::draw_text(
                self.dc,
                &mut units[..len],
                &mut r,
                alignment | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(self.dc, old);
        }
    }
}
/// Alpha blends a square premultiplied image into the middle of `rect`.
pub(crate) fn draw_sprite(
    dc: HDC,
    rect: RECT,
    render: impl FnOnce(i32) -> Option<std::rc::Rc<[u32]>>,
) {
    let size = (rect.right - rect.left).min(rect.bottom - rect.top);
    let Some(pixels) = render(size) else {
        return;
    };
    let Ok(mut bitmap) = Dib::new(size, size) else {
        return;
    };
    bitmap.pixels().copy_from_slice(&pixels);
    unsafe {
        let _ = AlphaBlend(
            dc,
            (rect.left + rect.right - size) / 2,
            (rect.top + rect.bottom - size) / 2,
            size,
            size,
            bitmap.dc,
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

struct GalleryTile<'a> {
    surface: &'a Paint,
    origin: [i32; 2],
}

impl GalleryTile<'_> {
    fn bounds(&self, [l, t, r, b]: [i32; 4]) -> [i32; 4] {
        let [x, y] = self.origin;
        [l + x, t + y, r + x, b + y]
    }
}

impl TileCanvas for GalleryTile<'_> {
    fn fill(&mut self, rect: [i32; 4], radius: i32, [r, g, b]: [u8; 3]) {
        let color = rgb(r.into(), g.into(), b.into());
        self.surface
            .card(self.bounds(rect), radius * 2, color, color);
    }

    fn outline(&mut self, rect: [i32; 4], radius: i32, width: i32, [r, g, b]: [u8; 3]) {
        let rect = self.surface.rect(self.bounds(rect));
        let diam = self.surface.scaled(radius * 2).max(0);
        unsafe {
            let pen = CreatePen(
                PS_SOLID,
                self.surface.scaled(width).max(1),
                rgb(r.into(), g.into(), b.into()),
            );
            let old_pen = SelectObject(self.surface.dc, pen.into());
            let old_brush = SelectObject(self.surface.dc, GetStockObject(NULL_BRUSH));
            let _ = RoundRect(
                self.surface.dc,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                diam,
                diam,
            );
            SelectObject(self.surface.dc, old_brush);
            SelectObject(self.surface.dc, old_pen);
            let _ = DeleteObject(pen.into());
        }
    }

    fn icon(&mut self, icon: WidgetIcon, rect: [i32; 4], ink: [u8; 3]) {
        let rect = self.surface.rect(self.bounds(rect));
        draw_sprite(self.surface.dc, rect, |size| {
            widget_icons::pixels(icon, size, ink)
        });
    }

    fn dancer(&mut self, dancer: widget_icons::Dancer, rect: [i32; 4]) {
        let rect = self.surface.rect(self.bounds(rect));
        draw_sprite(self.surface.dc, rect, |size| {
            widget_icons::dancer(dancer, size)
        });
    }

    fn stroke(&mut self, [x, y]: [i32; 2], [u, v]: [i32; 2], width: i32, [r, g, b]: [u8; 3]) {
        let rect = self.surface.rect(self.bounds([x, y, u, v]));
        unsafe {
            let pen = CreatePen(
                PS_SOLID,
                self.surface.scaled(width).max(1),
                rgb(r.into(), g.into(), b.into()),
            );
            let old = SelectObject(self.surface.dc, pen.into());
            let _ = Polyline(
                self.surface.dc,
                &[
                    POINT {
                        x: rect.left,
                        y: rect.top,
                    },
                    POINT {
                        x: rect.right,
                        y: rect.bottom,
                    },
                ],
            );
            SelectObject(self.surface.dc, old);
            let _ = DeleteObject(pen.into());
        }
    }

    fn caption(&mut self, text: &str, rect: [i32; 4], size: i32, [r, g, b]: [u8; 3], bold: bool) {
        self.surface.text(
            text,
            self.bounds(rect),
            size,
            if bold { 700 } else { 400 },
            rgb(r.into(), g.into(), b.into()),
            DT_CENTER,
        );
    }

    fn left_caption(
        &mut self,
        text: &str,
        rect: [i32; 4],
        size: i32,
        [r, g, b]: [u8; 3],
        bold: bool,
    ) {
        self.surface.text(
            text,
            self.bounds(rect),
            size,
            if bold { 700 } else { 400 },
            rgb(r.into(), g.into(), b.into()),
            DT_LEFT,
        );
    }

    fn right_caption(
        &mut self,
        text: &str,
        rect: [i32; 4],
        size: i32,
        [r, g, b]: [u8; 3],
        bold: bool,
    ) {
        self.surface.text(
            text,
            self.bounds(rect),
            size,
            if bold { 700 } else { 400 },
            rgb(r.into(), g.into(), b.into()),
            DT_RIGHT,
        );
    }
}

struct Font(HFONT);
impl Font {
    fn new(size: i32, weight: i32) -> Self {
        Self(theme::font(-size, weight))
    }
}
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
struct Brush(HBRUSH);
impl Drop for Brush {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

#[cfg(test)]
mod widget_render_tests {
    use super::*;
    use crate::ai_usage::Metric;
    use crate::local_metrics::ResourceUsage;
    use std::io::BufWriter;

    unsafe extern "system" fn inert(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    /// Lays the settings window out without showing it, checks that no two
    /// controls overlap, and writes a picture when GLASSDRIFT_PREVIEWS is set.
    #[test]
    fn settings_controls_never_overlap() {
        theme::register_fonts();
        let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) };
        let studio = Studio::new(instance.unwrap().into(), HWND::default(), Some(inert)).unwrap();
        let widgets = Widgets::default();
        let values =
            Widget::ALL.map(|kind| widgets.view(kind, Visualizer::Off, Default::default()));
        let settings = Settings::default();
        studio.sync(&settings, values, false, false);
        studio.layout();

        let mut window = RECT::default();
        unsafe { GetWindowRect(studio.hwnd, &mut window) }.unwrap();
        let shown: Vec<(usize, HWND, RECT)> = studio
            .controls
            .iter()
            .filter(|(_, control)| unsafe {
                GetWindowLongW(*control, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0
            })
            .map(|&(id, control)| {
                let mut r = RECT::default();
                unsafe { GetWindowRect(control, &mut r) }.unwrap();
                r.left -= window.left;
                r.right -= window.left;
                r.top -= window.top;
                r.bottom -= window.top;
                (id, control, r)
            })
            .collect();
        assert!(!shown.is_empty());
        for (i, (id, _, a)) in shown.iter().enumerate() {
            assert!(a.bottom <= CONTENT_HEIGHT, "control {id} leaves the window");
            for (other, _, b) in &shown[i + 1..] {
                assert!(
                    a.right <= b.left
                        || b.right <= a.left
                        || a.bottom <= b.top
                        || b.bottom <= a.top,
                    "controls {id} and {other} overlap"
                );
            }
        }

        if let Some(folder) = std::env::var_os("GLASSDRIFT_PREVIEWS") {
            picture(&studio, &std::path::Path::new(&folder).join("settings.png"));
        }
        unsafe {
            let _ = DestroyWindow(studio.hwnd);
        }
    }

    /// Paints the hidden settings window and its buttons into a PNG.
    fn picture(studio: &Studio, path: &std::path::Path) {
        let mut window = RECT::default();
        unsafe { GetWindowRect(studio.hwnd, &mut window) }.unwrap();
        let (width, height) = (CONTENT_WIDTH + SIDEBAR, CONTENT_HEIGHT);
        let mut page = Dib::new(width, height).unwrap();
        // The glass the live window would have captured, over the README's wallpaper.
        let canvas = [width + 80, height + 60];
        let mut behind = Dib::new(width, height).unwrap();
        crate::glass::stage::glass(&mut behind, [40, 30], canvas, 24.0);
        studio.glass.borrow_mut().show_image(behind);
        studio.paint(page.dc);
        let mut chrome = Dib::new(width, height).unwrap();
        unsafe {
            let _ = GdiFlush();
        }
        chrome.pixels().copy_from_slice(page.pixels());
        studio.chrome.replace(Some(chrome));
        for &(id, control) in &studio.controls {
            let mut r = RECT::default();
            unsafe {
                if GetWindowLongW(control, GWL_STYLE) as u32 & WS_VISIBLE.0 == 0 {
                    continue;
                }
                GetWindowRect(control, &mut r).unwrap();
                let _ = SetViewportOrgEx(page.dc, r.left - window.left, r.top - window.top, None);
            }
            studio.draw_button(&DRAWITEMSTRUCT {
                CtlID: id as u32,
                hwndItem: control,
                hDC: page.dc,
                rcItem: RECT {
                    left: 0,
                    top: 0,
                    right: r.right - r.left,
                    bottom: r.bottom - r.top,
                },
                ..Default::default()
            });
        }
        unsafe {
            let _ = SetViewportOrgEx(page.dc, 0, 0, None);
            let _ = GdiFlush();
        }
        crate::glass::stage::save(path, page.pixels(), [width, height], [40, 30], canvas, 24.0);
    }

    #[test]
    #[ignore = "renders README frames from default settings; run with --test-threads=1"]
    fn render_readme_frames() {
        use crate::settings::Appearance::{Dark, Light};
        theme::register_fonts();
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) };
        let studio = Studio::new(instance.unwrap().into(), HWND::default(), Some(inert)).unwrap();
        let widgets = Widgets::default();
        let looks = [
            (Dark, "#7aa2f7"),
            (Dark, "#a78bfa"),
            (Dark, "#f472b6"),
            (Dark, "#4ade80"),
            (Light, "#fb923c"),
            (Light, "#2dd4bf"),
        ];
        for (i, (appearance, accent)) in looks.into_iter().enumerate() {
            let settings = Settings {
                appearance,
                accent: accent.to_owned(),
                ..Default::default()
            };
            theme::set_accent(accent);
            theme::configure(appearance, settings.glass_finish);
            let values =
                Widget::ALL.map(|kind| widgets.view(kind, Visualizer::Off, Default::default()));
            studio.sync(&settings, values, false, false);
            studio.layout();
            picture(&studio, &folder.join(format!("readme-theme-{i}.png")));
        }
        theme::set_accent("#7aa2f7");
        theme::configure(Dark, Settings::default().glass_finish);
        let settings = Settings::default();
        let values =
            Widget::ALL.map(|kind| widgets.view(kind, Visualizer::Off, Default::default()));
        studio.sync(&settings, values, false, false);
        let shown = ["Clocks", "Stocks", "Social", "Finance", "Productivity"];
        for (i, category) in shown.into_iter().enumerate() {
            assert!(Widget::ALL.iter().any(|kind| kind.category() == category));
            {
                let mut view = studio.view.borrow_mut();
                view.page = Page::Widgets;
                view.category = Some(category);
                view.widget_scroll = 0;
            }
            studio.layout();
            picture(&studio, &folder.join(format!("readme-gallery-{i}.png")));
        }
        unsafe {
            let _ = DestroyWindow(studio.hwnd);
        }
    }

    #[test]
    #[ignore = "shows the calendar dialog for a moment to picture it; run with --test-threads=1"]
    fn render_readme_connect_dialog() {
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, PRF_CHILDREN, PRF_CLIENT, PRF_ERASEBKGND, WM_PRINT,
        };
        theme::register_fonts();
        theme::set_accent("#f472b6");
        theme::configure(
            crate::settings::Appearance::Dark,
            crate::settings::GlassFinish::Liquid,
        );
        let shown = std::thread::spawn(|| {
            let (_, steps) = crate::agenda::FEED_PAGES[0].unwrap();
            prompt_on_top(HWND::default(), "Connect Google calendar", steps)
        });
        let dialog = (0..100)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                unsafe { FindWindowW(w!("#32770"), w!("Connect Google calendar")) }.ok()
            })
            .expect("the dialog");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut client = RECT::default();
        unsafe { GetClientRect(dialog, &mut client) }.unwrap();
        let size = [client.right, client.bottom];
        let mut page = Dib::new(size[0], size[1]).unwrap();
        unsafe {
            SendMessageW(
                dialog,
                WM_PRINT,
                Some(WPARAM(page.dc.0 as usize)),
                Some(LPARAM(
                    (PRF_CLIENT | PRF_CHILDREN | PRF_ERASEBKGND) as isize,
                )),
            );
            let _ = GdiFlush();
            PostMessageW(
                Some(dialog),
                WM_COMMAND,
                WPARAM(IDCANCEL.0 as usize),
                LPARAM(0),
            )
            .unwrap();
        }
        shown.join().unwrap();
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        crate::glass::stage::save(
            &folder.join("readme-connect.png"),
            page.pixels(),
            size,
            [40, 30],
            [size[0] + 80, size[1] + 60],
            12.0,
        );
    }

    #[test]
    fn every_widget_draws_in_both_appearance_modes() {
        let widgets = Widgets::default();
        let [width, height] = widget_tiles::PREVIEW_SIZE;
        let mut dib = Dib::new(width, height).unwrap();
        for high in [false, true] {
            for kind in Widget::ALL {
                let widget = widgets.view(kind, Visualizer::Off, Default::default());
                for mode in 0..3 {
                    dib.pixels().fill(0);
                    let surface = Paint {
                        dc: dib.dc,
                        scale: 1.0,
                    };
                    let mut tile = GalleryTile {
                        surface: &surface,
                        origin: [0, 0],
                    };
                    match mode {
                        0 => widget_tiles::preview(&mut tile, &widget, high),
                        1 => widget_tiles::medium(&mut tile, &widget),
                        _ => widget_tiles::compact(&mut tile, &widget),
                    }
                    unsafe {
                        let _ = GdiFlush();
                    }
                    assert!(
                        dib.pixels().iter().any(|pixel| *pixel != 0),
                        "{} drew an empty tile",
                        kind.name()
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "renders explicitly labeled documentation fixtures with synthetic widget data"]
    fn render_widget_demo_pages() {
        let out =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/previews/widget-demo");
        std::fs::create_dir_all(&out).unwrap();
        let widgets = Widgets::default();
        let columns = 3i32;
        let cell_w = 326i32;
        let cell_h = 112i32;
        let width = columns * cell_w + 48;
        let height = 560i32;
        let mut global_index = 0usize;
        let mut categories = Vec::<&str>::new();
        for kind in Widget::ALL {
            if !categories.contains(&kind.category()) {
                categories.push(kind.category());
            }
        }
        for (category_index, category) in categories.iter().enumerate() {
            let dark = category_index % 2 == 0;
            theme::configure(
                if dark {
                    crate::settings::Appearance::Dark
                } else {
                    crate::settings::Appearance::Light
                },
                crate::settings::GlassFinish::Liquid,
            );
            theme::set_high_contrast(false);
            let kinds = Widget::ALL
                .iter()
                .copied()
                .filter(|kind| kind.category() == *category)
                .collect::<Vec<_>>();
            for (page_index, page) in kinds.chunks(12).enumerate() {
                let mut dib = Dib::new(width, height).unwrap();
                dib.pixels().fill(0);
                let surface = Paint {
                    dc: dib.dc,
                    scale: 1.0,
                };
                let palette = Palette::for_appearance(false, dark);
                surface.card(
                    [0, 0, width, height],
                    0,
                    palette.background,
                    palette.background,
                );
                surface.text(
                    "GLASSDRIFT  ·  WIDGET LIBRARY  ·  SAMPLE DATA",
                    [28, 22, width - 28, 48],
                    13,
                    600,
                    palette.muted,
                    DT_LEFT,
                );
                surface.text(
                    category,
                    [28, 52, width - 28, 84],
                    24,
                    600,
                    palette.ink,
                    DT_LEFT,
                );
                for (slot, kind) in page.iter().enumerate() {
                    let x = 24 + slot as i32 % columns * cell_w;
                    let y = 100 + slot as i32 / columns * cell_h;
                    surface.card(
                        [x, y, x + cell_w - 12, y + cell_h - 8],
                        18,
                        palette.card,
                        palette.rim,
                    );
                    surface.text(
                        kind.name(),
                        [x + 14, y + 7, x + cell_w - 26, y + 23],
                        11,
                        600,
                        palette.muted,
                        DT_LEFT,
                    );
                    let mut view = widgets.view(*kind, Visualizer::Off, Default::default());
                    view.value = match slot % 4 {
                        0 => "41%".into(),
                        1 => "84%".into(),
                        2 => "17°".into(),
                        _ => "3 today".into(),
                    };
                    view.detail = "Demo data · shown locally".into();
                    view.active = true;
                    view.media_artist = "GlassDrift Demo".into();
                    view.resources = ResourceUsage {
                        cpu: Some(41),
                        gpu: Some(63),
                        memory: Some(78),
                    };
                    let metrics = match kind {
                        Widget::AiLimits => vec![
                            Metric::with_percent("Codex", "84%".into(), "Resets in 2h 18m", 84),
                            Metric::with_percent("Claude", "61%".into(), "Resets in 1d 4h", 61),
                            Metric::with_percent("Gemini", "38%".into(), "Resets tomorrow", 38),
                        ],
                        Widget::ClaudeUsage | Widget::ClaudePlanUsage => {
                            vec![Metric::with_percent(
                                "Claude",
                                "61%".into(),
                                "Resets in 1d 4h",
                                61,
                            )]
                        }
                        Widget::GeminiUsage => vec![Metric::with_percent(
                            "Gemini",
                            "38%".into(),
                            "Resets tomorrow",
                            38,
                        )],
                        Widget::DeepSeekBalance => vec![Metric::with_percent(
                            "Balance",
                            "$14.20".into(),
                            "Credits remaining",
                            71,
                        )],
                        Widget::OpenCodeUsage | Widget::OpenCodePlanUsage => {
                            vec![Metric::with_percent(
                                "OpenCode",
                                "38%".into(),
                                "Resets in 4h",
                                38,
                            )]
                        }
                        Widget::GlmUsage => vec![Metric::with_percent(
                            "GLM",
                            "76%".into(),
                            "Resets in 8h",
                            76,
                        )],
                        _ => vec![Metric::with_percent(
                            "Codex",
                            "84%".into(),
                            "Resets in 2h 18m",
                            84,
                        )],
                    };
                    view.usage = Some(Ok(metrics));
                    view.series = Some(vec![18.0, 24.0, 22.0, 31.0, 29.0, 41.0, 37.0, 43.0]);
                    view.weather_display = "17°".into();
                    view.weather_place = "Demo City".into();
                    view.weather_condition = "Partly cloudy".into();
                    view.todos_open = 2;
                    view.todos_total = 4;
                    view.todos_next = "Review the project plan".into();
                    view.note_title = "Demo note".into();
                    view.note_body = "A sample note for the preview.".into();
                    view.audio_output_name = "Speakers".into();
                    view.audio_output_vol = Some(72);
                    let mut tile = GalleryTile {
                        surface: &surface,
                        origin: [x + 12, y + 24],
                    };
                    if dark {
                        widget_tiles::detailed(&mut tile, &view);
                    } else {
                        widget_tiles::preview(&mut tile, &view, false);
                    }
                }
                unsafe {
                    let _ = GdiFlush();
                }
                let name = format!("{:02}-{:02}.png", category_index + 1, page_index + 1);
                let path = out.join(name);
                let file = std::fs::File::create(path).unwrap();
                let mut encoder =
                    png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder.write_header().unwrap();
                let rgba = dib
                    .pixels()
                    .iter()
                    .flat_map(|pixel| {
                        let [blue, green, red, _] = pixel.to_le_bytes();
                        [red, green, blue, 255]
                    })
                    .collect::<Vec<_>>();
                writer.write_image_data(&rgba).unwrap();
                global_index += page.len();
            }
        }
        assert_eq!(global_index, Widget::ALL.len());
    }
}
