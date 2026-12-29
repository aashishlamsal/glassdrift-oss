use crate::apps::{self, App, OpenWindow};
use crate::dock::{
    EntryFrame, Frame, Indicator, Item, Layout, MAX_APPS, Renderer, ResizeEdge, Visual,
};
use crate::launcher::{self, Launcher};
use crate::media_panel::{Action as MediaAction, MediaPanel, Selection as MediaSelection};
use crate::panel::{Panel, QUERY, RESULTS, Row};
use crate::preview::Preview;
use crate::quick_panel::{self, QuickPanel};
use crate::resource_monitor::{self, Monitor as ResourceMonitor};
use crate::settings::{DOCK_SIZE_RANGE, MAX_PINS, Settings, Shortcut};
use crate::studio::{self, Page, Studio};
use crate::tooltips::Tooltips;
use crate::tray::{TrayFlyout, TrayIcon};
use crate::wallpaper_browser::{self, BrowserAction, WallpaperBrowser};
use crate::widgets::{Visualizer, Widget, WidgetSize, Widgets};
use crate::{destinations, file_search, glass, icons};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, POINTL, RECT,
    SYSTEMTIME, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETSEL, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
    WM_MOUSELEAVE,
};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, HDROP, NIF_ICON,
    NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Ref, Result, implement, w};

const HOTKEY: i32 = 1;
/// Ctrl+Alt+T and Ctrl+Alt+N. The search shortcut uses 1 and 2.
const TODO_HOTKEY: i32 = 3;
const NOTES_HOTKEY: i32 = 4;
const WINDOW_REFRESH: usize = 2;
const SAVE_RECENT: usize = 3;
const BACKDROP: usize = 4;
const HOVER_PREVIEW: usize = 5;
const WIDGET_TICK: usize = 6;
const DOCK_RESIZE: usize = 7;
const TRAY_DISMISS: usize = 8;
const AUTO_HIDE_POLL: usize = 9;
const FILE_SEARCH_DEBOUNCE: usize = 10;
const LOCAL_WIDGET_TICK: usize = 11;
const STATS_TICK: usize = 12;
const WINDOW_OVERLAP_REFRESH: usize = 13;
const TASKBAR_TICK: usize = 14;
const WORKER_POOL_THREADS: usize = 4;
const ASYNC: u32 = WM_APP + 1;
const TRAY: u32 = WM_APP + 2;
const RENDER: u32 = WM_APP + 3;
const UPDATE_ROWS: u32 = WM_APP + 4;
const DISPLAY_LAYOUT: u32 = WM_APP + 6;
/// Posted after each screen refresh while something is moving.
const FRAME: u32 = WM_APP + 57;
const PREVIEW_ACTIVATE: u32 = crate::preview::ACTIVATE;
const PREVIEW_LEAVE: u32 = crate::preview::LEAVE;

thread_local! {
    static STATE: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

fn state() -> Option<Rc<Ui>> {
    STATE.with(|state| state.borrow().clone())
}

struct DockDropRegistration(HWND);

impl DockDropRegistration {
    fn new(hwnd: HWND) -> Option<Self> {
        unsafe {
            OleInitialize(None).ok()?;
            let target: IDropTarget = DockDrop {
                hwnd,
                accepts_files: Cell::new(false),
            }
            .into();
            if RegisterDragDrop(hwnd, &target).is_err() {
                OleUninitialize();
                return None;
            }
            Some(Self(hwnd))
        }
    }
}

impl Drop for DockDropRegistration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.0);
            OleUninitialize();
        }
    }
}

#[implement(IDropTarget)]
struct DockDrop {
    hwnd: HWND,
    accepts_files: Cell<bool>,
}

const DROP_FILES: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

impl DockDrop {
    fn preview(&self, screen: &POINTL, effect: &mut DROPEFFECT) {
        let link = drop_effect(*effect);
        let mut insertion = None;
        if let Some(app) = state() {
            let count = app.settings.borrow().pins.len();
            if self.accepts_files.get()
                && link != DROPEFFECT_NONE
                && count < MAX_PINS
                && let Some(dock) = app.dock_for(self.hwnd)
                && let Some(point) = drop_client_point(self.hwnd, screen)
            {
                insertion = dock.layout.get().drop_insertion(point, count);
            }
            app.set_insertion_marker(insertion.map(|index| (self.hwnd, index)));
        }
        *effect = if insertion.is_some() {
            link
        } else {
            DROPEFFECT_NONE
        };
    }
}

impl IDropTarget_Impl for DockDrop_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accepts_files
            .set(data.as_ref().is_some_and(|data| unsafe {
                data.QueryGetData(&DROP_FILES) == windows::Win32::Foundation::S_OK
            }));
        self.DragOver(MODIFIERKEYS_FLAGS(0), point, effect)
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        // OLE owns this in/out value for the duration of the callback.
        if let Some(effect) = unsafe { effect.as_mut() } {
            self.preview(point, effect);
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.accepts_files.set(false);
        if let Some(app) = state() {
            app.external_drop_leave(self.hwnd);
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.DragLeave()?;
        let Some(effect) = (unsafe { effect.as_mut() }) else {
            return Ok(());
        };
        let link = drop_effect(*effect);
        *effect = DROPEFFECT_NONE;
        if link != DROPEFFECT_NONE
            && let Some(app) = state()
            && let Some(point) = drop_client_point(self.hwnd, point)
            && let Some(data) = data.as_ref()
            && let Ok(mut medium) = unsafe { data.GetData(&DROP_FILES) }
        {
            let paths = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
                drop_paths(HDROP(unsafe { medium.u.hGlobal }.0))
            } else {
                Vec::new()
            };
            unsafe {
                ReleaseStgMedium(&mut medium);
            }
            app.active_dock.set(self.hwnd);
            if app.pin_dropped(self.hwnd, paths, point) {
                *effect = link;
            }
        }
        Ok(())
    }
}

fn drop_effect(allowed: DROPEFFECT) -> DROPEFFECT {
    if allowed.0 & DROPEFFECT_LINK.0 != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT(allowed.0 & DROPEFFECT_COPY.0)
    }
}

fn drop_client_point(hwnd: HWND, screen: &POINTL) -> Option<POINT> {
    let mut point = POINT {
        x: screen.x,
        y: screen.y,
    };
    unsafe { ScreenToClient(hwnd, &mut point).as_bool().then_some(point) }
}

fn drop_paths(handle: HDROP) -> Vec<String> {
    unsafe {
        let count = DragQueryFileW(handle, u32::MAX, None);
        (0..count.min(64))
            .filter_map(|index| {
                let len = DragQueryFileW(handle, index, None);
                let mut path = vec![0; len as usize + 1];
                (len > 0 && DragQueryFileW(handle, index, Some(&mut path)) == len)
                    .then(|| String::from_utf16_lossy(&path[..len as usize]))
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct DisplayInfo {
    name: String,
    monitor: RECT,
    work: RECT,
    dpi: u32,
    primary: bool,
}

struct DockWindow {
    hwnd: HWND,
    owns_hwnd: bool,
    name: RefCell<String>,
    monitor: Cell<RECT>,
    work: Cell<RECT>,
    area: Cell<RECT>,
    dpi: Cell<u32>,
    layout: Cell<Layout>,
    has_tooltips: Cell<bool>,
    fullscreen: Cell<bool>,
    overlapping: Cell<bool>,
    visual: RefCell<Visual>,
    renderer: RefCell<Renderer>,
    sampler: RefCell<glass::Sampler>,
    /// A window is behind the dock, which then draws solid.
    covered: Cell<bool>,
    tooltips: RefCell<Option<Tooltips>>,
    drop_target: RefCell<Option<DockDropRegistration>>,
    last_frame_hash: Cell<u64>,
    last_widgets: RefCell<Vec<Option<crate::widgets::WidgetView>>>,
    idle: Cell<crate::perf::BufferIdleTracker>,
}

impl DockWindow {
    fn new(
        hwnd: HWND,
        owns_hwnd: bool,
        instance: HINSTANCE,
        display: &DisplayInfo,
        layout: Layout,
    ) -> Rc<Self> {
        let drop_target = DockDropRegistration::new(hwnd);
        if drop_target.is_none() {
            unsafe {
                DragAcceptFiles(hwnd, true);
            }
        }
        let tooltips = Tooltips::new(hwnd, instance, display.dpi).ok();
        Rc::new(Self {
            hwnd,
            owns_hwnd,
            name: RefCell::new(display.name.clone()),
            monitor: Cell::new(display.monitor),
            work: Cell::new(display.work),
            area: Cell::new(display.work),
            dpi: Cell::new(display.dpi),
            layout: Cell::new(layout),
            has_tooltips: Cell::new(false),
            fullscreen: Cell::new(false),
            overlapping: Cell::new(false),
            visual: RefCell::new(Visual::default()),
            renderer: RefCell::new(Renderer::new()),
            sampler: RefCell::new(glass::Sampler::new()),
            covered: Cell::new(false),
            tooltips: RefCell::new(tooltips),
            drop_target: RefCell::new(drop_target),
            last_frame_hash: Cell::new(0),
            last_widgets: RefCell::new(Vec::new()),
            idle: Cell::new(crate::perf::BufferIdleTracker::new()),
        })
    }

    fn new_secondary(
        instance: HINSTANCE,
        display: &DisplayInfo,
        layout: Layout,
    ) -> Result<Rc<Self>> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                w!("GlassDrift.OpenSource.Dock"),
                w!("GlassDrift dock"),
                WS_POPUP,
                display.work.left,
                (display.work.bottom - 1).max(display.work.top),
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?
        };
        Ok(Self::new(hwnd, true, instance, display, layout))
    }

    fn dock_rect(&self) -> RECT {
        layout_rect(self.layout.get())
    }

    fn trim_if_hidden(&self, now: Instant) -> bool {
        if unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            return false;
        }
        let mut tracker = self.idle.get();
        if !tracker.should_release(now) {
            return false;
        }
        let rend = self.renderer.borrow_mut().release_buffers();
        let samp = self.sampler.borrow_mut().release_buffers();
        self.last_frame_hash.set(0);
        self.last_widgets.borrow_mut().clear();
        tracker.mark_released();
        self.idle.set(tracker);
        rend || samp
    }
}

type WorkerJob = Box<dyn FnOnce() + Send + 'static>;

struct WorkerPool {
    sender: Sender<WorkerJob>,
}

impl WorkerPool {
    fn new(threads: usize) -> Self {
        let (sender, receiver) = mpsc::channel::<WorkerJob>();
        let receiver = std::sync::Arc::new(std::sync::Mutex::new(receiver));
        for index in 0..threads.max(1) {
            let rx = std::sync::Arc::clone(&receiver);
            let _ = std::thread::Builder::new()
                .name(format!("glassdrift-worker-{index}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
                            guard.recv()
                        };
                        match job {
                            Ok(task) => task(),
                            Err(_) => break,
                        }
                    }
                });
        }
        Self { sender }
    }

    fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.sender.send(Box::new(job));
    }
}

impl Drop for DockWindow {
    fn drop(&mut self) {
        self.drop_target.borrow_mut().take();
        self.tooltips.borrow_mut().take();
        if self.owns_hwnd {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

struct Ui {
    instance: HINSTANCE,
    dock: HWND,
    docks: RefCell<Vec<Rc<DockWindow>>>,
    active_dock: Cell<HWND>,
    hover_dock: Cell<Option<HWND>>,
    panel_dock: Cell<Option<HWND>>,
    tray_dock: Cell<Option<HWND>>,
    monitor_dock: Cell<Option<HWND>>,
    media_dock: Cell<Option<HWND>>,
    started_showing: Cell<bool>,
    tray_flyout: TrayFlyout,
    media_panel: MediaPanel,
    quick_panel: QuickPanel,
    launcher: Launcher,
    quick_dock: Cell<Option<HWND>>,
    launcher_dock: Cell<Option<HWND>>,
    panel: Panel,
    studio: Studio,
    calendar: Calendar,
    resource_monitor: ResourceMonitor,
    wallpaper_browser: WallpaperBrowser,
    calendar_remote: RefCell<[Vec<agenda::Entry>; 4]>,
    calendar_generation: Cell<u64>,
    calendar_last_refresh: Cell<Option<Instant>>,
    calendar_connecting: Cell<bool>,
    weather: RefCell<Option<status::Weather>>,
    weather_attempt: Cell<Option<Instant>>,
    remote_attempts: RefCell<std::collections::BTreeMap<Widget, Instant>>,
    ai_loading: Cell<bool>,
    probe_attempt: Cell<Option<Instant>>,
    probe_loading: Cell<bool>,
    sampler: RefCell<Option<crate::resource_data::Sampler>>,
    sampler_idle: Cell<Option<Instant>>,
    battery: Cell<Battery>,
    battery_checked: Cell<Instant>,
    started: Instant,
    preview: RefCell<Option<Preview>>,
    settings: RefCell<Settings>,
    settings_file: PathBuf,
    index: RefCell<Vec<App>>,
    index_status: Cell<IndexStatus>,
    entries: RefCell<Vec<App>>,
    running: RefCell<Vec<(App, Indicator)>>,
    windows: RefCell<Vec<OpenWindow>>,
    widgets: RefCell<Widgets>,
    screen_time_dirty: Cell<bool>,
    screen_time_checkpoint: Cell<Instant>,
    documents: Option<App>,
    recent_documents: RefCell<Vec<App>>,
    recent_query: Cell<bool>,
    file_search: RefCell<file_search::Search>,
    clipboard_history: RefCell<std::collections::VecDeque<String>>,
    icon_cache: RefCell<HashMap<String, Option<icons::Icon>>>,
    icon_cache_rev: Cell<u64>,
    icon_size: Cell<i32>,
    fallback_icon: RefCell<Option<icons::Icon>>,
    still_frames: Cell<u32>,
    running_handles: RefCell<HashSet<isize>>,
    channel: (Sender<Event>, Receiver<Event>),
    workers: WorkerPool,
    render_pending: Cell<bool>,
    pacer: Pacer,
    local_inputs_dirty: Cell<bool>,
    local_tick_ms: Cell<u32>,
    refresh_pending: Cell<bool>,
    overlap_refresh_pending: Cell<bool>,
    auto_hide_polling: Cell<bool>,
    window_query: Cell<bool>,
    paused: Cell<bool>,
    hotkey: Cell<Option<(Shortcut, i32)>>,
    taskbar_created: u32,
    pointer: Cell<Option<(HWND, POINT)>>,
    resize: Cell<Option<DockResize>>,
    editing: Cell<bool>,
    remove_pressed: Cell<Option<(HWND, usize)>>,
    picker_drag: RefCell<Option<(POINT, App)>>,
    dock_prior: Cell<HWND>,
    first_error: Cell<bool>,
    system_contrast: Cell<bool>,
    system_motion: Cell<bool>,
    recent_unsaved: Cell<bool>,
    last_query: RefCell<String>,
}

#[derive(Clone, Copy)]
#[allow(clippy::large_enum_variant)]
enum DockResize {
    Height {
        start: i32,
        initial: u8,
        dpi_scale: f32,
    },
    Width {
        start: i32,
        initial: Option<f32>,
        layout: Layout,
        direction: i32,
    },
}

#[derive(Clone, Copy)]
enum IndexStatus {
    Loading,
    Ready,
    Failed,
}

enum Event {
    Index(Result<Vec<App>>),
    Windows(Vec<OpenWindow>, Vec<App>),
    Activation(App, Vec<OpenWindow>, bool),
    Launched(App, bool),
    RecentDocuments(Vec<App>),
    IndexedFiles(u64, Result<Vec<App>>),
    Icons(i32, Vec<(String, Option<icons::Icon>)>),
    LaunchFailed(String),
    Calendar(
        u64,
        Vec<(usize, std::result::Result<Vec<agenda::Entry>, String>)>,
    ),
    Weather(String, std::result::Result<status::Weather, String>),
    CalendarConnect(
        u64,
        agenda::Feed,
        std::result::Result<Vec<agenda::Entry>, String>,
    ),
    AiUsage(std::collections::BTreeMap<Widget, crate::widget_data::DataResult>),
    /// Slow local probe sample, plus an optional message for the user
    /// (for example when changing the Windows theme failed).
    LocalProbe(crate::widget_data::LocalProbe, Option<String>),
    Social(
        crate::social::Provider,
        Instant,
        std::result::Result<crate::social::Profile, String>,
    ),
    TrayIcons(u64, Vec<TrayIcon>, String),
    PixabaySearch(u64, crate::pixabay::SearchResult),
    PixabayThumb(u64, Vec<u32>),
    PixabayDownloaded(
        u64,
        std::result::Result<crate::pixabay::DownloadedWallpaper, String>,
        bool,
    ),
}

pub fn run() -> std::result::Result<(), Box<dyn std::error::Error>> {
    theme::register_fonts();
    let _apartment = apps::Apartment::enter()?;
    // Keep one settings writer per Windows session, including during concurrent startup.
    let (_instance_lock, already_running) = unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\GlassDrift.OSS.Instance"))?;
        let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
        (OwnedHandle::from_raw_handle(handle.0), already_running)
    };
    if already_running {
        return Ok(());
    }

    let settings_file = Settings::path()?;
    crate::media::start();

    // This thread creates, owns, and dispatches both window classes and all child controls.
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(w!(
            "GlassDrift.OpenSource"
        ));
        let instance = GetModuleHandleW(None)?.into();
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_WIN95_CLASSES,
        });
        let class_dock = w!("GlassDrift.OpenSource.Dock");
        let settings = Settings::load(&settings_file)?;
        let system_dpi = GetDpiForSystem().max(96);
        let fallback = fallback_display(system_dpi);
        let initial_displays = select_dock_displays(
            &settings.dock_display,
            &enumerate_display_infos(system_dpi),
            &fallback,
        );
        let initial_display = initial_displays.first().unwrap_or(&fallback);
        let origin_x = initial_display.work.left;
        let origin_y = (initial_display.work.bottom - 1).max(initial_display.work.top);
        let class_panel = w!("GlassDrift.OpenSource.QuickAccess");
        let classes: [(PCWSTR, WNDPROC); 2] = [
            (class_dock, Some(dock_proc)),
            (class_panel, Some(panel_proc)),
        ];
        for (class, procedure) in classes {
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: procedure,
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_win32().into());
            }
        }

        let dock = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            class_dock,
            w!("GlassDrift dock"),
            WS_POPUP,
            origin_x,
            origin_y,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;
        let panel_window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_panel,
            w!("GlassDrift Quick Access"),
            WS_POPUP | WS_CLIPCHILDREN,
            origin_x,
            origin_y,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;
        let panel = Panel::new(panel_window, instance, Some(panel_keys))?;
        theme::set_accent(&settings.accent);
        theme::configure(settings.appearance, settings.glass_finish);
        let studio = Studio::new(instance, dock, Some(studio_proc))?;
        theme::set_high_contrast(settings.high_contrast || system_high_contrast());
        let calendar = Calendar::new(instance, Some(calendar_proc))?;
        let resource_monitor = ResourceMonitor::new(instance, Some(resource_monitor_proc))?;
        let preview = Preview::new(instance, dock).ok();
        let tray_flyout = TrayFlyout::new(instance, Some(tray_flyout_proc))?;
        let wallpaper_browser =
            WallpaperBrowser::new(instance, dock, Some(wallpaper_browser_proc))?;

        let battery = Battery::read();
        let initial_layout = Layout::new(
            initial_display.work,
            initial_display.dpi,
            settings.dock_size,
            settings.dock_width,
            &settings
                .pins
                .iter()
                .map(|app| settings.dock_slot_width(app))
                .collect::<Vec<_>>(),
            [settings.pins.len(), 0],
            battery.level.is_some(),
        );
        let primary_dock = DockWindow::new(dock, false, instance, initial_display, initial_layout);
        let app = Rc::new(Ui {
            instance,
            dock,
            docks: RefCell::new(vec![primary_dock]),
            active_dock: Cell::new(dock),
            hover_dock: Cell::new(None),
            panel_dock: Cell::new(None),
            tray_dock: Cell::new(None),
            monitor_dock: Cell::new(None),
            media_dock: Cell::new(None),
            started_showing: Cell::new(false),
            tray_flyout,
            media_panel: MediaPanel::new(instance, dock, Some(media_panel_proc))?,
            quick_panel: QuickPanel::new(instance, dock, Some(quick_panel_proc))?,
            launcher: Launcher::new(instance, dock, Some(launcher_proc))?,
            quick_dock: Cell::new(None),
            launcher_dock: Cell::new(None),
            panel,
            studio,
            calendar,
            resource_monitor,
            wallpaper_browser,
            calendar_remote: RefCell::new(Default::default()),
            calendar_generation: Cell::new(0),
            calendar_last_refresh: Cell::new(None),
            calendar_connecting: Cell::new(false),
            weather: RefCell::new(None),
            weather_attempt: Cell::new(None),
            remote_attempts: RefCell::new(std::collections::BTreeMap::new()),
            ai_loading: Cell::new(false),
            probe_attempt: Cell::new(None),
            probe_loading: Cell::new(false),
            sampler: RefCell::new(None),
            sampler_idle: Cell::new(None),
            battery: Cell::new(battery),
            battery_checked: Cell::new(Instant::now()),
            started: Instant::now(),
            preview: RefCell::new(preview),
            entries: RefCell::new(settings.pins.clone()),
            settings: RefCell::new(settings),
            settings_file,
            index: RefCell::new(Vec::new()),
            index_status: Cell::new(IndexStatus::Loading),
            running: RefCell::new(Vec::new()),
            windows: RefCell::new(Vec::new()),
            widgets: RefCell::new(Widgets::default()),
            screen_time_dirty: Cell::new(false),
            screen_time_checkpoint: Cell::new(Instant::now()),
            documents: destinations::documents(),
            recent_documents: RefCell::new(Vec::new()),
            recent_query: Cell::new(false),
            file_search: RefCell::new(file_search::Search::default()),
            clipboard_history: RefCell::new(std::collections::VecDeque::new()),
            icon_cache: RefCell::new(HashMap::new()),
            icon_cache_rev: Cell::new(1),
            icon_size: Cell::new(0),
            fallback_icon: RefCell::new(None),
            still_frames: Cell::new(0),
            running_handles: RefCell::new(HashSet::new()),
            channel: mpsc::channel(),
            workers: WorkerPool::new(WORKER_POOL_THREADS),
            render_pending: Cell::new(false),
            pacer: Pacer::new(dock),
            local_inputs_dirty: Cell::new(true),
            local_tick_ms: Cell::new(0),
            refresh_pending: Cell::new(false),
            overlap_refresh_pending: Cell::new(false),
            auto_hide_polling: Cell::new(false),
            window_query: Cell::new(false),
            paused: Cell::new(false),
            hotkey: Cell::new(None),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            pointer: Cell::new(None),
            resize: Cell::new(None),
            editing: Cell::new(false),
            remove_pressed: Cell::new(None),
            picker_drag: RefCell::new(None),
            dock_prior: Cell::new(HWND::default()),
            first_error: Cell::new(true),
            system_contrast: Cell::new(system_high_contrast()),
            system_motion: Cell::new(system_animations()),
            recent_unsaved: Cell::new(false),
            last_query: RefCell::new(String::new()),
        });
        STATE.with(|slot| slot.replace(Some(Rc::clone(&app))));
        if app.settings.borrow().clipboard_history {
            let _ = windows::Win32::System::DataExchange::AddClipboardFormatListener(app.dock);
            app.capture_clipboard();
        }
        app.relayout()?;
        app.add_tray();
        app.update_fullscreen();
        app.started_showing.set(true);
        app.show_dock();
        app.sync_auto_hide_timer();
        app.sync_taskbar();
        app.local_widget_tick();
        if crate::perf::enabled() {
            SetTimer(Some(app.dock), STATS_TICK, 10_000, None);
        }
        app.schedule_widgets();
        app.request_weather();
        let shortcut = app.settings.borrow().shortcut;
        app.sync_list_hotkeys();
        if !app.set_hotkey(shortcut) {
            app.message("Shortcut unavailable", &format!("{} is already in use or unavailable. Open the GlassDrift menu and choose a different shortcut.", shortcut.label()));
        }
        app.discover();
        app.refresh_documents();
        app.refresh_windows();
        app.workers.spawn(crate::pixabay::prune_expired_cache);
        let hooks = [
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
            SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_HIDE,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
            SetWinEventHook(
                EVENT_OBJECT_CLOAKED,
                EVENT_OBJECT_UNCLOAKED,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZEEND,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
            SetWinEventHook(
                EVENT_OBJECT_NAMECHANGE,
                EVENT_OBJECT_NAMECHANGE,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
        ];
        let mut msg = MSG::default();
        let result = loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => break Err(windows::core::Error::from_win32()),
                0 => break Ok(()),
                _ => {
                    if IsWindowVisible(app.studio.hwnd).as_bool()
                        && GetAncestor(msg.hwnd, GA_ROOT) == app.studio.hwnd
                    {
                        if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize {
                            app.studio.hide();
                            continue;
                        }
                        if IsDialogMessageW(app.studio.hwnd, &msg).as_bool() {
                            continue;
                        }
                    }
                    if IsWindowVisible(app.calendar.hwnd).as_bool()
                        && GetAncestor(msg.hwnd, GA_ROOT) == app.calendar.hwnd
                    {
                        if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize {
                            app.calendar_command(agenda::CLOSE);
                            continue;
                        }
                        if IsDialogMessageW(app.calendar.hwnd, &msg).as_bool() {
                            continue;
                        }
                    }
                    if IsWindowVisible(app.wallpaper_browser.hwnd).as_bool()
                        && GetAncestor(msg.hwnd, GA_ROOT) == app.wallpaper_browser.hwnd
                        && msg.message == WM_KEYDOWN
                        && msg.wParam.0 == VK_ESCAPE.0 as usize
                    {
                        app.wallpaper_browser.hide();
                        continue;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        };
        for hook in hooks {
            if !hook.is_invalid() {
                let _ = UnhookWinEvent(hook);
            }
        }
        if app.recent_unsaved.get() || app.screen_time_dirty.get() {
            app.save();
        }
        app.studio.hide();
        app.calendar.hide();
        app.media_panel.hide();
        app.quick_panel.hide();
        app.launcher.hide();
        app.resource_monitor.hide();
        app.tray_flyout.hide();
        app.wallpaper_browser.hide();
        crate::taskbar::restore(&app.settings_file);
        app.remove_tray();
        app.shutdown_docks();
        let _ = DestroyWindow(app.panel.hwnd);
        let _ = DestroyWindow(app.calendar.hwnd);
        let _ = DestroyWindow(app.tray_flyout.hwnd);
        let _ = DestroyWindow(app.media_panel.hwnd);
        let _ = DestroyWindow(app.quick_panel.hwnd);
        let _ = DestroyWindow(app.launcher.hwnd);
        let _ = DestroyWindow(app.wallpaper_browser.hwnd);
        let _ = DestroyWindow(app.dock);
        STATE.with(|slot| slot.replace(None));
        result?;
    }
    Ok(())
}

impl Ui {
    fn docks_snapshot(&self) -> Vec<Rc<DockWindow>> {
        self.docks.borrow().clone()
    }

    fn primary_dock(&self) -> Rc<DockWindow> {
        self.docks.borrow()[0].clone()
    }

    fn dock_for(&self, hwnd: HWND) -> Option<Rc<DockWindow>> {
        self.docks
            .borrow()
            .iter()
            .find(|dock| dock.hwnd == hwnd)
            .cloned()
    }

    fn active_dock(&self) -> Rc<DockWindow> {
        self.dock_for(self.active_dock.get())
            .unwrap_or_else(|| self.primary_dock())
    }

    fn dock_at_point(&self, point: POINT) -> Rc<DockWindow> {
        self.docks
            .borrow()
            .iter()
            .find(|dock| {
                let monitor = dock.monitor.get();
                point.x >= monitor.left
                    && point.x < monitor.right
                    && point.y >= monitor.top
                    && point.y < monitor.bottom
            })
            .cloned()
            .unwrap_or_else(|| self.active_dock())
    }

    fn is_dock_window(&self, hwnd: HWND) -> bool {
        !hwnd.is_invalid() && self.docks.borrow().iter().any(|dock| dock.hwnd == hwnd)
    }

    fn any_dock_visible(&self) -> bool {
        self.docks_snapshot()
            .iter()
            .any(|dock| unsafe { IsWindowVisible(dock.hwnd).as_bool() })
    }

    fn shutdown_docks(&self) {
        self.preview.borrow_mut().take();
        let docks: Vec<_> = self.docks.borrow_mut().drain(..).collect();
        drop(docks);
    }

    fn external_drop_leave(&self, hwnd: HWND) {
        if let Some(dock) = self.dock_for(hwnd) {
            let mut visual = dock.visual.borrow_mut();
            if visual.insertion.take().is_some() {
                drop(visual);
                self.render_soon();
            }
        }
    }

    fn set_insertion_marker(&self, target: Option<(HWND, usize)>) {
        let mut changed = false;
        for dock in self.docks_snapshot() {
            let next = target.and_then(|(hwnd, index)| (dock.hwnd == hwnd).then_some(index));
            let mut visual = dock.visual.borrow_mut();
            if visual.insertion != next {
                visual.insertion = next;
                changed = true;
            }
        }
        if changed {
            self.render_soon();
        }
    }

    fn discover(&self) {
        self.index_status.set(IndexStatus::Loading);
        self.work(|| Event::Index(apps::discover()));
    }

    /// For what someone is waiting on: a thread of its own, ahead of the queue
    /// and not slowed for power saving.
    fn work_at_once(&self, job: impl FnOnce() -> Event + Send + 'static) {
        let sender = self.channel.0.clone();
        let window = self.dock.0 as isize;
        std::thread::spawn(move || {
            apps::hurry();
            if sender.send(job()).is_ok() {
                // The queue owns the event. The HWND is used only as a notification target.
                unsafe {
                    let _ = PostMessageW(Some(HWND(window as *mut _)), ASYNC, WPARAM(0), LPARAM(0));
                }
            }
        });
    }

    fn work(&self, job: impl FnOnce() -> Event + Send + 'static) {
        let sender = self.channel.0.clone();
        let window = self.dock.0 as isize;
        self.workers.spawn(move || {
            if sender.send(job()).is_ok() {
                // The queue owns the event. The HWND is used only as a notification target.
                unsafe {
                    let _ = PostMessageW(Some(HWND(window as *mut _)), ASYNC, WPARAM(0), LPARAM(0));
                }
            }
        });
    }

    fn events(&self) {
        for event in self.channel.1.try_iter() {
            match event {
                Event::Index(result) => {
                    match result {
                        Ok(index) => {
                            self.index.replace(index);
                            self.index_status.set(IndexStatus::Ready);
                            self.launcher.prepare(
                                &self.index.borrow(),
                                self.active_dock().layout.get().dpi_scale,
                            );
                            if self.launcher.visible() {
                                self.launcher.set_apps(
                                    &self.index.borrow(),
                                    &self.settings.borrow().recent_apps,
                                );
                            }
                            self.local_inputs_dirty.set(true);
                            self.schedule_refresh();
                        }
                        Err(error) => {
                            eprintln!("Start app index: {error}");
                            self.index_status.set(IndexStatus::Failed);
                        }
                    }
                    if self.panel.open.get() {
                        self.refresh_rows(true);
                    }
                }
                Event::Windows(windows, resolved_pins) => {
                    self.window_query.set(false);
                    self.update_running(&windows, &resolved_pins);
                    self.update_fullscreen();
                    if self.panel.open.get()
                        && crate::window_search::query(&self.panel.query()).is_some()
                    {
                        self.refresh_rows(true);
                    }
                    if self.refresh_pending.replace(false) {
                        self.refresh_windows();
                    }
                }
                Event::Activation(app, candidates, minimize_active) => {
                    match candidates.as_slice() {
                        [] => self.launch(app),
                        [window] => {
                            if !apps::activate(window, minimize_active) {
                                self.launch(app);
                            }
                        }
                        _ => self.choose_window(&app, &candidates),
                    }
                }
                Event::LaunchFailed(message) => self.message("Could not open item", &message),
                Event::Launched(app, document) => {
                    if document {
                        self.settings.borrow_mut().remember_document(&app);
                        self.defer_save();
                        self.refresh_documents();
                    } else if app.is_app() {
                        self.settings.borrow_mut().remember_app(&app);
                        self.defer_save();
                        self.rebuild_dock();
                    }
                    self.schedule_refresh();
                }
                Event::RecentDocuments(documents) => {
                    self.recent_query.set(false);
                    self.recent_documents.replace(documents);
                    self.local_inputs_dirty.set(true);
                    if self.panel.open.get() {
                        self.refresh_rows(true);
                    }
                }
                Event::IndexedFiles(generation, results) => {
                    let updated = self.file_search.borrow_mut().complete(generation, results);
                    if updated && self.panel.open.get() {
                        self.refresh_rows(true);
                    }
                    self.start_file_search();
                }
                Event::Icons(size, icons) if size == self.icon_size.get() => {
                    self.icon_cache.borrow_mut().extend(icons);
                    self.icon_cache_rev
                        .set(self.icon_cache_rev.get().wrapping_add(1));
                    self.draw_or_report();
                }
                Event::Icons(..) => {}
                Event::Calendar(generation, results)
                    if generation == self.calendar_generation.get() =>
                {
                    let mut remote = self.calendar_remote.borrow_mut();
                    let mut errors = Vec::new();
                    for (provider, result) in results {
                        if let Some(events) = remote.get_mut(provider) {
                            match result {
                                Ok(items) => *events = items,
                                Err(error) => {
                                    errors.push(format!("{}: {error}", agenda::PROVIDERS[provider]))
                                }
                            }
                        }
                    }
                    drop(remote);
                    self.local_inputs_dirty.set(true);
                    self.redraw_calendar();
                    self.update_studio();
                    self.render_soon();
                    self.calendar.notice(&if errors.is_empty() {
                        "Calendar feeds updated.".into()
                    } else {
                        errors.join("  ")
                    });
                }
                Event::CalendarConnect(generation, feed, result)
                    if generation == self.calendar_generation.get() =>
                {
                    self.calendar_connecting.set(false);
                    match result {
                        Ok(events) => {
                            let provider = feed.provider;
                            let mut settings = self.settings.borrow_mut();
                            settings
                                .calendar_feeds
                                .retain(|old| old.provider != provider);
                            settings.calendar_feeds.push(feed);
                            drop(settings);
                            self.calendar_remote.borrow_mut()[provider] = events;
                            self.save();
                            self.redraw_calendar();
                            self.update_studio();
                            self.render_soon();
                            self.calendar.notice("Calendar feed connected.");
                        }
                        Err(error) => self.calendar.notice(&error),
                    }
                }
                Event::CalendarConnect(..) => {}
                Event::Calendar(..) => {}
                Event::Weather(city, result) if city == self.settings.borrow().weather_city => {
                    match result {
                        Ok(weather) => {
                            self.calendar.notice(&format!(
                                "{} · {} · {} · Open-Meteo",
                                weather.place, weather.condition, weather.display
                            ));
                            self.weather.replace(Some(weather));
                        }
                        Err(error) => self.calendar.notice(&error),
                    }
                    self.update_studio();
                    self.render_soon();
                }
                Event::Weather(..) => {}
                Event::AiUsage(results) => {
                    self.ai_loading.set(false);
                    self.widgets.borrow_mut().data.extend(results);
                    self.update_studio();
                    self.render_soon();
                }
                Event::LocalProbe(probe, notice) => {
                    self.probe_loading.set(false);
                    self.widgets.borrow_mut().local.probe = probe;
                    if let Some(notice) = notice {
                        self.message("Windows settings", &notice);
                    }
                    self.update_studio();
                    self.render_soon();
                }
                Event::Social(provider, started, result) => {
                    let mut widgets = self.widgets.borrow_mut();
                    if let Some(lookup) = widgets.social.get_mut(&provider)
                        && lookup.started == started
                    {
                        lookup.result = Some(result);
                        drop(widgets);
                        self.update_studio();
                        self.render_soon();
                    }
                }
                Event::TrayIcons(generation, icons, message) => {
                    self.tray_flyout.apply_scan(generation, icons, message);
                }
                Event::PixabaySearch(generation, result) => {
                    let missing = self
                        .wallpaper_browser
                        .apply_search_result(generation, result);
                    self.fetch_pixabay_thumbs(missing);
                }
                Event::PixabayThumb(id, pixels) => {
                    self.wallpaper_browser.set_thumbnail(id, pixels);
                }
                Event::PixabayDownloaded(generation, result, all_monitors) => {
                    if !self.wallpaper_browser.is_current_download(generation) {
                        continue;
                    }
                    match result {
                        Ok(downloaded) => {
                            let path = downloaded.path.to_string_lossy().into_owned();
                            let applied = if all_monitors {
                                crate::wallpaper::apply_all(
                                    &path,
                                    windows::Win32::UI::Shell::DWPOS_FILL,
                                )
                            } else {
                                crate::wallpaper::apply(
                                    &path,
                                    windows::Win32::UI::Shell::DWPOS_FILL,
                                )
                            };
                            match applied {
                                Ok(()) => {
                                    let notice = downloaded
                                        .smaller_than_screen
                                        .unwrap_or_else(|| "Wallpaper updated".to_owned());
                                    self.wallpaper_browser.finish_download_success(
                                        generation,
                                        downloaded.credit,
                                        notice,
                                    );
                                    self.capture_backdrops(true);
                                    self.request_widget_data(true);
                                }
                                Err(error) => {
                                    self.wallpaper_browser.finish_download_error(
                                        generation,
                                        format!("Could not apply wallpaper: {error}"),
                                    );
                                }
                            }
                        }
                        Err(error) => {
                            self.wallpaper_browser
                                .finish_download_error(generation, error);
                        }
                    }
                }
            }
        }
    }

    fn schedule_refresh(&self) {
        // Coalesce bursts of accessibility events from the shell into one window scan.
        unsafe {
            SetTimer(Some(self.dock), WINDOW_REFRESH, 150, None);
        }
    }

    fn refresh_windows(&self) {
        self.update_fullscreen();
        if self.window_query.replace(true) {
            self.refresh_pending.set(true);
            return;
        }
        let mut pins = self.settings.borrow().pins.clone();
        let catalog = self.index.borrow();
        for pin in &mut pins {
            *pin = pin.with_known_command(&catalog);
        }
        self.work(move || {
            let _apartment = apps::Apartment::enter();
            for pin in &mut pins {
                pin.resolve_shortcut_identity();
            }
            Event::Windows(apps::windows(), pins)
        });
    }

    fn update_running(&self, windows: &[OpenWindow], resolved_pins: &[App]) {
        let foreground = unsafe { GetForegroundWindow() }.0 as isize;
        let explorer = apps::default_pins().remove(0);
        let index = self.index.borrow();
        let mut windows = windows.to_vec();
        for window in &mut windows {
            window.normalize_browser_id(&index);
        }
        let old = self.running.borrow();
        let mut groups: Vec<(App, Indicator)> = Vec::new();
        let mut active = None;
        let mut handles = HashSet::new();
        for window in &windows {
            let app = resolved_pins
                .iter()
                .find(|app| app.matches(window))
                .cloned()
                .or_else(|| window.application(&index, &explorer));
            let Some(app) = app else { continue };
            handles.insert(window.handle);
            let is_active = window.handle == foreground;
            if let Some((_, indicator)) = groups
                .iter_mut()
                .find(|(previous, _)| previous.same_destination(&app))
            {
                if is_active {
                    *indicator = Indicator::Active;
                }
            } else {
                groups.push((
                    app.clone(),
                    if is_active {
                        Indicator::Active
                    } else {
                        Indicator::Running
                    },
                ));
            }
            if is_active {
                active = Some(app);
            }
        }
        groups.sort_by_cached_key(|(app, _)| {
            old.iter()
                .position(|(previous, _)| previous.same_destination(app))
                .unwrap_or(usize::MAX)
        });
        let mut changed = false;
        let mut settings = self.settings.borrow_mut();
        for (app, _) in groups.iter().rev() {
            if !old
                .iter()
                .any(|(previous, _)| previous.same_destination(app))
            {
                self.icon_cache.borrow_mut().remove(&app.key());
                self.icon_cache_rev
                    .set(self.icon_cache_rev.get().wrapping_add(1));
                settings.remember_app(app);
                changed = true;
            }
        }
        if let Some(app) = active
            && settings
                .recent_apps
                .first()
                .is_none_or(|previous| !previous.same_destination(&app))
        {
            settings.remember_app(&app);
            changed = true;
        }
        drop(settings);
        drop(old);
        drop(index);
        self.windows.replace(windows);
        self.running.replace(groups);
        self.running_handles.replace(handles);
        if changed {
            self.defer_save();
        }
        if self.pointer.get().is_none() {
            self.rebuild_dock();
        }
        if changed && self.panel.open.get() {
            self.refresh_rows(true);
        }
    }

    fn rebuild_dock(&self) {
        if let Err(error) = self.relayout() {
            eprintln!("Dock layout: {error}");
        }
    }

    fn sync_dock_windows(
        &self,
        targets: &[DisplayInfo],
        layouts: &[(RECT, Layout)],
    ) -> Result<(Vec<Rc<DockWindow>>, bool)> {
        let (primary, mut pool) = {
            let docks = self.docks.borrow();
            (docks[0].clone(), docks[1..].to_vec())
        };
        let mut next = Vec::with_capacity(targets.len());
        next.push(primary);
        let mut created_new = false;
        for (target, &(_, layout)) in targets[1..].iter().zip(&layouts[1..]) {
            let matched = if !target.name.is_empty() {
                pool.iter()
                    .position(|dock| *dock.name.borrow() == target.name)
                    .map(|index| pool.remove(index))
            } else if !pool.is_empty() {
                Some(pool.remove(0))
            } else {
                None
            };
            if let Some(existing) = matched {
                next.push(existing);
            } else {
                next.push(DockWindow::new_secondary(self.instance, target, layout)?);
                created_new = true;
            }
        }
        self.docks.replace(next.clone());
        for removed in &pool {
            if self.active_dock.get() == removed.hwnd {
                self.active_dock.set(self.dock);
            }
            if self.hover_dock.get() == Some(removed.hwnd) {
                self.hover_dock.set(None);
                self.hide_preview();
            }
            if self.panel_dock.get() == Some(removed.hwnd) {
                self.panel_dock.set(Some(self.dock));
            }
            if self.tray_dock.get() == Some(removed.hwnd) {
                self.tray_dock.set(None);
                self.tray_flyout.hide();
            }
            if self.monitor_dock.get() == Some(removed.hwnd) {
                self.monitor_dock.set(None);
                self.resource_monitor.hide();
            }
            if self.media_dock.get() == Some(removed.hwnd) {
                self.media_dock.set(None);
                self.media_panel.hide();
            }
            if self
                .pointer
                .get()
                .is_some_and(|(hwnd, _)| hwnd == removed.hwnd)
            {
                self.pointer.set(None);
            }
            if self
                .remove_pressed
                .get()
                .is_some_and(|(hwnd, _)| hwnd == removed.hwnd)
            {
                self.remove_pressed.set(None);
            }
            if unsafe { GetCapture() } == removed.hwnd {
                self.resize.set(None);
                unsafe {
                    let _ = KillTimer(Some(self.dock), DOCK_RESIZE);
                    let _ = ReleaseCapture();
                }
            }
        }
        drop(pool);
        Ok((next, created_new))
    }

    fn relayout(&self) -> Result<()> {
        let display = self.settings.borrow().dock_display.clone();
        let system_dpi = unsafe { GetDpiForSystem().max(96) };
        let connected = enumerate_display_infos(system_dpi);
        let fallback = fallback_display(system_dpi);
        let targets = select_dock_displays(&display, &connected, &fallback);
        let settings = self.settings.borrow();
        let catalog = self.index.borrow();
        let mut entries: Vec<_> = settings
            .pins
            .iter()
            .map(|app| app.with_known_command(&catalog))
            .collect();
        let pins = entries.len();
        let min_dip_width = targets
            .iter()
            .map(|target| (target.work.right - target.work.left) as f32 * 96.0 / target.dpi as f32)
            .fold(f32::INFINITY, f32::min);
        let available = (min_dip_width / 29.0).max(10.0) as usize;
        let limit = MAX_APPS.min(available.saturating_sub(4));
        for (app, _) in self.running.borrow().iter() {
            if entries.len() >= limit {
                break;
            }
            if !settings.is_hidden(app) && !entries.iter().any(|item| item.same_destination(app)) {
                entries.push(app.clone());
            }
        }
        let before_recent = entries.len();
        if settings.show_recent_apps {
            for saved in &settings.recent_apps {
                if entries.len() >= limit.min(before_recent + 2) {
                    break;
                }
                let app = saved.installed_alias(&catalog);
                if !settings.is_hidden(saved)
                    && !entries.iter().any(|item| item.same_destination(app))
                    && !app
                        .executable()
                        .is_some_and(|file| !std::path::Path::new(file).is_file())
                {
                    entries.push(app.clone());
                }
            }
        }
        let contrast = settings.high_contrast || self.system_contrast.get();
        let dock_size = settings.dock_size;
        let dock_width = settings.dock_width;
        let icon_setting = settings.icon_size;
        let opacity = settings.opacity;
        let tint = settings.tint;
        let slot_widths: Vec<_> = entries
            .iter()
            .map(|app| settings.dock_slot_width(app))
            .collect();
        drop(settings);
        drop(catalog);

        let layouts = dock_layouts_for_displays(
            &targets,
            dock_size,
            dock_width,
            &slot_widths,
            [pins, entries.len() - before_recent],
            self.battery.get().level.is_some(),
        );
        let (docks, created_new) = self.sync_dock_windows(&targets, &layouts)?;
        let names_changed = {
            let old = self.entries.borrow();
            old.len() != entries.len()
                || old
                    .iter()
                    .zip(&entries)
                    .any(|(old, new)| old.key() != new.key() || old.name != new.name)
        };
        if names_changed {
            self.remove_pressed.set(None);
        }
        self.entries.replace(entries);

        let max_scale = layouts
            .iter()
            .map(|(_, layout)| layout.scale)
            .fold(0.0_f32, f32::max);
        let computed_size = ((f32::from(icon_setting) + 24.0) * max_scale).ceil() as i32;
        let size = if self.resize.get().is_some() && self.icon_size.get() > 0 {
            self.icon_size.get()
        } else {
            computed_size
        };
        if self.icon_size.replace(size) != size {
            self.icon_cache.borrow_mut().clear();
            self.fallback_icon.replace(icons::fallback(size));
            self.icon_cache_rev
                .set(self.icon_cache_rev.get().wrapping_add(1));
        }
        self.local_inputs_dirty.set(true);
        self.request_icons(size);

        let mut tooltip_updates = Vec::with_capacity(docks.len());
        for (dock, (target, &(area, layout))) in docks.iter().zip(targets.iter().zip(&layouts)) {
            *dock.name.borrow_mut() = target.name.clone();
            dock.monitor.set(target.monitor);
            dock.work.set(target.work);
            dock.area.set(area);
            let old_dpi = dock.dpi.replace(target.dpi);
            let previous_layout = dock.layout.replace(layout);
            let dpi_changed = old_dpi != target.dpi;
            let needs_tooltips = !dock.has_tooltips.get()
                || dpi_changed
                || names_changed
                || previous_layout.scale != layout.scale
                || previous_layout.width != layout.width
                || !previous_layout.has_same_slots(layout)
                || previous_layout.items().count() != layout.items().count();
            if needs_tooltips {
                tooltip_updates.push((Rc::clone(dock), dpi_changed));
            }
        }

        let panel_dock = self
            .panel_dock
            .get()
            .and_then(|hwnd| self.dock_for(hwnd))
            .unwrap_or_else(|| self.active_dock());
        let panel_layout = panel_dock.layout.get();
        let material = glass::Material {
            scale: panel_layout.scale,
            contrast,
            opacity,
            tint,
        };
        self.panel
            .position(panel_layout, panel_dock.area.get(), material);
        self.capture_backdrops(false);
        self.draw_docks(None, true)?;
        for (dock, dpi_changed) in tooltip_updates {
            if dpi_changed {
                dock.tooltips
                    .replace(Tooltips::new(dock.hwnd, self.instance, dock.dpi.get()).ok());
            }
            self.update_dock_tooltips(&dock);
        }
        if self.started_showing.get() {
            if created_new || self.settings.borrow().auto_hide_overlap {
                self.update_fullscreen();
            }
            if created_new {
                self.show_dock();
            }
        }
        Ok(())
    }

    fn request_icons(&self, size: i32) {
        let mut cache = self.icon_cache.borrow_mut();
        let missing: Vec<_> = self
            .entries
            .borrow()
            .iter()
            .filter_map(|app| {
                if Widget::of(app).is_some() {
                    return None;
                }
                let key = app.key();
                if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(key.clone()) {
                    entry.insert(None);
                    let window = self
                        .windows
                        .borrow()
                        .iter()
                        .find(|window| app.matches(window))
                        .map(|window| (window.handle, window.pid));
                    Some((key, app.clone(), window))
                } else {
                    None
                }
            })
            .collect();
        if cache.len() > 64 {
            let keys: HashSet<_> = self.entries.borrow().iter().map(App::key).collect();
            cache.retain(|key, _| keys.contains(key));
        }
        drop(cache);
        if missing.is_empty() {
            return;
        }
        self.work(move || {
            let _apartment = apps::Apartment::enter();
            Event::Icons(
                size,
                missing
                    .into_iter()
                    .map(|(key, app, window)| (key, icons::load(&app, size, window)))
                    .collect(),
            )
        });
    }

    fn refresh_documents(&self) {
        if !self.recent_query.replace(true) {
            self.work(|| Event::RecentDocuments(destinations::recent_documents()));
        }
    }

    fn popup_on_screen(&self) -> bool {
        let shown = |hwnd| unsafe { IsWindowVisible(hwnd).as_bool() };
        self.panel.open.get()
            || [
                self.panel.hwnd,
                self.quick_panel.hwnd,
                self.launcher.hwnd,
                self.media_panel.hwnd,
                self.tray_flyout.hwnd,
                self.calendar.hwnd,
                self.resource_monitor.hwnd,
            ]
            .into_iter()
            .any(shown)
    }

    fn capture_dock_backdrop(&self, dock: &DockWindow, active: bool) -> (bool, bool) {
        let layout = dock.layout.get();
        let dock_visible = unsafe { IsWindowVisible(dock.hwnd).as_bool() };
        let window_backed = active
            && dock_visible
            && (dock.fullscreen.get() || self.window_near_layout(layout, 56.0));
        // Asked apart from sampling: a window shows through an unsampled dock too.
        let covered =
            dock_visible && (dock.fullscreen.get() || self.window_near_layout(layout, 0.0));
        let recovered = dock.covered.replace(covered) != covered;
        // A dock coming back into view starts as it should be, with no flow.
        if dock.visual.borrow_mut().set_covered(covered, !dock_visible) {
            self.render_soon();
        }
        let mut sampler = dock.sampler.borrow_mut();
        let changed = if !active || !dock_visible || window_backed {
            // Keep the actual background under the dock visible through its tint.
            // The adjacent sampling strip may contain a different window or its text.
            sampler.clear()
        } else if self.popup_on_screen() {
            // A sample taken now would bake the popup into the dock's glass, where it
            // stays after closing. The last clean one holds until the popup is gone.
            false
        } else {
            let monitor = unsafe { MonitorFromPoint(layout.origin, MONITOR_DEFAULTTONEAREST) };
            let monitor_rect =
                monitor_info(monitor).map_or_else(|| dock.monitor.get(), |info| info.rcMonitor);
            sampler.update(
                layout.origin,
                layout.width,
                layout.height,
                monitor_rect,
                layout.scale,
            )
        };
        (changed || recovered, window_backed)
    }

    fn capture_backdrops(&self, repaint: bool) {
        let settings = self.settings.borrow();
        let active =
            settings.sample_backdrop && !settings.high_contrast && !self.system_contrast.get();
        drop(settings);
        let docks = self.docks_snapshot();
        let mut any_changed = false;
        let mut any_window_backed = false;
        for dock in &docks {
            let (changed, window_backed) = self.capture_dock_backdrop(dock, active);
            any_window_backed |= window_backed;
            if changed {
                any_changed = true;
                if repaint && unsafe { IsWindowVisible(dock.hwnd).as_bool() } {
                    self.draw_single_or_report(dock);
                }
            }
        }
        let panel_changed = self.panel.capture();
        let still = if any_changed || panel_changed {
            0
        } else {
            self.still_frames.get().saturating_add(1)
        };
        self.still_frames.set(still);
        let panel_sampling = self.panel.open.get()
            && !self.settings.borrow().high_contrast
            && !self.system_contrast.get();
        unsafe {
            if let Some(interval) = backdrop_timer_ms(panel_sampling, any_window_backed, still) {
                SetTimer(Some(self.dock), BACKDROP, interval, None);
            } else {
                let _ = KillTimer(Some(self.dock), BACKDROP);
            }
        }
    }

    /// Whether a window reaches the dock, or comes within `above` of its top.
    fn window_near_layout(&self, layout: Layout, above: f32) -> bool {
        let sample_top = layout.origin.y - (above * layout.scale).round() as i32;
        let overlaps = |hwnd: HWND| unsafe {
            let mut rect = RECT::default();
            if hwnd.is_invalid() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return false;
            }
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut rect as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            )
            .is_err()
                && GetWindowRect(hwnd, &mut rect).is_err()
            {
                return false;
            }
            rect.left < layout.origin.x + layout.width
                && rect.right > layout.origin.x
                && rect.top < layout.origin.y + layout.height
                && rect.bottom > sample_top
        };
        let foreground = unsafe { GetForegroundWindow() };
        (is_foreign_application(foreground) && overlaps(foreground))
            || self
                .windows
                .borrow()
                .iter()
                .any(|window| overlaps(HWND(window.handle as *mut _)))
    }

    fn update_dock_tooltips(&self, dock: &DockWindow) {
        let names: Vec<_> = {
            let settings = self.settings.borrow();
            let widgets = self.widgets.borrow();
            self.entries
                .borrow()
                .iter()
                .map(|pin| {
                    if let Some(kind) = Widget::of(pin)
                        && self.widget_view(&settings, &widgets, kind).is_sample
                    {
                        format!("{} \u{b7} Sample", pin.name)
                    } else {
                        pin.name.clone()
                    }
                })
                .collect()
        };
        let shortcut = self.hotkey.get().map(|(shortcut, _)| shortcut.label());
        let layout = dock.layout.get();
        let focus = dock.visual.borrow().focus;
        let high_contrast = self.system_contrast.get() || self.settings.borrow().high_contrast;
        if let Some(tooltips) = dock.tooltips.borrow_mut().as_mut() {
            tooltips.update(layout, &names, shortcut, self.editing.get(), high_contrast);
            tooltips.focus(layout, focus);
            dock.has_tooltips.set(true);
        }
    }

    fn update_tooltips(&self) {
        for dock in self.docks_snapshot() {
            self.update_dock_tooltips(&dock);
        }
    }

    fn draw(&self) -> Result<()> {
        self.draw_docks(None, false)
    }

    fn draw_docks(&self, only: Option<&DockWindow>, include_hidden: bool) -> Result<()> {
        let snapshot;
        let targets: Vec<&DockWindow> = if let Some(dock) = only {
            vec![dock]
        } else {
            snapshot = self.docks_snapshot();
            snapshot
                .iter()
                .map(Rc::as_ref)
                .filter(|dock| include_hidden || unsafe { IsWindowVisible(dock.hwnd).as_bool() })
                .collect()
        };
        if targets.is_empty() {
            return Ok(());
        }
        let settings = self.settings.borrow();
        let icons = self.icon_cache.borrow();
        let fallback = self.fallback_icon.borrow();
        let running = self.running.borrow();
        let widgets = self.widgets.borrow();
        let entries = self.entries.borrow();
        let mut item_keys = Vec::with_capacity(entries.len());
        let items: Vec<_> = entries
            .iter()
            .map(|app| {
                let key = app.key();
                let indicator = running
                    .iter()
                    .find(|(other, _)| other.same_destination(app))
                    .map(|(_, indicator)| *indicator)
                    .unwrap_or_default();
                let icon = icons
                    .get(&key)
                    .and_then(Option::as_ref)
                    .or(fallback.as_ref());
                item_keys.push(key);
                EntryFrame {
                    icon,
                    indicator,
                    widget: Widget::of(app).map(|kind| {
                        let mut view = self.widget_view(&settings, &widgets, kind);
                        view.media_animation = !settings.reduced_motion && self.system_motion.get();
                        view
                    }),
                }
            })
            .collect();
        let weather = self.weather.borrow();
        let weather_placeholder = if settings.weather_city.is_empty() {
            "Set weather"
        } else if self
            .weather_attempt
            .get()
            .is_some_and(|last| last.elapsed().as_secs() < 15)
        {
            "Updating…"
        } else {
            "Unavailable"
        };
        let battery = self.battery.get();
        let wave = if !battery.charging || self.reduced_motion() {
            0.0
        } else {
            (self.started.elapsed().as_secs_f32() * 3.0) % std::f32::consts::TAU
        };
        let weather_text = weather
            .as_ref()
            .map_or(weather_placeholder, |value| &value.display);
        let weather_condition = weather.as_ref().map(|value| value.condition);
        let contrast = settings.high_contrast || self.system_contrast.get();
        let opacity = settings.opacity;
        let tint = settings.tint;
        let icon_size = settings.icon_size;
        let icon_cache_rev = self.icon_cache_rev.get();
        let panel_open = self.panel.open.get();
        let panel_dock = self.panel_dock.get();
        let editing = self.editing.get();
        for dock in targets {
            let layout = dock.layout.get();
            let sampler = dock.sampler.borrow();
            let visual = dock.visual.borrow();
            let reading = status::Reading::new(battery, wave, weather_text, weather_condition);
            let dock_panel_open =
                panel_open && panel_dock.is_none_or(|opened_on| opened_on == dock.hwnd);
            let frame_hash = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                layout.hash_into(&mut hasher);
                visual.hash_into(&mut hasher);
                sampler.revision().hash(&mut hasher);
                sampler.frame().is_some().hash(&mut hasher);
                icon_cache_rev.hash(&mut hasher);
                contrast.hash(&mut hasher);
                crate::theme::revision().hash(&mut hasher);
                opacity.hash(&mut hasher);
                tint.hash(&mut hasher);
                icon_size.hash(&mut hasher);
                dock_panel_open.hash(&mut hasher);
                editing.hash(&mut hasher);
                reading.battery.level.hash(&mut hasher);
                reading.battery.charging.hash(&mut hasher);
                reading.battery.plugged.hash(&mut hasher);
                reading.wave.to_bits().hash(&mut hasher);
                reading.weekday.hash(&mut hasher);
                reading.date.hash(&mut hasher);
                reading.time.hash(&mut hasher);
                reading.meridiem.hash(&mut hasher);
                reading.weather.hash(&mut hasher);
                reading.condition.hash(&mut hasher);
                for (key, item) in item_keys.iter().zip(&items) {
                    key.hash(&mut hasher);
                    item.indicator.hash(&mut hasher);
                    item.icon.is_some().hash(&mut hasher);
                }
                hasher.finish().max(1)
            };
            let unchanged = !include_hidden && dock.last_frame_hash.get() == frame_hash && {
                let prev = dock.last_widgets.borrow();
                prev.len() == items.len() && prev.iter().zip(&items).all(|(a, b)| a == &b.widget)
            };
            if unchanged {
                crate::perf::record_repaint(false);
                continue;
            }
            dock.renderer.borrow_mut().draw(
                dock.hwnd,
                Frame {
                    layout,
                    backdrop: sampler.frame(),
                    backdrop_revision: sampler.revision(),
                    visual: &visual,
                    items: &items,
                    material: glass::Material {
                        scale: layout.scale,
                        contrast,
                        opacity,
                        tint,
                    },
                    icon_size,
                    panel_open: dock_panel_open,
                    editing,
                    status: reading,
                },
            )?;
            dock.last_frame_hash.set(frame_hash);
            let mut prev = dock.last_widgets.borrow_mut();
            prev.clear();
            prev.extend(items.iter().map(|item| item.widget.clone()));
            crate::perf::record_repaint(true);
        }
        Ok(())
    }

    fn draw_single_or_report(&self, dock: &DockWindow) {
        if let Err(error) = self.draw_docks(Some(dock), true)
            && self.first_error.replace(false)
        {
            self.message("Dock rendering failed", &error.to_string());
        }
    }

    fn draw_or_report(&self) {
        if let Err(error) = self.draw()
            && self.first_error.replace(false)
        {
            self.message("Dock rendering failed", &error.to_string());
        }
    }

    fn render_soon(&self) {
        if !self.render_pending.replace(true) {
            unsafe {
                let _ = PostMessageW(Some(self.dock), RENDER, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn animate(&self) {
        let reduced = self.reduced_motion();
        let now = Instant::now();
        let mut moving = false;
        for dock in self.docks_snapshot() {
            let layout = dock.layout.get();
            moving |= dock.visual.borrow_mut().tick(now, reduced, layout);
        }
        self.draw_or_report();
        let panel_moving = self.panel.tick();
        if moving || panel_moving {
            self.pacer.next_frame();
        }
    }

    fn reduced_motion(&self) -> bool {
        self.reduced_motion_with(&self.settings.borrow())
    }

    fn reduced_motion_with(&self, settings: &Settings) -> bool {
        settings.reduced_motion || !self.system_motion.get()
    }

    fn open_panel(&self, keyboard: bool) {
        let target = if keyboard {
            self.dock_at_point(cursor())
        } else {
            self.active_dock()
        };
        self.active_dock.set(target.hwnd);
        self.hide_preview();
        self.resource_monitor.hide();
        if self.panel.open.get() {
            self.dismiss_panel(true, true);
            return;
        }
        self.panel_dock.set(Some(target.hwnd));
        let foreground = unsafe { GetForegroundWindow() };
        if foreground != self.panel.hwnd {
            self.panel.prior.set(if self.is_dock_window(foreground) {
                self.dock_prior.get()
            } else {
                foreground
            });
        }
        self.panel.reset_query();
        // Spotlight's place, however it was opened.
        self.panel.set_centered(Some(cursor()));
        self.refresh_rows(false);
        self.refresh_documents();
        self.position_panel();
        self.panel.show(!self.reduced_motion());
        self.capture_backdrops(false);
        self.render_soon();
    }

    fn dismiss_panel(&self, restore: bool, animate: bool) {
        if self.panel.open.get() {
            self.queue_file_search(None);
            self.picker_drag.borrow_mut().take();
            self.set_insertion_marker(None);
            self.panel.close(animate && !self.reduced_motion(), restore);
            self.panel_dock.set(None);
            self.render_soon();
        }
    }

    fn finish_panel_drag(&self) {
        // Where it was dragged holds until it closes; it opens centred again.
        if self.panel.finish_drag() {
            self.position_panel();
            self.capture_backdrops(false);
        }
    }

    fn position_panel(&self) {
        let dock = self
            .panel_dock
            .get()
            .and_then(|hwnd| self.dock_for(hwnd))
            .unwrap_or_else(|| self.active_dock());
        let settings = self.settings.borrow();
        let layout = dock.layout.get();
        let material = glass::Material {
            scale: layout.scale,
            contrast: settings.high_contrast || self.system_contrast.get(),
            opacity: settings.opacity,
            tint: settings.tint,
        };
        drop(settings);
        self.panel.position(layout, dock.area.get(), material);
    }

    fn refresh_rows(&self, keep_selection: bool) {
        self.fill_rows(keep_selection);
        // The bar opens into results, and closes back, with what is typed.
        if self.panel.open.get() {
            self.position_panel();
        }
    }

    fn browse(&self, index: usize) {
        let Some(&(prefix, _)) = crate::panel::BROWSE.get(index) else {
            return;
        };
        self.panel.set_query(prefix);
        self.refresh_rows(false);
        match index {
            1 => self.refresh_documents(),
            2 => self.refresh_windows(),
            _ => {}
        }
        unsafe {
            let _ = SetFocus(Some(self.panel.edit));
            let _ = InvalidateRect(Some(self.panel.hwnd), None, false);
        }
    }

    fn fill_rows(&self, keep_selection: bool) {
        let raw = self.panel.query();
        // Nothing is listed until something is asked for, as in Spotlight.
        if raw.trim().is_empty() {
            self.queue_file_search(None);
            self.last_query.replace(raw);
            self.panel.update_rows(Vec::new(), String::new(), false);
            return;
        }
        if let Some(query) = crate::clipboard::query(&raw) {
            let rows = crate::clipboard::merge_clips(
                &self.settings.borrow().pinned_clips,
                &self.clipboard_history.borrow(),
                query,
                9,
            )
            .into_iter()
            .map(|(_, text)| Row::Clipboard { text })
            .collect::<Vec<_>>();
            let status = if rows.is_empty() {
                "No copied text matches."
            } else {
                "↑ ↓ Select    Enter Paste    Ctrl+P Pin"
            };
            self.last_query.replace(raw);
            self.panel.update_rows(rows, status.into(), keep_selection);
            return;
        }
        if let Some(query) = crate::window_search::query(&raw) {
            self.queue_file_search(None);
            let rows =
                crate::window_search::rows(query, &self.windows.borrow(), &self.index.borrow());
            let status = if rows.is_empty() {
                "No open windows match. Ctrl+Tab returns to apps."
            } else {
                "↑ ↓ Select    Enter Switch    Ctrl+Tab Apps"
            };
            self.last_query.replace(raw);
            self.panel.update_rows(rows, status.into(), keep_selection);
            return;
        }
        if let Some(needle) = raw.trim().strip_prefix("apps:") {
            self.queue_file_search(None);
            let settings = self.settings.borrow();
            let index = self.index.borrow();
            let mut all = settings
                .pins
                .iter()
                .chain(&settings.recent_apps)
                .chain(index.iter())
                .filter(|app| app.is_app())
                .cloned()
                .collect::<Vec<_>>();
            if !needle.trim().is_empty() {
                all = apps::search(needle.trim(), &index, &all, &[], &settings.recent);
                all.retain(App::is_app);
            }
            let mut rows: Vec<Row> = Vec::new();
            for app in all {
                if rows.len() == 9 {
                    break;
                }
                if !rows
                    .iter()
                    .any(|row| row.app().is_some_and(|item| item.same_destination(&app)))
                {
                    rows.push(Row::App {
                        app,
                        category: "App",
                    });
                }
            }
            drop((settings, index));
            let status = if rows.is_empty() {
                "No app matches."
            } else {
                "↑ ↓ Select    Enter Open    Ctrl+P Pin"
            };
            self.last_query.replace(raw);
            self.panel.update_rows(rows, status.into(), keep_selection);
            return;
        }
        let (query, files_only) = file_search::scope(&raw);
        self.queue_file_search(file_search::can_search(query).then_some(query));
        let settings = self.settings.borrow();
        let mut rows: Vec<Row> = Vec::new();
        let catalog = self.index.borrow();
        let recent_documents = self.recent_documents.borrow();
        let recent_docs: Vec<_> = settings
            .recent_documents
            .iter()
            .chain(recent_documents.iter())
            .cloned()
            .collect();
        let mut add = |items: &[App], category, count| {
            let initial = rows.len();
            for app in items {
                if rows.len() - initial >= count {
                    break;
                }
                let app = app.with_known_command(&catalog);
                let app = app.installed_alias(&catalog);
                if !rows
                    .iter()
                    .any(|row| row.app().is_some_and(|item| item.same_destination(app)))
                {
                    rows.push(Row::App {
                        app: app.clone(),
                        category,
                    });
                }
            }
        };
        if query.is_empty() && files_only {
            add(&recent_docs, "Recent document", 9);
        } else if !query.is_empty() {
            let mut destinations = self
                .documents
                .iter()
                .chain(settings.destinations.iter())
                .chain(settings.pins.iter())
                .cloned()
                .collect::<Vec<_>>();
            let mut index = self.index.borrow().clone();
            index.extend(settings.recent_apps.iter().cloned());
            destinations.extend(recent_docs.iter().cloned());
            let path = query.trim_matches(|c: char| c.is_whitespace() || c == '"');
            if let Some(app) = App::parse_path(path) {
                add(&[app], "Path", 1);
            }
            let matches = if files_only {
                let known_files = destinations
                    .into_iter()
                    .filter(App::is_document)
                    .collect::<Vec<_>>();
                apps::search(query, &[], &known_files, &[], &settings.recent)
            } else {
                apps::search(
                    query,
                    &index,
                    &destinations,
                    &apps::actions(),
                    &settings.recent,
                )
            };
            for app in matches {
                let category = if recent_docs.iter().any(|item| item.key() == app.key()) {
                    "Recent document"
                } else if self
                    .documents
                    .iter()
                    .chain(settings.destinations.iter())
                    .any(|item| item.key() == app.key())
                {
                    "Pinned"
                } else if app.is_document() {
                    "File"
                } else if app.is_action() {
                    "Windows action"
                } else {
                    "App"
                };
                if !rows
                    .iter()
                    .any(|row| row.app().is_some_and(|item| item.same_destination(&app)))
                {
                    rows.push(Row::App { app, category });
                }
            }
        }
        let file_search = self.file_search.borrow();
        if let file_search::Results::Ready(files) = &file_search.results {
            let indexed_rows = files
                .iter()
                .filter(|file| {
                    !rows
                        .iter()
                        .any(|row| row.app().is_some_and(|item| item.same_destination(file)))
                })
                .take(9)
                .map(|file| Row::App {
                    app: file.clone(),
                    category: "File",
                })
                .collect::<Vec<_>>();
            let insertion = rows.len().min(3);
            rows.splice(insertion..insertion, indexed_rows);
        }
        if !files_only
            && !query.trim().is_empty()
            && let Some(value) = crate::calculator::eval(query, false).map(crate::calculator::show)
        {
            rows.insert(
                0,
                Row::Calculation {
                    expression: query.trim().into(),
                    value,
                },
            );
        }
        if !files_only && !query.trim().is_empty() {
            let custom_match = {
                let settings = self.settings.borrow();
                crate::web_search::custom_shortcut(query, &settings.search_shortcuts)
                    .map(|(engine, url)| (engine.to_owned(), url))
            };
            if let Some((engine, url)) = custom_match.or_else(|| {
                crate::web_search::shortcut(query).map(|(engine, url)| (engine.to_owned(), url))
            }) {
                rows.insert(
                    0,
                    Row::App {
                        app: apps::action(
                            &format!(
                                "Search {engine} for {}",
                                query.split_once(' ').map_or("", |(_, terms)| terms.trim())
                            ),
                            &url,
                        ),
                        category: "Web search",
                    },
                );
            } else if let Some(url) = crate::web_search::address(query) {
                rows.insert(
                    0,
                    Row::App {
                        app: apps::action(&format!("Open {url}"), &url),
                        category: "Web address",
                    },
                );
            }
        }
        rows.truncate(9);
        let status = match &file_search.results {
            file_search::Results::Pending => "Searching indexed files…",
            file_search::Results::Unavailable => {
                "File index unavailable. Check Windows Search settings."
            }
            _ if files_only && query.is_empty() && rows.is_empty() => {
                "Type a file name or words from the file."
            }
            _ if files_only && !file_search::can_search(query) && rows.is_empty() => {
                "Type at least two characters."
            }
            _ if rows.is_empty() && files_only => "No files matched in the Windows index.",
            _ if rows.is_empty() && matches!(self.index_status.get(), IndexStatus::Loading) => {
                "Indexing the Windows Start menu…"
            }
            _ if rows.is_empty() && matches!(self.index_status.get(), IndexStatus::Failed) => {
                "App index unavailable. Try Refresh app index."
            }
            _ if rows.is_empty() => "No matching apps or indexed files.",
            _ if rows
                .iter()
                .any(|row| matches!(row, Row::Calculation { .. })) =>
            {
                "↑ ↓ Select    Enter Paste result    Ctrl+Tab Windows"
            }
            _ => "↑ ↓ Select    Enter Open    Ctrl+P Pin    Ctrl+Tab Windows",
        };
        drop(file_search);
        drop(settings);
        self.last_query.replace(raw);
        self.panel.update_rows(rows, status.into(), keep_selection);
    }

    fn queue_file_search(&self, query: Option<&str>) {
        if !self.file_search.borrow_mut().set_query(query) {
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.dock), FILE_SEARCH_DEBOUNCE);
            if query.is_some() && SetTimer(Some(self.dock), FILE_SEARCH_DEBOUNCE, 160, None) == 0 {
                self.file_search.borrow_mut().debounce_elapsed();
                self.start_file_search();
            }
        }
    }

    fn start_file_search(&self) {
        let request = self.file_search.borrow_mut().take_request();
        if let Some((generation, query)) = request {
            self.work(move || Event::IndexedFiles(generation, file_search::find(&query)));
        }
    }

    fn pin_selected(&self) {
        self.finish_search();
        if let Some(text) = self.panel.selected_clipboard_text() {
            {
                let mut settings = self.settings.borrow_mut();
                crate::clipboard::toggle_pin(&mut settings.pinned_clips, &text);
            }
            if let Err(error) = self.settings.borrow().save(&self.settings_file) {
                self.message("Could not save pinned clip", &error.to_string());
            }
            self.refresh_rows(true);
            return;
        }
        let Some(app) = self.panel.selected() else {
            return;
        };
        if app.is_action() {
            return;
        }
        if app.is_app() {
            self.pin_app(app);
        } else {
            let mut settings = self.settings.borrow_mut();
            if settings
                .destinations
                .iter()
                .any(|pin| pin.key() == app.key())
                || self
                    .documents
                    .as_ref()
                    .is_some_and(|docs| docs.key() == app.key())
            {
                return;
            }
            if settings.destinations.len() >= 40 {
                drop(settings);
                self.message(
                    "Pinned destinations",
                    "Remove a pinned destination to make room.",
                );
                return;
            }
            settings.destinations.insert(0, app);
            drop(settings);
            self.save();
            self.refresh_rows(true);
        }
    }

    fn pin_app(&self, app: App) {
        let catalog = self.index.borrow();
        let app = app.with_known_command(&catalog);
        let mut settings = self.settings.borrow_mut();
        if settings
            .pins
            .iter()
            .any(|pin| pin.with_known_command(&catalog).same_destination(&app))
        {
            return;
        }
        if settings.pins.len() >= MAX_PINS {
            drop(settings);
            self.message(
                "Dock is full",
                "Remove a pin from its dock menu to make room.",
            );
            return;
        }
        settings.show_app(&app);
        settings.pins.push(app.clone());
        drop(settings);
        drop(catalog);
        self.changed_pins();
        self.offer_social_setup(Widget::of(&app));
    }

    fn changed_pins(&self) {
        self.save();
        self.update_studio();
        self.schedule_widgets();
        if let Err(error) = self.relayout() {
            self.message("Could not update dock", &error.to_string());
        }
        if self.panel.open.get() {
            self.refresh_rows(true);
        }
        self.schedule_refresh();
    }

    fn save(&self) {
        self.local_inputs_dirty.set(true);
        let result = self.settings.borrow().save(&self.settings_file);
        if let Err(error) = result {
            self.message("Settings could not be saved", &error.to_string());
        } else {
            self.recent_unsaved.set(false);
            self.screen_time_dirty.set(false);
            self.screen_time_checkpoint.set(Instant::now());
        }
    }

    fn open_window_switcher(&self) {
        if !self.panel.open.get() {
            self.open_panel(false);
        }
        self.panel.set_query("windows: ");
        self.refresh_rows(false);
        self.refresh_windows();
    }

    fn toggle_window_switcher(&self) {
        if crate::window_search::query(&self.panel.query()).is_some() {
            self.panel.reset_query();
            self.refresh_rows(false);
        } else {
            self.open_window_switcher();
        }
    }

    fn open_selection(&self) {
        self.finish_search();
        if let Some(window) = self.panel.selected_window() {
            if apps::activate(&window, false) {
                self.dismiss_panel(false, false);
            } else {
                self.refresh_windows();
            }
            return;
        }
        if let Some(text) = self.panel.selected_clipboard_text() {
            let prior = self.panel.prior.get();
            if !crate::clipboard::write_text(self.dock, &text) {
                self.message(
                    "Clipboard busy",
                    "Windows did not let GlassDrift update the clipboard. Try again.",
                );
                return;
            }
            self.dismiss_panel(false, false);
            if !prior.is_invalid() && unsafe { SetForegroundWindow(prior).as_bool() } {
                unsafe {
                    keybd_event(VK_CONTROL.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
                    keybd_event(b'V', 0, KEYBD_EVENT_FLAGS(0), 0);
                    keybd_event(b'V', 0, KEYEVENTF_KEYUP, 0);
                    keybd_event(VK_CONTROL.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                }
            }
            return;
        }
        if let Some(app) = self.panel.selected() {
            if matches!(&app.target, apps::Target::Action(uri) if uri == "glassdrift:widget-picker")
            {
                self.show_studio(Page::Widgets);
                return;
            }
            self.dismiss_panel(false, false);
            self.open_app(app);
        }
    }

    fn finish_search(&self) {
        if self.panel.query() != *self.last_query.borrow() {
            self.refresh_rows(false);
        }
    }

    fn capture_clipboard(&self) {
        if !self.settings.borrow().clipboard_history {
            return;
        }
        let Some(text) = crate::clipboard::read_text(self.dock) else {
            return;
        };
        let mut history = self.clipboard_history.borrow_mut();
        if history.front() == Some(&text) {
            return;
        }
        history.retain(|item| item != &text);
        history.push_front(text);
        history.truncate(20);
        drop(history);
        if crate::clipboard::query(&self.panel.query()).is_some() {
            self.refresh_rows(true);
        }
    }

    fn open_app(&self, app: App) {
        self.open_item(app, false);
    }

    fn open_item(&self, app: App, minimize_active: bool) {
        if matches!(&app.target, apps::Target::Action(uri) if uri == "glassdrift:calendar") {
            self.show_calendar(false);
            return;
        }
        if app.location().is_none() && app.name == "GlassDrift Settings" {
            self.show_studio(Page::Settings);
            return;
        }
        if matches!(&app.target, apps::Target::Action(uri) if uri == "glassdrift:photo-wallpaper") {
            self.choose_wallpaper(true);
            return;
        }
        if matches!(&app.target, apps::Target::Action(uri) if uri == "glassdrift:refresh-apps") {
            self.discover();
            return;
        }
        self.settings.borrow_mut().remember(&app);
        self.defer_save();
        if app.is_action() || app.is_document() {
            self.launch(app);
        } else {
            let catalog = self.index.borrow().clone();
            self.work(move || {
                let _apartment = apps::Apartment::enter();
                let mut app = app.with_known_command(&catalog);
                app.resolve_shortcut_identity();
                let matches = apps::windows()
                    .into_iter()
                    .filter_map(|mut window| {
                        window.normalize_browser_id(&catalog);
                        app.matches(&window).then_some(window)
                    })
                    .collect();
                Event::Activation(app, matches, minimize_active)
            });
        }
    }

    fn defer_save(&self) {
        self.recent_unsaved.set(true);
        unsafe {
            SetTimer(Some(self.dock), SAVE_RECENT, 350, None);
        }
    }

    // Middle-click launch follows Smooth's app-tile gesture. See THIRD_PARTY_NOTICES.md.
    fn launch_dock_app(&self, dock: HWND, point: POINT) {
        if self.editing.get() || self.pointer.get().is_some() {
            return;
        }
        let hit = self
            .dock_for(dock)
            .and_then(|dock| dock.layout.get().hit(point, &dock.visual.borrow()));
        let Some(Item::Pin(index)) = hit else {
            return;
        };
        let app = self
            .entries
            .borrow()
            .get(index)
            .filter(|app| app.is_app())
            .cloned();
        if let Some(app) = app {
            self.active_dock.set(dock);
            self.hide_preview();
            self.launch(app);
        }
    }

    fn launch(&self, app: App) {
        let app = app.installed_alias(&self.index.borrow()).clone();
        self.work_at_once(move || match apps::launch(&app) {
            Ok(()) => {
                let document = app.is_document()
                    && app
                        .location()
                        .is_some_and(|path| std::path::Path::new(path).is_file());
                Event::Launched(app, document)
            }
            Err(error) => Event::LaunchFailed(format!("{}\n\n{error}", app.name)),
        });
    }

    fn choose_window(&self, app: &App, windows: &[OpenWindow]) {
        let entries: Vec<_> = windows
            .iter()
            .take(25)
            .enumerate()
            .map(|(index, window)| (index + 1, window.title.as_str(), false))
            .collect();
        let choice = self.popup(self.active_dock().hwnd, cursor(), &entries);
        if let Some(window) = choice.checked_sub(1).and_then(|index| windows.get(index))
            && !apps::activate(window, false)
        {
            self.launch(app.clone());
        }
    }

    fn clicked(&self, item: Item, press_x: Option<i32>) {
        self.hide_preview();
        let opens_monitor = matches!(item, Item::Pin(index) if self.entries.borrow().get(index).and_then(Widget::of) == Some(Widget::SystemMonitor));
        if !opens_monitor && self.resource_monitor.visible() {
            self.resource_monitor.hide();
        }
        let opens_tray = item == Item::Hidden
            || matches!(item, Item::Pin(index) if self.entries.borrow().get(index).and_then(Widget::of) == Some(Widget::Tray));
        if !opens_tray && self.tray_flyout.visible() {
            self.tray_flyout.hide();
            self.tray_dock.set(None);
            unsafe {
                let _ = KillTimer(Some(self.dock), TRAY_DISMISS);
            }
        }
        match item {
            Item::Brand => {
                self.dismiss_panel(false, false);
                if self.media_panel.visible() {
                    self.media_panel.hide();
                    self.sync_media_active();
                }
                self.toggle_launcher();
            }
            Item::Search => self.open_panel(false),
            Item::Battery => self.launch(apps::action("Power & battery", "ms-settings:powersleep")),
            Item::Hidden => self.toggle_overflow(),
            Item::Date => self.show_calendar(false),
            Item::Weather => self.show_calendar(true),
            Item::Pin(index) => {
                let app = self.entries.borrow().get(index).cloned();
                if let Some(app) = app {
                    if let Some(widget) = Widget::of(&app) {
                        if widget == Widget::QuickToggles {
                            self.quick_tile_clicked(index, press_x);
                        } else {
                            self.widget_clicked(index, widget, press_x);
                        }
                    } else {
                        self.open_item(app, true);
                    }
                }
            }
        }
    }

    fn mouse_move(&self, hwnd: HWND, point: POINT) {
        if self.resize.get().is_some() {
            return;
        }
        let Some(dock) = self.dock_for(hwnd) else {
            return;
        };
        let layout = dock.layout.get();
        if self.is_drag(hwnd, layout, point)
            && matches!(dock.visual.borrow().pressed, Some(Item::Pin(_)))
        {
            let next = layout.pin_insertion(point, self.settings.borrow().pins.len());
            self.set_insertion_marker(next.map(|index| (hwnd, index)));
            return;
        }
        let item = layout.hit(point, &dock.visual.borrow());
        for other in self.docks_snapshot() {
            if other.hwnd != hwnd {
                let mut visual = other.visual.borrow_mut();
                (visual.hover, visual.pointer) = (None, None);
            }
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut track);
        }
        let mut visual = dock.visual.borrow_mut();
        visual.pointer = Some(point.x as f32 / layout.scale);
        let unchanged = visual.hover == item;
        visual.hover = item;
        drop(visual);
        // The magnification follows every movement, not only a change of item.
        self.render_soon();
        if unchanged {
            return;
        }
        self.hover_dock.set(item.map(|_| hwnd));
        self.hide_preview();
        if matches!(item, Some(Item::Pin(_))) {
            unsafe {
                SetTimer(Some(self.dock), HOVER_PREVIEW, 480, None);
            }
        }
    }

    fn mouse_down(&self, hwnd: HWND, point: POINT) {
        let Some(dock) = self.dock_for(hwnd) else {
            return;
        };
        self.active_dock.set(hwnd);
        self.media_panel.hide();
        self.hide_preview();
        let layout = dock.layout.get();
        if let Some(edge) = layout.resize_edge(point) {
            let pointer = cursor();
            let settings = self.settings.borrow();
            self.resize.set(Some(match edge {
                ResizeEdge::Top => DockResize::Height {
                    start: pointer.y,
                    initial: settings.dock_size,
                    dpi_scale: layout.dpi_scale,
                },
                ResizeEdge::Left | ResizeEdge::Right => DockResize::Width {
                    start: pointer.x,
                    initial: settings.dock_width,
                    layout,
                    direction: if matches!(edge, ResizeEdge::Left) {
                        -1
                    } else {
                        1
                    },
                },
            }));
            drop(settings);
            {
                let mut visual = dock.visual.borrow_mut();
                (visual.hover, visual.pointer) = (None, None);
            }
            self.hover_dock.set(None);
            unsafe {
                SetCapture(hwnd);
                SetTimer(Some(self.dock), DOCK_RESIZE, 16, None);
            }
            return;
        }
        if self.editing.get()
            && let Some(index) = layout.remove_at(point)
        {
            self.remove_pressed.set(Some((hwnd, index)));
            unsafe {
                SetCapture(hwnd);
            }
            return;
        }
        let item = layout.hit(point, &dock.visual.borrow());
        if item.is_none() {
            return;
        }
        self.pointer.set(Some((hwnd, point)));
        dock.visual.borrow_mut().pressed = item;
        unsafe {
            SetCapture(hwnd);
        }
        self.draw_or_report();
    }

    fn hide_preview(&self) {
        unsafe {
            let _ = KillTimer(Some(self.dock), HOVER_PREVIEW);
        }
        if let Some(preview) = self.preview.borrow_mut().as_mut() {
            preview.hide();
        }
    }

    fn clear_all_hover(&self) {
        self.hover_dock.set(None);
        for dock in self.docks_snapshot() {
            let mut visual = dock.visual.borrow_mut();
            (visual.hover, visual.pointer) = (None, None);
        }
    }

    fn activate_preview_window(&self, handle: isize) {
        let window = self
            .windows
            .borrow()
            .iter()
            .find(|window| window.handle == handle)
            .cloned();
        self.hide_preview();
        self.clear_all_hover();
        if let Some(window) = window {
            let _ = apps::activate(&window, false);
        }
        self.render_soon();
    }

    fn preview_pointer_left(&self) {
        let pointer = cursor();
        if let Some(preview) = self.preview.borrow().as_ref()
            && preview.contains(pointer)
        {
            return;
        }
        if let Some(dock) = self.hover_dock.get().and_then(|hwnd| self.dock_for(hwnd)) {
            let mut client = pointer;
            if unsafe { ScreenToClient(dock.hwnd, &mut client) }.as_bool() {
                let visual = dock.visual.borrow();
                let hover = visual.hover;
                if dock.layout.get().hit(client, &visual) == hover
                    && hover.is_some_and(|item| matches!(item, Item::Pin(_)))
                {
                    return;
                }
            }
        }
        self.clear_all_hover();
        self.hide_preview();
        self.render_soon();
    }

    fn show_preview(&self) {
        unsafe {
            let _ = KillTimer(Some(self.dock), HOVER_PREVIEW);
        }
        let Some(dock) = self.hover_dock.get().and_then(|hwnd| self.dock_for(hwnd)) else {
            return;
        };
        let Some(item @ Item::Pin(index)) = dock.visual.borrow().hover else {
            return;
        };
        if self.paused.get()
            || self.editing.get()
            || !unsafe { IsWindowVisible(dock.hwnd).as_bool() }
            || self.panel.open.get()
            || self.pointer.get().is_some()
        {
            return;
        }
        let entries = self.entries.borrow();
        let Some(app) = entries.get(index) else {
            return;
        };
        let windows = self.windows.borrow();
        let mut matching: Vec<_> = windows
            .iter()
            .filter(|window| app.matches(window))
            .collect();
        let foreground = unsafe { GetForegroundWindow() }.0 as isize;
        if let Some(active) = matching
            .iter()
            .position(|window| window.handle == foreground)
        {
            matching.swap(0, active);
        }
        if !matching.is_empty()
            && let Some(preview) = self.preview.borrow_mut().as_mut()
        {
            preview.show(
                &app.name,
                &matching,
                dock.layout.get(),
                item,
                dock.area.get(),
            );
        }
    }

    fn mouse_up(&self, hwnd: HWND, point: POINT) {
        self.active_dock.set(hwnd);
        if self.resize.get().is_some() {
            self.resize_dock();
            self.finish_resize();
            unsafe {
                let _ = ReleaseCapture();
            }
            return;
        }
        let Some(dock) = self.dock_for(hwnd) else {
            return;
        };
        if let Some((pressed_hwnd, index)) = self.remove_pressed.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            if pressed_hwnd == hwnd
                && self.editing.get()
                && dock.layout.get().remove_at(point) == Some(index)
            {
                self.remove_entry(index);
            }
            return;
        }
        let layout = dock.layout.get();
        let dragged = self.is_drag(hwnd, layout, point);
        let pressed = {
            let mut visual = dock.visual.borrow_mut();
            visual.insertion = None;
            visual.pressed.take()
        };
        let Some((pressed_hwnd, start)) = self.pointer.take() else {
            return;
        };
        unsafe {
            let _ = ReleaseCapture();
        }
        if pressed_hwnd != hwnd {
            self.set_insertion_marker(None);
            self.draw_or_report();
            return;
        }
        let hit = layout.hit(point, &dock.visual.borrow());
        dock.visual.borrow_mut().hover = hit;
        self.hover_dock.set(hit.map(|_| hwnd));
        self.draw_or_report();
        if dragged && let Some(Item::Pin(from)) = pressed {
            self.finish_drag(hwnd, from, point);
            return;
        }
        if let Some(item) = hit.filter(|item| Some(*item) == pressed) {
            if !self.editing.get() || !matches!(item, Item::Pin(_)) {
                self.clicked(item, Some(start.x));
            }
            if !self.editing.get() && matches!(item, Item::Pin(_)) {
                unsafe {
                    SetTimer(Some(self.dock), HOVER_PREVIEW, 480, None);
                }
            }
        }
        self.schedule_refresh();
    }

    fn resize_dock(&self) {
        let Some(resize) = self.resize.get() else {
            return;
        };
        let pointer = cursor();
        let mut settings = self.settings.borrow_mut();
        let changed = match resize {
            DockResize::Height {
                start,
                initial,
                dpi_scale,
            } => {
                let delta = (start - pointer.y) as f32 / dpi_scale;
                let new = (f32::from(initial) + delta * 100.0 / 87.0).round().clamp(
                    f32::from(*DOCK_SIZE_RANGE.start()),
                    f32::from(*DOCK_SIZE_RANGE.end()),
                ) as u8;
                std::mem::replace(&mut settings.dock_size, new) != new
            }
            DockResize::Width {
                start,
                initial,
                layout,
                direction,
            } => {
                let delta = (pointer.x - start) * direction;
                let edge = if direction < 0 {
                    layout.display_left
                } else {
                    layout.display_left + layout.display_width - 1
                };
                let width = if delta > 0 && (pointer.x - edge).abs() <= 8 {
                    100.0
                } else {
                    ((layout.width + 2 * delta) as f32 * 1000.0 / layout.display_width as f32)
                        .round()
                        / 10.0
                };
                let new = if delta == 0 {
                    initial
                } else {
                    Some(width.clamp(1.0, 100.0))
                };
                std::mem::replace(&mut settings.dock_width, new) != new
            }
        };
        if changed {
            drop(settings);
            self.rebuild_dock();
        }
    }

    fn finish_resize(&self) {
        unsafe {
            let _ = KillTimer(Some(self.dock), DOCK_RESIZE);
        }
        let changed = self.resize.take().is_some_and(|resize| {
            let settings = self.settings.borrow();
            match resize {
                DockResize::Height { initial, .. } => settings.dock_size != initial,
                DockResize::Width { initial, .. } => settings.dock_width != initial,
            }
        });
        if changed {
            self.save();
            self.rebuild_dock();
        }
    }

    fn is_drag(&self, hwnd: HWND, layout: Layout, point: POINT) -> bool {
        self.pointer.get().is_some_and(|(pressed_hwnd, start)| {
            pressed_hwnd == hwnd && {
                let span = (point.x - start.x).abs().max((point.y - start.y).abs());
                span >= (8.0 * layout.scale).round() as i32
            }
        })
    }

    fn finish_drag(&self, hwnd: HWND, from: usize, point: POINT) {
        let Some(dock) = self.dock_for(hwnd) else {
            return;
        };
        let layout = dock.layout.get();
        let mut settings = self.settings.borrow_mut();
        let count = settings.pins.len();
        if layout.dragged_outside(point) {
            drop(settings);
            self.remove_entry(from);
        } else if let Some(insertion) = layout.pin_insertion(point, count) {
            if from < count {
                let to = insertion - usize::from(insertion > from);
                if from == to {
                    return;
                }
                let app = settings.pins.remove(from);
                settings.pins.insert(to, app);
                for target in self.docks_snapshot() {
                    target
                        .visual
                        .borrow_mut()
                        .reordered(target.layout.get(), from, to);
                }
            } else if count < MAX_PINS {
                let Some(app) = self.entries.borrow().get(from).cloned() else {
                    return;
                };
                if settings.pins.iter().any(|pin| pin.same_destination(&app)) {
                    return;
                }
                settings.pins.insert(insertion, app);
            } else {
                return;
            }
            drop(settings);
            self.changed_pins();
            self.render_soon();
        }
    }

    fn drop_files(&self, hwnd: HWND, handle: HDROP) {
        self.active_dock.set(hwnd);
        let mut point = POINT::default();
        unsafe {
            let _ = DragQueryPoint(handle, &mut point);
            let paths = drop_paths(handle);
            DragFinish(handle);
            self.pin_dropped(hwnd, paths, point);
        }
    }

    fn pin_dropped(&self, hwnd: HWND, paths: Vec<String>, point: POINT) -> bool {
        let Some(dock) = self.dock_for(hwnd) else {
            return false;
        };
        let mut settings = self.settings.borrow_mut();
        let remaining = MAX_PINS.saturating_sub(settings.pins.len());
        let Some(mut index) = dock.layout.get().drop_insertion(point, settings.pins.len()) else {
            return false;
        };
        let original = settings.pins.len();
        let catalog = self.index.borrow();
        for mut app in paths.iter().filter_map(|path| App::parse_path(path)) {
            if settings.pins.len() - original >= remaining {
                break;
            }
            app.resolve_desktop_shortcut();
            if settings
                .pins
                .iter()
                .any(|pin| pin.with_known_command(&catalog).same_destination(&app))
            {
                continue;
            }
            settings.show_app(&app);
            settings.pins.insert(index, app);
            index += 1;
        }
        let changed = settings.pins.len() != original;
        drop(catalog);
        drop(settings);
        if changed {
            self.changed_pins();
        }
        changed
    }

    fn focus_dock(&self) {
        let previous = unsafe { GetForegroundWindow() };
        if !self.is_dock_window(previous) {
            self.dock_prior.set(previous);
        }
        let target_hwnd = self.active_dock().hwnd;
        for dock in self.docks_snapshot() {
            if dock.hwnd != target_hwnd {
                dock.visual.borrow_mut().focus = None;
                self.update_dock_focus_tooltip(&dock);
            }
        }
        self.reveal_dock();
        let target = self.active_dock();
        target.visual.borrow_mut().focus = target.layout.get().items().next();
        unsafe {
            let _ = SetForegroundWindow(target.hwnd);
            let _ = SetFocus(Some(target.hwnd));
        }
        self.update_dock_focus_tooltip(&target);
        self.render_soon();
    }

    fn update_dock_focus_tooltip(&self, dock: &DockWindow) {
        let focus = dock.visual.borrow().focus;
        if let Some(tooltips) = dock.tooltips.borrow_mut().as_mut() {
            tooltips.focus(dock.layout.get(), focus);
        }
    }

    fn dock_key(&self, hwnd: HWND, key: u16) {
        let Some(dock) = self.dock_for(hwnd) else {
            return;
        };
        self.active_dock.set(hwnd);
        let focus = dock.visual.borrow().focus;
        let items: Vec<_> = dock.layout.get().items().collect();
        match key {
            x if x == VK_ESCAPE.0 => {
                if self.editing.get() {
                    self.set_editing(false);
                }
                dock.visual.borrow_mut().focus = None;
                let previous = self.dock_prior.take();
                if !previous.is_invalid() {
                    unsafe {
                        let _ = SetForegroundWindow(previous);
                    }
                }
            }
            x if x == VK_LEFT.0 || x == VK_RIGHT.0 || x == VK_TAB.0 => {
                let index = items
                    .iter()
                    .position(|item| Some(*item) == focus)
                    .unwrap_or(0);
                let next = if x == VK_LEFT.0 {
                    (index + items.len() - 1) % items.len()
                } else {
                    (index + 1) % items.len()
                };
                dock.visual.borrow_mut().focus = Some(items[next]);
            }
            x if x == VK_RETURN.0 || x == VK_SPACE.0 => {
                if let Some(Item::Pin(index)) = focus
                    && self.editing.get()
                {
                    self.remove_entry(index);
                } else if let Some(item) = focus {
                    self.clicked(item, None);
                }
            }
            x if x == VK_DELETE.0 && self.editing.get() => {
                if let Some(Item::Pin(index)) = focus {
                    self.remove_entry(index);
                }
            }
            _ => return,
        }
        if let Some(dock) = self.dock_for(hwnd) {
            self.update_dock_focus_tooltip(&dock);
        }
        self.render_soon();
    }

    fn pin_menu(&self, index: usize, point: POINT) {
        self.hide_preview();
        let Some(app) = self.entries.borrow().get(index).cloned() else {
            return;
        };
        if let Some(widget) = Widget::of(&app) {
            if widget == Widget::NowPlaying {
                self.show_media_panel(index);
            } else {
                self.media_panel.hide();
                self.widget_menu(widget, point);
            }
            return;
        }
        let pinned = self.settings.borrow().pins.iter().position(|pin| {
            pin.with_known_command(&self.index.borrow())
                .same_destination(&app)
        });
        let running = self.windows_of(&app);
        let mut entries = vec![(1, &*app.name, false), (2, "Launch again", false)];
        if pinned.is_none() {
            entries.push((3, "Pin to dock", false));
        }
        entries.push((4, "Remove from dock", false));
        let close = if running.len() > 1 {
            format!("Close all {} windows", running.len())
        } else {
            "Close app".to_owned()
        };
        if !running.is_empty() {
            entries.push((5, &close, false));
        }
        let choice = self.popup(self.active_dock().hwnd, point, &entries);
        match choice {
            1 => self.open_app(app),
            2 => self.launch(app),
            3 => self.pin_app(app),
            4 => self.remove_dock_app(&app, index),
            5 => running.iter().for_each(apps::close),
            _ => {}
        }
    }

    /// The open windows of an app, told apart as the running dots are: by the
    /// app's own match, or by what each window says it belongs to.
    fn windows_of(&self, app: &App) -> Vec<OpenWindow> {
        let explorer = apps::default_pins().remove(0);
        let index = self.index.borrow();
        let mut app = app.with_known_command(&index);
        app.resolve_shortcut_identity();
        let mut windows = self.windows.borrow().clone();
        windows.retain_mut(|window| {
            window.normalize_browser_id(&index);
            app.matches(window)
                || window
                    .application(&index, &explorer)
                    .is_some_and(|owner| owner.same_destination(&app))
        });
        windows
    }

    fn remove_entry(&self, index: usize) {
        self.hide_preview();
        let Some(app) = self.entries.borrow().get(index).cloned() else {
            return;
        };
        self.remove_dock_app(&app, index);
    }

    fn remove_dock_app(&self, app: &App, index: usize) {
        let app = app.with_known_command(&self.index.borrow());
        self.settings.borrow_mut().remove_from_dock(&app);
        let focused_hwnd = self
            .docks_snapshot()
            .into_iter()
            .find(|dock| dock.visual.borrow().focus.is_some())
            .map(|dock| dock.hwnd);
        for dock in self.docks_snapshot() {
            *dock.visual.borrow_mut() = Visual::default();
        }
        self.changed_pins();
        if let Some(dock) = focused_hwnd.and_then(|hwnd| self.dock_for(hwnd)) {
            let next = dock
                .layout
                .get()
                .items()
                .nth(index + 1)
                .unwrap_or(Item::Search);
            dock.visual.borrow_mut().focus = Some(next);
            self.update_dock_focus_tooltip(&dock);
            self.render_soon();
        }
    }

    fn set_editing(&self, editing: bool) {
        self.editing.set(editing);
        self.remove_pressed.set(None);
        self.hide_preview();
        self.update_tooltips();
        self.update_studio();
        self.render_soon();
    }

    fn result_menu(&self, point: POINT) {
        let Some(app) = self.panel.selected() else {
            return;
        };
        self.panel.menu_open.set(true);
        let pinned = self
            .settings
            .borrow()
            .destinations
            .iter()
            .any(|item| item.key() == app.key());
        let pin_label = if app.is_app() {
            "Pin to dock"
        } else if pinned {
            "Remove pinned destination"
        } else {
            "Pin destination"
        };
        let mut entries = vec![(1, "Open", false)];
        if !app.is_action() {
            entries.push((2, pin_label, false));
        }
        let photo = app
            .location()
            .filter(|path| app.is_document() && crate::wallpaper::supports_photo(path));
        if photo.is_some() {
            entries.extend([
                (0, "", false),
                (3, "Set wallpaper · Fill", false),
                (4, "Set wallpaper · Fit", false),
            ]);
        }
        let choice = self.popup(self.panel.hwnd, point, &entries);
        self.panel.menu_open.set(false);
        match choice {
            1 => self.open_selection(),
            2 if pinned => {
                self.settings
                    .borrow_mut()
                    .destinations
                    .retain(|item| item.key() != app.key());
                self.save();
                self.refresh_rows(true);
            }
            2 => self.pin_selected(),
            3 | 4 => {
                use windows::Win32::UI::Shell::{DWPOS_FILL, DWPOS_FIT};
                if let Some(photo) = photo {
                    let position = if choice == 3 { DWPOS_FILL } else { DWPOS_FIT };
                    match crate::wallpaper::apply(photo, position) {
                        Ok(()) => self.capture_backdrops(true),
                        Err(error) => {
                            self.message("Could not set photo wallpaper", &error.to_string())
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The app does not look for updates itself: the browser shows the releases.
    fn open_releases(&self) {
        self.open_app(apps::action(
            "GlassDrift releases",
            "https://github.com/Rajsitaula/glassdrift-oss/releases",
        ));
    }

    fn show_menu(&self, point: POINT) {
        self.hide_preview();
        let entries = [
            (1, "Quick access", false),
            (7, "Switch windows", false),
            (2, "Widgets", false),
            (3, "Settings", false),
            (9, "Check for updates", false),
            (
                4,
                if self.editing.get() {
                    "Done editing"
                } else {
                    "Edit dock"
                },
                false,
            ),
            (
                8,
                if self.settings.borrow().hide_taskbar {
                    "Show Windows taskbar"
                } else {
                    "Hide Windows taskbar"
                },
                false,
            ),
            (0, "", false),
            (
                5,
                if self.paused.get() {
                    "Show dock"
                } else {
                    "Hide dock"
                },
                false,
            ),
            (6, "Quit GlassDrift", false),
        ];
        let previous = unsafe { GetForegroundWindow() };
        if !self.is_dock_window(previous) {
            self.dock_prior.set(previous);
        }
        match self.popup(self.active_dock().hwnd, point, &entries) {
            1 => self.open_panel(false),
            7 => self.open_window_switcher(),
            2 => self.show_studio(Page::Widgets),
            3 => self.show_studio(Page::Settings),
            9 => self.open_releases(),
            4 => {
                self.set_editing(!self.editing.get());
                if self.editing.get() {
                    self.focus_dock();
                }
            }
            5 => {
                self.paused.set(!self.paused.get());
                self.rebuild_dock();
                self.show_dock();
                self.sync_taskbar();
            }
            8 => {
                let hide = !self.settings.borrow().hide_taskbar;
                self.settings.borrow_mut().hide_taskbar = hide;
                self.save();
                self.sync_taskbar();
                self.update_studio();
            }
            6 => unsafe {
                PostQuitMessage(0);
            },
            _ => {}
        }
    }

    /// The taskbar is away only while the dock is there to stand in for it.
    fn sync_taskbar(&self) {
        let Ok(path) = Settings::path() else {
            return;
        };
        if self.settings.borrow().hide_taskbar && !self.paused.get() {
            crate::taskbar::hide(&path);
            unsafe {
                SetTimer(Some(self.dock), TASKBAR_TICK, 500, None);
            }
        } else {
            unsafe {
                let _ = KillTimer(Some(self.dock), TASKBAR_TICK);
            }
            crate::taskbar::restore(&path);
        }
    }

    fn show_studio(&self, page: Page) {
        self.dismiss_panel(false, false);
        self.hide_preview();
        self.update_studio();
        let dock = self.active_dock();
        let layout = dock.layout.get();
        self.studio
            .show(page, dock.area.get(), layout.origin.y, layout.dpi_scale);
    }

    fn widget_view(
        &self,
        settings: &Settings,
        widgets: &Widgets,
        kind: Widget,
    ) -> crate::widgets::WidgetView {
        let mut view = widgets.view(
            kind,
            settings.media_visualizer,
            settings.media_visualizer_appearance,
        );
        match kind {
            Widget::DockWeather => {
                if let Some(weather) = self.weather.borrow().as_ref() {
                    view.value = weather.display.clone();
                    view.detail = format!("{} · {}", weather.place, weather.condition);
                    view.active = true;
                    view.is_sample = false;
                } else if settings.weather_city.is_empty() {
                    view.value = "Set weather city".into();
                } else {
                    view.value = "Weather unavailable".into();
                    view.detail = settings.weather_city.clone();
                }
            }
            Widget::WorldClocks if !settings.world_clocks.is_empty() => {
                let (labels, times) = crate::widgets::world_times_for(&settings.world_clocks);
                view.world_labels = labels;
                view.world_times = times;
            }
            Widget::Upcoming => {
                let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                let today = calendar_date(now);
                let current = (now.wHour, now.wMinute);
                let remote = self.calendar_remote.borrow();
                let next = settings
                    .calendar_events
                    .iter()
                    .chain(remote.iter().flatten())
                    .filter_map(|event| Some((calendar_start(event)?, event)))
                    .filter(|&((date, time), _)| {
                        date > today || (date == today && time.is_none_or(|time| time >= current))
                    })
                    .min_by_key(|(start, _)| *start);
                if let Some(((date, time), event)) = next {
                    view.value = event.title.clone();
                    let when = time.map_or_else(
                        || "All day".into(),
                        |(hour, minute)| format!("{hour:02}:{minute:02}"),
                    );
                    view.detail = format!(
                        "{when} · {:04}-{:02}-{:02}",
                        date / 10_000,
                        date / 100 % 100,
                        date % 100
                    );
                } else {
                    view.value = "No upcoming events".into();
                }
            }
            _ => {}
        }
        view
    }

    fn update_studio(&self) {
        let settings = self.settings.borrow();
        let widgets = self.widgets.borrow();
        self.studio.sync(
            &settings,
            Widget::ALL.map(|item| self.widget_view(&settings, &widgets, item)),
            self.editing.get(),
            settings.high_contrast || self.system_contrast.get(),
        );
    }

    fn studio_command(&self, id: usize) {
        match id {
            0 => {
                let widgets = self.widgets.borrow();
                let settings = self.settings.borrow();
                self.studio.refresh_previews(
                    Widget::ALL.map(|item| self.widget_view(&settings, &widgets, item)),
                );
                return;
            }
            studio::UPDATES => {
                self.open_releases();
                return;
            }
            studio::TOOLS => {
                self.tools_menu(cursor());
                return;
            }
            studio::EDIT_DOCK => {
                self.set_editing(!self.editing.get());
                return;
            }
            studio::TASKBAR => {
                self.launch(apps::action(
                    "Windows taskbar settings",
                    "ms-settings:taskbar",
                ));
                return;
            }
            studio::WALLPAPER => {
                self.wallpaper_menu(cursor());
                return;
            }
            studio::CALENDAR => {
                self.studio.hide();
                self.show_calendar(false);
                return;
            }
            studio::DISPLAY => {
                self.display_menu();
                return;
            }
            studio::WIDGET..=studio::WIDGET_END => {
                self.toggle_widget(Widget::ALL[id - studio::WIDGET]);
                return;
            }
            studio::SHORTCUT..=32 => {
                let shortcut = studio::SHORTCUTS[id - studio::SHORTCUT];
                if !self.set_hotkey(shortcut) {
                    self.message(
                        "Shortcut unavailable",
                        &format!("{} is already in use or unavailable.", shortcut.label()),
                    );
                    return;
                }
                self.settings.borrow_mut().shortcut = shortcut;
            }
            _ => {
                let mut settings = self.settings.borrow_mut();
                match id {
                    10..=15 => {
                        let (value, step, low, high) = match id {
                            studio::OPACITY_DOWN | 11 => (&mut settings.opacity, 5i16, 65, 100),
                            studio::TINT_DOWN | 13 => (&mut settings.tint, 10i16, 0, 100),
                            studio::SIZE_DOWN | 15 => (&mut settings.icon_size, 2i16, 23, 34),
                            _ => unreachable!(),
                        };
                        let step = if id.is_multiple_of(2) { -step } else { step };
                        *value = (i16::from(*value) + step).clamp(low, high) as u8;
                    }
                    studio::SAMPLE => settings.sample_backdrop = !settings.sample_backdrop,
                    studio::THEME..=studio::THEME_END => {
                        settings.appearance = studio::APPEARANCES[id - studio::THEME];
                    }
                    studio::GLASS..=studio::GLASS_END => {
                        settings.glass_finish = studio::FINISHES[id - studio::GLASS];
                    }
                    studio::ACCENT..=studio::ACCENT_END => {
                        settings.accent = crate::accent::CHOICES[id - studio::ACCENT].to_owned();
                    }
                    studio::MOTION => settings.reduced_motion = !settings.reduced_motion,
                    studio::CONTRAST => settings.high_contrast = !settings.high_contrast,
                    studio::RECENT => settings.show_recent_apps = !settings.show_recent_apps,
                    studio::AUTO_HIDE => {
                        settings.auto_hide_fullscreen = !settings.auto_hide_fullscreen
                    }
                    studio::AUTO_HIDE_OVERLAP => {
                        settings.auto_hide_overlap = !settings.auto_hide_overlap;
                    }
                    studio::CLIPBOARD => settings.clipboard_history = !settings.clipboard_history,
                    studio::HIDE_TASKBAR => settings.hide_taskbar = !settings.hide_taskbar,
                    studio::RESTORE => settings.hidden_apps.clear(),
                    studio::AUTO_WIDTH => settings.dock_width = None,
                    _ => return,
                }
            }
        }
        if id == studio::HIDE_TASKBAR {
            self.sync_taskbar();
        }
        if id == studio::CLIPBOARD {
            if self.settings.borrow().clipboard_history {
                unsafe {
                    let _ =
                        windows::Win32::System::DataExchange::AddClipboardFormatListener(self.dock);
                }
                self.capture_clipboard();
            } else {
                unsafe {
                    let _ = windows::Win32::System::DataExchange::RemoveClipboardFormatListener(
                        self.dock,
                    );
                }
                self.clipboard_history.borrow_mut().clear();
            }
        }
        {
            let settings = self.settings.borrow();
            theme::set_accent(&settings.accent);
            theme::configure(settings.appearance, settings.glass_finish);
        }
        self.update_studio();
        if id == studio::CONTRAST {
            theme::set_high_contrast(
                self.system_contrast.get() || self.settings.borrow().high_contrast,
            );
            self.update_tooltips();
            self.calendar.set_high_contrast(
                self.system_contrast.get() || self.settings.borrow().high_contrast,
            );
        }
        self.save();
        self.rebuild_dock();
        if matches!(id, studio::AUTO_HIDE | studio::AUTO_HIDE_OVERLAP) {
            self.update_fullscreen();
            self.show_dock();
        }
    }

    fn display_menu(&self) {
        let system_dpi = unsafe { GetDpiForSystem().max(96) };
        let displays = enumerate_display_infos(system_dpi);
        let mut entries = vec![
            (
                1,
                "Primary display".to_string(),
                self.settings.borrow().dock_display == "primary",
            ),
            (
                2,
                "All displays".to_string(),
                self.settings.borrow().dock_display == "all",
            ),
            (0, String::new(), false),
        ];
        let mut targets = HashMap::new();
        for (index, monitor) in displays.iter().enumerate() {
            let name = &monitor.name;
            let id = format!("monitor:{name}");
            let label = format!("Display {}  ({name})", index + 1);
            entries.push((
                100 + index,
                label,
                self.settings.borrow().dock_display == id,
            ));
            targets.insert(100 + index, id);
        }
        let menu_items: Vec<_> = entries
            .iter()
            .map(|(id, text, checked)| (*id, text.as_str(), *checked))
            .collect();
        let owner = if unsafe { IsWindowVisible(self.studio.hwnd).as_bool() } {
            self.studio.hwnd
        } else {
            self.active_dock().hwnd
        };
        let choice = self.popup(owner, cursor(), &menu_items);
        let selected = match choice {
            1 => Some("primary".to_string()),
            2 => Some("all".to_string()),
            other => targets.get(&other).cloned(),
        };
        if let Some(selected) = selected {
            self.settings.borrow_mut().dock_display = selected;
            self.update_studio();
            self.save();
            self.rebuild_dock();
            self.update_fullscreen();
            self.show_dock();
        }
    }

    fn studio_drag(&self, canceled: bool) {
        let target = (!canceled)
            .then(|| self.dock_insertion_at(cursor()))
            .flatten();
        self.set_insertion_marker(target);
    }

    fn wallpaper_menu(&self, point: POINT) {
        let owner = if unsafe { IsWindowVisible(self.studio.hwnd).as_bool() } {
            self.studio.hwnd
        } else {
            self.active_dock().hwnd
        };
        let choice = self.popup(
            owner,
            point,
            &[
                (1, "Fill screen…", false),
                (2, "Fit to screen…", false),
                (0, "", false),
                (3, "Search Pixabay wallpapers…", false),
            ],
        );
        match choice {
            1 => self.choose_wallpaper(true),
            2 => self.choose_wallpaper(false),
            3 => self.open_wallpaper_browser(),
            _ => {}
        }
    }

    fn open_wallpaper_browser(&self) {
        self.hide_preview();
        self.dismiss_panel(false, false);
        self.studio.hide();
        self.tray_flyout.hide();
        self.media_panel.hide();
        self.resource_monitor.hide();
        let dock = self.active_dock();
        let layout = dock.layout.get();
        let area = dock.area.get();
        let min_size = crate::wallpaper::largest_monitor_size();
        let active_credit = crate::widget_data::online::read_current_wallpaper()
            .as_deref()
            .and_then(|path| crate::pixabay::credit_for_wallpaper_path(std::path::Path::new(path)));
        self.wallpaper_browser
            .show(area, layout.scale, min_size, active_credit);
        self.trigger_pixabay_search();
    }

    fn trigger_pixabay_search(&self) {
        let (generation, query) = self.wallpaper_browser.begin_search();
        self.work(move || Event::PixabaySearch(generation, crate::pixabay::search(&query)));
    }

    fn fetch_pixabay_thumbs(&self, hits: Vec<crate::pixabay::WallpaperHit>) {
        for hit in hits {
            let id = hit.id;
            self.work(move || {
                let pixels = crate::pixabay::fetch_thumbnail_bgra(
                    &hit,
                    wallpaper_browser::THUMB_W,
                    wallpaper_browser::THUMB_H,
                )
                .unwrap_or_default();
                Event::PixabayThumb(id, pixels)
            });
        }
    }

    fn download_and_apply_pixabay(&self, hit: crate::pixabay::WallpaperHit, all_monitors: bool) {
        let generation = self.wallpaper_browser.begin_download(hit.id);
        let screen = crate::wallpaper::largest_monitor_size();
        self.work(move || {
            Event::PixabayDownloaded(
                generation,
                crate::pixabay::download_wallpaper(&hit, screen),
                all_monitors,
            )
        });
    }

    fn handle_wallpaper_browser_action(&self, action: BrowserAction) {
        match action {
            BrowserAction::None => {}
            BrowserAction::Close => self.wallpaper_browser.hide(),
            BrowserAction::SearchNow => self.trigger_pixabay_search(),
            BrowserAction::FetchThumbs => {
                self.fetch_pixabay_thumbs(self.wallpaper_browser.visible_missing_thumbs());
            }
            BrowserAction::ConnectPixabay => self.connect_service(Widget::WallpaperGallery),
            BrowserAction::OpenUrl(url) => {
                let safe_url = crate::pixabay::sanitize_url_for_display(&url);
                if crate::pixabay::is_allowed_pixabay_url(&safe_url) {
                    self.launch(apps::action("Pixabay", &safe_url));
                }
            }
            BrowserAction::SetWallpaper { hit, all_monitors } => {
                self.download_and_apply_pixabay(hit, all_monitors);
            }
            BrowserAction::RightClickHit { hit, screen } => {
                let choice = self.popup(
                    self.wallpaper_browser.hwnd,
                    screen,
                    &[
                        (1, "Set as wallpaper (All monitors)", false),
                        (2, "Set as wallpaper (Primary display)", false),
                        (0, "", false),
                        (3, "Open on Pixabay", false),
                        (4, "Open author", false),
                    ],
                );
                match choice {
                    1 => self.download_and_apply_pixabay(hit, true),
                    2 => self.download_and_apply_pixabay(hit, false),
                    3 => {
                        if crate::pixabay::is_allowed_pixabay_url(&hit.page_url) {
                            self.launch(apps::action("Pixabay", &hit.page_url));
                        }
                    }
                    4 => {
                        let author_url = hit.author_url();
                        if crate::pixabay::is_allowed_pixabay_url(&author_url) {
                            self.launch(apps::action("Pixabay", &author_url));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn choose_wallpaper(&self, fill: bool) {
        use windows::Win32::UI::Shell::{DWPOS_FILL, DWPOS_FIT};
        let position = if fill { DWPOS_FILL } else { DWPOS_FIT };
        let owner = if unsafe { IsWindowVisible(self.studio.hwnd).as_bool() } {
            self.studio.hwnd
        } else {
            self.active_dock().hwnd
        };
        match crate::wallpaper::choose(owner, position) {
            Ok(true) => self.capture_backdrops(true),
            Ok(false) => {}
            Err(error) => self.message("Could not set photo wallpaper", &error.to_string()),
        }
    }

    fn toggle_widget(&self, widget: Widget) {
        let index = self
            .settings
            .borrow()
            .pins
            .iter()
            .position(|pin| Widget::of(pin) == Some(widget));
        if let Some(index) = index {
            self.settings.borrow_mut().pins.remove(index);
            self.changed_pins();
        } else {
            self.pin_app(widget.item());
        }
    }

    /// Tiles with two buttons act on the one that was pressed.
    fn widget_clicked(&self, index: usize, widget: Widget, press_x: Option<i32>) {
        let layout = self.active_dock().layout.get();
        // Where the press fell, from -0.5 at the slot's left edge to 0.5.
        let at = press_x.map_or(0.0, |px| {
            (px as f32 / layout.scale - layout.center(Item::Pin(index)))
                / layout.slot_width(index).max(1.0)
        });
        match widget {
            Widget::Microphone => self.toggle_mute(at < 0.0),
            Widget::NowPlayingBar if at > 0.34 => crate::media::send(crate::media::Command::Next),
            _ => self.activate_widget(widget),
        }
    }

    fn toggle_mute(&self, microphone: bool) {
        use crate::widget_data::{media, sample_local_probe};
        let previous = self.widgets.borrow().local.probe.clone();
        self.work(move || {
            let done = media::toggle_mute(microphone);
            Event::LocalProbe(
                sample_local_probe(&previous, true, false, false),
                (!done).then(|| "No audio device to mute.".to_owned()),
            )
        });
    }

    /// Clicks with their own meaning, ahead of the general data dialog.
    fn widget_shortcut(&self, widget: Widget) -> bool {
        use quick_panel::Page;
        let quick = |page| {
            let index = self
                .entries
                .borrow()
                .iter()
                .position(|app| Widget::of(app) == Some(widget));
            if let Some(index) = index {
                self.show_quick_panel(index, page);
            }
        };
        let open = |name: &str, target: &str| self.launch(apps::action(name, target));
        match widget {
            Widget::ScreenshotCapture => open("Screenshot", "ms-screenclip:"),
            Widget::Microphone => self.toggle_mute(true),
            Widget::Language => unsafe {
                // The next keyboard layout, for the window you are typing in.
                let _ = PostMessageW(
                    Some(GetForegroundWindow()),
                    WM_INPUTLANGCHANGEREQUEST,
                    WPARAM(2),
                    LPARAM(1),
                );
            },
            Widget::AudioOutput => quick(Page::Sound),
            Widget::Brightness => quick(Page::Main),
            Widget::Battery
            | Widget::BatteryRing
            | Widget::BatteryCore
            | Widget::BatteryDots
            | Widget::BatteryGauge => quick(Page::Power),
            Widget::Cpu | Widget::Ram | Widget::Temperature => self.toggle_resource_monitor(),
            Widget::Network => open("Network", "ms-settings:network-status"),
            Widget::Storage => open("Storage", "ms-settings:storagesense"),
            Widget::WhatsApp => open("WhatsApp", "whatsapp:"),
            Widget::Gmail => open("Gmail", "https://mail.google.com/"),
            Widget::RecentlyOpened => open("Recent files", "shell:Recent"),
            Widget::Apps => self.open_panel(true),
            Widget::Date
            | Widget::WorldTime
            | Widget::SegmentClock
            | Widget::ClockAndWeather
            | Widget::Calendar => self.show_calendar(false),
            // Until a city is saved there is nothing to detail.
            _ if crate::widget_data::is_weather_extra(widget)
                && self.widgets.borrow().local.weather.is_none() =>
            {
                self.show_calendar(true)
            }
            _ => return false,
        }
        true
    }

    fn activate_widget(&self, widget: Widget) {
        if self.widget_shortcut(widget) {
            return;
        }
        if widget == Widget::WallpaperGallery {
            self.open_wallpaper_browser();
            return;
        }
        if crate::widget_data::uses_remote(widget) {
            if self.needs_service_connect(widget) {
                self.connect_service(widget);
                return;
            }
            self.show_widget_metrics(widget);
            return;
        }
        if let Some(provider) = widget.social_provider() {
            let needs_connect = self
                .widgets
                .borrow()
                .social
                .get(&provider)
                .is_some_and(|lookup| {
                    matches!(
                        &lookup.result,
                        Some(Err(err)) if err == crate::credentials::CONNECT_MESSAGE
                    )
                })
                && crate::credentials::service(widget).is_some();
            if needs_connect {
                self.connect_service(widget);
                return;
            }
            let detail =
                self.widgets
                    .borrow()
                    .social
                    .get(&provider)
                    .map(|lookup| match &lookup.result {
                        Some(Ok(profile)) => {
                            let mut lines = vec![format!("@{}", lookup.handle)];
                            if lookup.manual {
                                lines.push("Manual count".into());
                            }
                            lines.push(format!(
                                "{}   {}",
                                profile.label,
                                crate::social::count(profile.count)
                            ));
                            if let Some((count, label)) = profile.detail {
                                lines.push(format!("{label}   {}", crate::social::count(count)));
                            }
                            lines.join("\r\n")
                        }
                        Some(Err(error)) => error.clone(),
                        None => "Loading account data…".into(),
                    });
            if let Some(detail) = detail {
                self.message(widget.name(), &detail);
            } else {
                self.configure_social(widget);
            }
            return;
        }
        match widget {
            Widget::Clock
            | Widget::FlipClock
            | Widget::AnalogClock
            | Widget::WorldClocks
            | Widget::WeekStrip
            | Widget::Today
            | Widget::DayNumber
            | Widget::Upcoming => self.show_calendar(false),
            Widget::DockWeather => self.show_calendar(true),
            Widget::Stopwatch => {
                self.widgets.borrow_mut().toggle_stopwatch();
                self.schedule_widgets();
                self.draw_or_report();
            }
            Widget::NowPlaying
            | Widget::NowPlayingCompact
            | Widget::NowPlayingMini
            | Widget::NowPlayingBar => crate::media::toggle_playback(),
            Widget::Tray => self.toggle_overflow(),
            Widget::SystemMonitor => self.toggle_resource_monitor(),
            Widget::TopCpu | Widget::TopRam => {
                self.launch(apps::action("Task Manager", "taskmgr.exe"));
            }
            Widget::QuickToggles => {
                let index = self
                    .entries
                    .borrow()
                    .iter()
                    .position(|app| Widget::of(app) == Some(widget));
                if let Some(index) = index {
                    self.show_quick_panel(index, quick_panel::Page::Main);
                }
            }
            Widget::DoNotDisturb | Widget::Notifications => {
                self.launch(apps::action("Notifications", "ms-settings:notifications"));
            }
            Widget::Keyboard => {
                self.launch(apps::action("On-Screen Keyboard", "osk.exe"));
            }
            Widget::RecycleBin => {
                self.launch(apps::action("Recycle Bin", "shell:RecycleBinFolder"));
            }
            Widget::Search | Widget::Commands => {
                self.open_panel(true);
            }
            Widget::Pomodoro => {
                self.widgets.borrow_mut().toggle_pomodoro(Instant::now());
                self.timers_changed();
            }
            Widget::Timer => {
                self.widgets.borrow_mut().toggle_timer(Instant::now());
                self.timers_changed();
            }
            Widget::ShowDesktop => crate::widget_data::system::toggle_show_desktop(),
            Widget::ThemeToggle => self.toggle_theme(),
            Widget::Todos => self.show_list(widget, quick_panel::Page::Todos),
            Widget::Notes => self.show_list(widget, quick_panel::Page::Notes),
            _ => {
                if self.widgets.borrow().report(widget).is_some() {
                    self.show_widget_metrics(widget);
                }
            }
        }
    }

    fn timers_changed(&self) {
        self.schedule_widgets();
        self.update_studio();
        self.draw_or_report();
    }

    /// Mirrors settings-derived widget inputs after Todos/Notes were edited.
    fn local_inputs_changed(&self) {
        self.refresh_local_inputs(true);
        self.update_studio();
        self.render_soon();
    }

    fn toggle_theme(&self) {
        use crate::widget_data::{sample_local_probe, system};
        let previous = self.widgets.borrow().local.probe.clone();
        // Flip what GlassDrift is showing, which is what the sun and moon say.
        let light = theme::is_dark();
        // A fixed Light or Dark appearance has to move along, or the click
        // changes Windows and leaves GlassDrift as it was.
        let fixed = self.settings.borrow().appearance != crate::settings::Appearance::System;
        if fixed {
            {
                let mut settings = self.settings.borrow_mut();
                settings.appearance = if light {
                    crate::settings::Appearance::Light
                } else {
                    crate::settings::Appearance::Dark
                };
                theme::configure(settings.appearance, settings.glass_finish);
            }
            self.save();
            self.update_studio();
            self.update_tooltips();
            self.rebuild_dock();
        }
        // Registry writes and the WM_SETTINGCHANGE broadcast can stall on hung
        // windows, so they run off the UI thread.
        self.work(move || {
            let written = system::write_light_theme(light);
            if written {
                system::broadcast_theme_change();
            }
            Event::LocalProbe(
                sample_local_probe(&previous, false, false, false),
                (!written).then(|| "Could not change the Windows theme.".to_owned()),
            )
        });
    }

    fn tick_timers(&self) {
        let (pomodoro, timer) = {
            let settings = self.settings.borrow();
            let pinned = |widget| {
                settings
                    .pins
                    .iter()
                    .any(|pin| Widget::of(pin) == Some(widget))
            };
            (pinned(Widget::Pomodoro), pinned(Widget::Timer))
        };
        if self
            .widgets
            .borrow_mut()
            .local
            .tick_timers(Instant::now(), pomodoro, timer)
        {
            self.update_studio();
        }
    }

    fn show_widget_metrics(&self, widget: Widget) {
        let report = self.widgets.borrow().report(widget);
        let message = match report {
            Some(Ok(rows)) if rows.is_empty() => "No data available yet.".into(),
            Some(Ok(rows)) => rows
                .iter()
                .map(|row| {
                    if row.detail.is_empty() {
                        format!("{}   {}", row.label, row.value)
                    } else {
                        format!("{}   {}\n{}", row.label, row.value, row.detail)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n\n"),
            Some(Err(error)) => error,
            None => {
                self.request_widget_data(true);
                "Loading metrics…".into()
            }
        };
        self.message(widget.name(), &message.replace('\n', "\r\n"));
    }

    fn toggle_resource_monitor(&self) {
        let dock = self.active_dock();
        if self.resource_monitor.visible() && self.monitor_dock.get() == Some(dock.hwnd) {
            self.resource_monitor.hide();
            return;
        }
        self.dismiss_panel(false, false);
        self.studio.hide();
        self.tray_flyout.hide();
        self.monitor_dock.set(Some(dock.hwnd));
        let layout = dock.layout.get();
        let index = self
            .entries
            .borrow()
            .iter()
            .position(|item| Widget::of(item) == Some(Widget::SystemMonitor));
        let anchor = POINT {
            x: index.map_or_else(
                || cursor().x,
                |index| {
                    layout.origin.x
                        + (layout.center(Item::Pin(index)) * layout.scale).round() as i32
                },
            ),
            y: layout.origin.y,
        };
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if unsafe {
            GetMonitorInfoW(
                MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .as_bool()
        } {
            monitor.rcWork
        } else {
            dock.area.get()
        };
        let usage = self.widgets.borrow().metrics.resources;
        self.resource_monitor
            .show(anchor, work, layout.dpi_scale, usage);
    }

    fn picker_insert(&self, screen: POINT, start: POINT) -> Option<(HWND, usize)> {
        let (hwnd, insertion) = self.dock_insertion_at(screen)?;
        let scale = self.dock_for(hwnd).map_or_else(
            || self.active_dock().layout.get().scale,
            |d| d.layout.get().scale,
        );
        let span = (screen.x - start.x).abs().max((screen.y - start.y).abs());
        (span >= (8.0 * scale) as i32).then_some((hwnd, insertion))
    }

    fn dock_insertion_at(&self, screen: POINT) -> Option<(HWND, usize)> {
        let pins = self.settings.borrow().pins.len();
        for dock in self.docks_snapshot() {
            if !unsafe { IsWindowVisible(dock.hwnd).as_bool() } {
                continue;
            }
            let layout = dock.layout.get();
            if let Some(insertion) = layout.pin_insertion(
                POINT {
                    x: screen.x - layout.origin.x,
                    y: screen.y - layout.origin.y,
                },
                pins,
            ) {
                return Some((dock.hwnd, insertion));
            }
        }
        None
    }

    fn finish_picker_drop(&self, start: POINT, app: App, screen: POINT) {
        let target = self.picker_insert(screen, start);
        self.set_insertion_marker(None);
        let Some((hwnd, insertion)) = target else {
            return;
        };
        self.active_dock.set(hwnd);
        self.pin_at(app, insertion);
    }

    fn pin_at(&self, app: App, insertion: usize) {
        let widget = Widget::of(&app);
        let mut settings = self.settings.borrow_mut();
        let current = settings
            .pins
            .iter()
            .position(|pin| pin.same_destination(&app));
        if let Some(index) = current {
            let target = insertion - usize::from(insertion > index);
            if index == target {
                return;
            }
            let app = settings.pins.remove(index);
            settings.pins.insert(target, app);
        } else if settings.pins.len() < MAX_PINS {
            settings.show_app(&app);
            settings.pins.insert(insertion, app);
        } else {
            return;
        }
        drop(settings);
        self.changed_pins();
        self.offer_social_setup(widget);
    }

    fn offer_social_setup(&self, widget: Option<Widget>) {
        if let Some(widget) = widget
            && let Some(provider) = widget.social_provider()
        {
            let configured = self
                .settings
                .borrow()
                .social_accounts
                .contains_key(&provider);
            if !configured {
                self.configure_social(widget);
            }
        }
    }

    fn needs_service_connect(&self, widget: Widget) -> bool {
        if crate::credentials::service(widget).is_none() {
            return false;
        }
        match self.widgets.borrow().report(widget) {
            Some(Ok(rows)) => rows.first().is_some_and(|row| {
                row.value == "Connect" && row.detail == crate::credentials::CONNECT_MESSAGE
            }),
            Some(Err(err)) => err == crate::credentials::CONNECT_MESSAGE,
            None => false,
        }
    }

    fn connect_service(&self, widget: Widget) {
        let Some(service) = crate::credentials::service(widget) else {
            return;
        };
        let owner = if widget == Widget::WallpaperGallery && self.wallpaper_browser.visible() {
            self.wallpaper_browser.hwnd
        } else {
            self.active_dock().hwnd
        };
        let title = format!("Connect {}", service.name);
        let mut updates: Vec<(&'static str, String)> = Vec::new();
        for field in service.fields {
            let has_existing = crate::credentials::get(&[field.var]).is_some();
            let prompt_label = if has_existing {
                format!(
                    "{} (leave empty to keep current)\n{}",
                    field.label, service.help
                )
            } else {
                format!("{}\n{}", field.label, service.help)
            };
            let entered = if field.secret {
                self.prompt_secret(owner, &title, &prompt_label)
            } else {
                let current = crate::credentials::get(&[field.var]).unwrap_or_default();
                self.prompt(owner, &title, &prompt_label, &current)
            };
            let Some(raw) = entered else {
                return;
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !crate::credentials::is_valid(trimmed) {
                self.message(
                    &title,
                    "Value must be 1–4096 printable ASCII characters with no spaces.",
                );
                return;
            }
            updates.push((field.var, trimmed.to_owned()));
        }
        for (var, value) in updates {
            if let Err(error) = crate::credentials::set(var, Some(&value)) {
                self.message(&title, &error);
                return;
            }
        }
        self.request_widget_data(true);
        if widget == Widget::WallpaperGallery && self.wallpaper_browser.visible() {
            self.trigger_pixabay_search();
        }
        if let Some(provider) = widget.social_provider() {
            self.refresh_social(provider, true);
        }
        self.draw_or_report();
    }

    fn disconnect_service(&self, widget: Widget) {
        let Some(service) = crate::credentials::service(widget) else {
            return;
        };
        for field in service.fields {
            if let Err(error) = crate::credentials::set(field.var, None) {
                self.message(service.name, &error);
                return;
            }
        }
        self.request_widget_data(true);
        if widget == Widget::WallpaperGallery && self.wallpaper_browser.visible() {
            self.trigger_pixabay_search();
        }
        if let Some(provider) = widget.social_provider() {
            self.refresh_social(provider, true);
        }
        self.draw_or_report();
    }

    fn configure_social(&self, widget: Widget) {
        let Some(provider) = widget.social_provider() else {
            return;
        };
        let settings = self.settings.borrow();
        let current = settings
            .social_accounts
            .get(&provider)
            .or_else(|| {
                if matches!(
                    provider,
                    crate::social::Provider::GitHubContributions
                        | crate::social::Provider::GitHubNotifications
                        | crate::social::Provider::GitHubOverview
                ) {
                    settings
                        .social_accounts
                        .get(&crate::social::Provider::GitHub)
                } else {
                    None
                }
            })
            .cloned()
            .unwrap_or_default();
        drop(settings);
        let Some(input) = self.prompt(
            self.active_dock().hwnd,
            widget.name(),
            provider.prompt(),
            &current,
        ) else {
            return;
        };
        match provider.normalize(&input) {
            Ok(handle) => {
                let mut settings = self.settings.borrow_mut();
                if settings.social_accounts.get(&provider) != Some(&handle) {
                    settings.social_manual_counts.remove(&provider);
                }
                settings.social_accounts.insert(provider, handle);
                drop(settings);
                self.save();
                self.refresh_social(provider, true);
            }
            Err(error) => self.message(widget.name(), error),
        }
    }

    fn open_social_profile(&self, widget: Widget) {
        let Some(provider) = widget.social_provider() else {
            return;
        };
        let url = self
            .settings
            .borrow()
            .social_accounts
            .get(&provider)
            .and_then(|handle| provider.profile_url(handle));
        if let Some(url) = url {
            self.launch(apps::action(widget.name(), &url));
        }
    }

    fn set_social_count(&self, widget: Widget) {
        let Some(provider) = widget.social_provider() else {
            return;
        };
        let current = self
            .settings
            .borrow()
            .social_manual_counts
            .get(&provider)
            .map(u64::to_string)
            .unwrap_or_default();
        let label = format!(
            "Enter the current {} count shown on your profile.",
            provider.label()
        );
        let Some(input) = self.prompt(self.active_dock().hwnd, widget.name(), &label, &current)
        else {
            return;
        };
        match input.trim().replace([',', ' '], "").parse::<u64>() {
            Ok(count) => {
                self.settings
                    .borrow_mut()
                    .social_manual_counts
                    .insert(provider, count);
                self.save();
                self.refresh_social(provider, true);
            }
            Err(_) => self.message(widget.name(), "Enter a whole number, for example 1250."),
        }
    }

    fn refresh_social(&self, provider: crate::social::Provider, force: bool) {
        let Some(handle) = self
            .settings
            .borrow()
            .social_accounts
            .get(&provider)
            .cloned()
        else {
            return;
        };
        let manual = self
            .settings
            .borrow()
            .social_manual_counts
            .get(&provider)
            .copied();
        let mut widgets = self.widgets.borrow_mut();
        if let Some(count) = manual {
            if widgets.social.get(&provider).is_some_and(|lookup| {
                lookup.manual
                    && lookup.handle == handle
                    && matches!(&lookup.result, Some(Ok(profile)) if profile.count == count)
            }) {
                return;
            }
            widgets.social.insert(
                provider,
                crate::social::Lookup {
                    handle,
                    started: Instant::now(),
                    manual: true,
                    result: Some(Ok(crate::social::Profile {
                        calendar: None,
                        summary: [None; 3],
                        count,
                        label: provider.label(),
                        detail: None,
                    })),
                },
            );
            drop(widgets);
            self.update_studio();
            self.render_soon();
            return;
        }
        if widgets.social.get(&provider).is_some_and(|lookup| {
            !lookup.manual
                && lookup.handle == handle
                && (lookup.result.is_none()
                    || (!force && lookup.started.elapsed().as_secs() < 1800))
        }) {
            return;
        }
        let started = Instant::now();
        widgets.social.insert(
            provider,
            crate::social::Lookup {
                handle: handle.clone(),
                started,
                manual: false,
                result: None,
            },
        );
        drop(widgets);
        self.update_studio();
        self.render_soon();
        self.work(move || Event::Social(provider, started, provider.fetch(&handle)));
    }

    fn set_symbols(&self, widget: Widget) {
        let crypto = widget == Widget::Crypto;
        let current = {
            let settings = self.settings.borrow();
            if crypto {
                settings.crypto_symbols.join(", ")
            } else {
                settings.stock_symbols.join(", ")
            }
        };
        let label = if crypto {
            "Coins, for example BTC or ETH."
        } else {
            "Up to three tickers, for example AAPL, MSFT."
        };
        let Some(input) = self.prompt(self.active_dock().hwnd, widget.name(), label, &current)
        else {
            return;
        };
        let symbols: Vec<String> = input
            .split([',', ' '])
            .filter_map(crate::widget_data::stocks::normalize_stock_symbol)
            .take(3)
            .collect();
        {
            let mut settings = self.settings.borrow_mut();
            if crypto {
                settings.crypto_symbols = symbols;
            } else {
                settings.stock_symbols = symbols;
            }
        }
        self.save();
        self.request_widget_data(true);
    }

    fn widget_menu(&self, widget: Widget, point: POINT) {
        const FIRST_SIZE: usize = 10;
        const FIRST_AI_PROVIDER: usize = 30;
        let mut choices = Vec::new();
        match widget {
            Widget::AiLimits => {
                let enabled = self.settings.borrow().ai_limits_providers();
                for (i, provider) in crate::ai_usage::AiProvider::ALL.into_iter().enumerate() {
                    choices.push((
                        FIRST_AI_PROVIDER + i,
                        provider.menu_label(),
                        enabled.contains(&provider),
                    ));
                }
                choices.push((0, "", false));
            }
            Widget::SystemMonitor => choices.push((1, "Show resource details", false)),
            Widget::Clock => choices.push((1, "Windows date and time settings", false)),
            Widget::Stopwatch => {
                choices.push((
                    1,
                    if self.widgets.borrow().running() {
                        "Pause"
                    } else {
                        "Start"
                    },
                    false,
                ));
                choices.push((2, "Reset", false));
            }
            Widget::Tray => {}
            Widget::Pomodoro | Widget::Timer => {
                let running = {
                    let widgets = self.widgets.borrow();
                    if widget == Widget::Pomodoro {
                        widgets.local.pomodoro.running
                    } else {
                        widgets.local.timer.running
                    }
                };
                choices.push((1, if running { "Pause" } else { "Start" }, false));
                choices.push((2, "Reset", false));
            }
            Widget::Todos => {
                choices.push((1, "Open to-do list", false));
                choices.push((22, "Complete next todo", false));
                choices.push((21, "Clear completed", false));
            }
            Widget::Notes => choices.push((1, "Open notes", false)),
            Widget::ShowDesktop => choices.push((1, "Show or hide desktop", false)),
            Widget::ThemeToggle => choices.push((1, "Switch light/dark theme", false)),
            Widget::WallpaperGallery => {
                choices.push((25, "Search Pixabay wallpapers…", false));
            }
            Widget::StockChart | Widget::StockWatchlist | Widget::Crypto => {
                choices.push((26, "Set symbols…", false));
            }
            _ => {}
        }
        if crate::widget_data::uses_remote(widget) {
            let usage = crate::ai_usage::appearance(widget).is_some();
            choices.push((1, if usage { "View usage" } else { "View data" }, false));
            if usage {
                choices.push((20, "Open provider in browser", false));
            }
            choices.push((
                7,
                if usage {
                    "Refresh usage"
                } else {
                    "Refresh data"
                },
                false,
            ));
        } else if !choices.iter().any(|(id, _, _)| *id == 1)
            && !widget.keeps_special_tile()
            && self.widgets.borrow().report(widget).is_some()
        {
            choices.push((1, "View details", false));
        }
        let connect_label = crate::credentials::service(widget).map(|service| {
            if crate::credentials::has_any(service) {
                "Update key…".to_string()
            } else {
                format!("Connect {}…", service.name)
            }
        });
        if let (Some(service), Some(label)) = (
            crate::credentials::service(widget),
            connect_label.as_deref(),
        ) {
            choices.push((23, label, false));
            if crate::credentials::has_saved(service) {
                choices.push((24, "Disconnect", false));
            }
        }
        if let Some(provider) = widget.social_provider() {
            choices.push((4, "Set account…", false));
            if self
                .settings
                .borrow()
                .social_accounts
                .contains_key(&provider)
            {
                let manual = self
                    .settings
                    .borrow()
                    .social_manual_counts
                    .contains_key(&provider);
                choices.push((
                    8,
                    if widget == Widget::GitHubNotifications {
                        "Open GitHub inbox"
                    } else {
                        "Open profile in browser"
                    },
                    false,
                ));
                if !matches!(
                    widget,
                    Widget::GitHubContributions
                        | Widget::GitHubNotifications
                        | Widget::GitHubOverview
                ) {
                    choices.push((9, "Enter count manually…", manual));
                }
                choices.push(if manual {
                    (5, "Use automatic data", false)
                } else {
                    (5, "Refresh data", false)
                });
                choices.push((6, "Disconnect account", false));
            }
        }
        if !choices.is_empty() {
            choices.push((0, "", false));
        }
        let current_size = self.settings.borrow().widget_size(widget);
        choices.extend(
            WidgetSize::ALL
                .into_iter()
                .enumerate()
                .map(|(i, size)| (FIRST_SIZE + i, size.menu_label(), size == current_size)),
        );
        choices.push((0, "", false));
        choices.push((3, "Remove widget", false));
        let choice = self.popup(self.active_dock().hwnd, point, &choices);
        if let Some(size) = choice
            .checked_sub(FIRST_SIZE)
            .and_then(|index| WidgetSize::ALL.get(index))
            && *size != current_size
        {
            self.settings.borrow_mut().set_widget_size(widget, *size);
            self.save();
            self.rebuild_dock();
        }
        if let Some(provider) = choice
            .checked_sub(FIRST_AI_PROVIDER)
            .and_then(|index| crate::ai_usage::AiProvider::ALL.get(index))
            && self
                .settings
                .borrow_mut()
                .toggle_ai_limits_provider(*provider)
        {
            self.save();
            self.remote_attempts.borrow_mut().remove(&Widget::AiLimits);
            self.request_widget_data(true);
            self.update_studio();
            self.render_soon();
            return;
        }
        match choice {
            1 => self.activate_widget(widget),
            2 => match widget {
                Widget::Pomodoro => {
                    self.widgets.borrow_mut().reset_pomodoro();
                    self.timers_changed();
                }
                Widget::Timer => {
                    self.widgets.borrow_mut().reset_timer();
                    self.timers_changed();
                }
                _ => {
                    self.widgets.borrow_mut().reset_stopwatch();
                    self.schedule_widgets();
                    self.draw_or_report();
                }
            },
            21 => {
                if self.settings.borrow_mut().todos.clear_completed() > 0 {
                    self.save();
                    self.local_inputs_changed();
                }
            }
            22 => {
                if self.settings.borrow_mut().todos.complete_next() {
                    self.save();
                    self.local_inputs_changed();
                }
            }
            3 => self.toggle_widget(widget),
            4 => self.configure_social(widget),
            5 => {
                if let Some(provider) = widget.social_provider() {
                    if self
                        .settings
                        .borrow_mut()
                        .social_manual_counts
                        .remove(&provider)
                        .is_some()
                    {
                        self.save();
                    }
                    self.refresh_social(provider, true);
                }
            }
            7 => self.request_widget_data(true),
            8 => self.open_social_profile(widget),
            9 => self.set_social_count(widget),
            20 => {
                let url = if widget == Widget::AiLimits {
                    Some(crate::ai_usage::ai_limits_dashboard(
                        &self.settings.borrow().ai_limits_providers(),
                    ))
                } else {
                    crate::ai_usage::dashboard(widget)
                };
                if let Some(url) = url {
                    self.launch(apps::action(widget.name(), url));
                }
            }
            23 => self.connect_service(widget),
            24 => self.disconnect_service(widget),
            25 => self.open_wallpaper_browser(),
            26 => self.set_symbols(widget),
            6 => {
                if let Some(provider) = widget.social_provider() {
                    self.settings.borrow_mut().social_accounts.remove(&provider);
                    self.settings
                        .borrow_mut()
                        .social_manual_counts
                        .remove(&provider);
                    self.widgets.borrow_mut().social.remove(&provider);
                    self.save();
                    self.update_studio();
                    self.render_soon();
                }
            }
            _ => {}
        }
    }

    fn media_selection(&self) -> MediaSelection {
        let settings = self.settings.borrow();
        MediaSelection {
            style: settings.media_visualizer,
            appearance: settings.media_visualizer_appearance,
            size: settings.widget_size(Widget::NowPlaying),
            playing: crate::media::snapshot().map(|media| media.playing),
        }
    }

    /// The split pills of the wide tile switch their radio or open their page.
    fn quick_tile_clicked(&self, index: usize, press_x: Option<i32>) {
        use crate::widget_tiles::QuickSpot;
        let layout = self.active_dock().layout.get();
        let icon_size = self.settings.borrow().icon_size;
        let toggles = self.widgets.borrow().local.probe.quick_toggles;
        let x = press_x.map(|px| px as f32 / layout.scale - layout.center(Item::Pin(index)));
        let spot = x.and_then(|x| {
            crate::widget_tiles::quick_toggle_at(layout.slot_width(index), icon_size, x)
        });
        match spot {
            Some(QuickSpot::WifiSwitch) => {
                self.quick_panel
                    .toggle_radio(quick_panel::Page::Wifi, !toggles.wifi);
            }
            Some(QuickSpot::BluetoothSwitch) => {
                self.quick_panel
                    .toggle_radio(quick_panel::Page::Bluetooth, !toggles.bluetooth);
            }
            Some(QuickSpot::Theme) => self.toggle_theme(),
            Some(QuickSpot::WifiPage) => self.show_quick_panel(index, quick_panel::Page::Wifi),
            Some(QuickSpot::BluetoothPage) => {
                self.show_quick_panel(index, quick_panel::Page::Bluetooth)
            }
            None => self.show_quick_panel(index, quick_panel::Page::Main),
        }
    }

    /// Opens the to-do or notes list above its tile, or above the middle of the
    /// dock when the widget is not on it.
    fn show_list(&self, widget: Widget, page: quick_panel::Page) {
        let index = self
            .entries
            .borrow()
            .iter()
            .position(|app| Widget::of(app) == Some(widget));
        self.show_quick_panel_at(index, page);
    }

    fn show_quick_panel(&self, index: usize, page: quick_panel::Page) {
        self.show_quick_panel_at(Some(index), page);
    }

    fn show_quick_panel_at(&self, index: Option<usize>, page: quick_panel::Page) {
        // A second click on the tile closes what the first one opened.
        if self.quick_panel.just_closed() && self.quick_panel.page() == page {
            return;
        }
        if self.quick_panel.visible() && self.quick_panel.page() == page {
            self.quick_panel.hide();
            return;
        }
        self.hide_preview();
        self.dismiss_panel(false, false);
        self.studio.hide();
        self.tray_flyout.hide();
        self.media_panel.hide();
        let dock = self.active_dock();
        self.quick_dock.set(Some(dock.hwnd));
        let layout = dock.layout.get();
        let material = {
            let settings = self.settings.borrow();
            crate::glass::Material {
                scale: layout.scale,
                contrast: settings.high_contrast || self.system_contrast.get(),
                opacity: settings.opacity,
                tint: settings.tint,
            }
        };
        let monitor = unsafe { MonitorFromWindow(dock.hwnd, MONITOR_DEFAULTTONEAREST) };
        let work = monitor_info(monitor).map_or(dock.area.get(), |info| info.rcWork);
        {
            let settings = self.settings.borrow();
            self.quick_panel
                .set_lists(settings.todos.clone(), settings.notes.clone());
        }
        self.quick_panel.show(
            page,
            layout,
            index.map_or_else(
                || {
                    let middle = (work.left + work.right) / 2 - layout.origin.x;
                    middle as f32 / layout.scale
                },
                |index| layout.center(Item::Pin(index)),
            ),
            work,
            material,
            monitor.0 as isize,
            !self.reduced_motion(),
        );
    }

    fn toggle_launcher(&self) {
        if self.launcher.visible() {
            return self.launcher.hide();
        }
        // The click that took the focus away has already closed it.
        if self.launcher.just_closed() {
            return;
        }
        self.hide_preview();
        self.studio.hide();
        self.tray_flyout.hide();
        self.quick_panel.hide();
        let dock = self.active_dock();
        self.launcher_dock.set(Some(dock.hwnd));
        let layout = dock.layout.get();
        let monitor = unsafe { MonitorFromWindow(dock.hwnd, MONITOR_DEFAULTTONEAREST) };
        let work = monitor_info(monitor).map_or(dock.area.get(), |info| info.rcWork);
        let settings = self.settings.borrow();
        let material = crate::glass::Material {
            scale: layout.scale,
            contrast: settings.high_contrast || self.system_contrast.get(),
            opacity: settings.opacity,
            tint: settings.tint,
        };
        self.launcher.show(
            &self.index.borrow(),
            &settings.recent_apps,
            layout,
            work,
            material,
            !self.reduced_motion_with(&settings),
        );
    }

    fn launcher_command(&self, command: launcher::Command) {
        match command {
            launcher::Command::Launch(app) => self.launch(app),
            launcher::Command::Pin(app) => {
                self.launcher.hide();
                self.pin_app(app);
            }
            launcher::Command::DockSettings => self.show_studio(Page::Settings),
            launcher::Command::Power(power) => {
                if let Err(error) = run_power(power) {
                    self.message("Could not do that", &error);
                }
            }
        }
    }

    fn quick_command(&self, command: quick_panel::Command) {
        match command {
            quick_panel::Command::Launch(name, target) => {
                self.launch(apps::action(name, target));
            }
            quick_panel::Command::ToggleTheme => self.toggle_theme(),
            quick_panel::Command::Lists(todos, notes) => {
                {
                    let mut settings = self.settings.borrow_mut();
                    (settings.todos, settings.notes) = (todos, notes);
                }
                self.save();
                self.local_inputs_changed();
            }
        }
    }

    /// Keeps the dock tile in step with the radios the flyout knows about.
    fn quick_news(&self) {
        let Some((wifi, bluetooth)) = self.quick_panel.news() else {
            return;
        };
        {
            let mut widgets = self.widgets.borrow_mut();
            let toggles = &mut widgets.local.probe.quick_toggles;
            toggles.wifi = wifi == Some(true);
            toggles.bluetooth = bluetooth == Some(true);
        }
        self.draw_or_report();
    }

    fn show_media_panel(&self, index: usize) {
        self.hide_preview();
        self.dismiss_panel(false, false);
        self.studio.hide();
        self.tray_flyout.hide();
        let dock = self.active_dock();
        self.media_dock.set(Some(dock.hwnd));
        let layout = dock.layout.get();
        let material = {
            let settings = self.settings.borrow();
            crate::glass::Material {
                scale: layout.scale,
                contrast: settings.high_contrast || self.system_contrast.get(),
                opacity: settings.opacity,
                tint: settings.tint,
            }
        };
        let area = dock.area.get();
        let work = monitor_info(unsafe { MonitorFromWindow(dock.hwnd, MONITOR_DEFAULTTONEAREST) })
            .map_or(area, |info| info.rcWork);
        self.media_panel.show(
            layout,
            layout.center(Item::Pin(index)),
            work,
            material,
            self.media_selection(),
        );
        self.sync_media_active();
    }

    fn media_action(&self, action: MediaAction) {
        match action {
            MediaAction::Close => {
                self.media_panel.hide();
                self.sync_media_active();
            }
            MediaAction::Playback => crate::media::toggle_playback(),
            MediaAction::Previous => crate::media::send(crate::media::Command::Previous),
            MediaAction::Next => crate::media::send(crate::media::Command::Next),
            MediaAction::More => self.media_panel.toggle_options(),
            MediaAction::Seek(seconds) => {
                crate::media::send(crate::media::Command::Seek(seconds as f32));
            }
            MediaAction::Volume(percent) => {
                crate::media::send(crate::media::Command::Volume(percent as f32 / 100.0));
            }
            MediaAction::Shuffle(on) => crate::media::send(crate::media::Command::Shuffle(on)),
            MediaAction::Repeat(mode) => crate::media::send(crate::media::Command::Repeat(mode)),
            MediaAction::Output => {
                self.media_panel.hide();
                self.sync_media_active();
                self.open_app(apps::action("Sound settings", "ms-settings:sound"));
            }
            MediaAction::Remove => {
                self.media_panel.hide();
                self.toggle_widget(Widget::NowPlaying);
            }
            MediaAction::Size(size) => {
                self.settings
                    .borrow_mut()
                    .set_widget_size(Widget::NowPlaying, size);
                self.save();
                self.rebuild_dock();
                self.media_panel.update(self.media_selection());
            }
            action => {
                let mut settings = self.settings.borrow_mut();
                let appearance = &mut settings.media_visualizer_appearance;
                match action {
                    MediaAction::Style(style) => settings.media_visualizer = style,
                    MediaAction::Thickness(size) => appearance.thickness = size,
                    MediaAction::Height(size) => appearance.height = size,
                    MediaAction::Color(color) => appearance.color = color,
                    MediaAction::Finish(outline) => appearance.outline = outline,
                    MediaAction::Pet(index) => appearance.pets[index] = !appearance.pets[index],
                    _ => unreachable!(),
                }
                drop(settings);
                self.save();
                self.schedule_widgets();
                self.update_studio();
                self.media_panel.update(self.media_selection());
                self.draw_or_report();
            }
        }
    }

    fn sync_media_active(&self) {
        let any_media_pinned = self.settings.borrow().pins.iter().any(|pin| {
            matches!(
                Widget::of(pin),
                Some(
                    Widget::NowPlaying
                        | Widget::NowPlayingCompact
                        | Widget::NowPlayingMini
                        | Widget::NowPlayingBar
                )
            )
        });
        crate::media::set_active(
            (self.any_dock_visible() && any_media_pinned) || self.media_panel.visible(),
        );
    }

    fn schedule_widgets(&self) {
        let settings = self.settings.borrow();
        let visible = self.any_dock_visible();
        let now_playing_pinned = visible
            && settings
                .pins
                .iter()
                .any(|pin| Widget::of(pin) == Some(Widget::NowPlaying));
        let any_media_pinned = visible
            && settings.pins.iter().any(|pin| {
                matches!(
                    Widget::of(pin),
                    Some(
                        Widget::NowPlaying
                            | Widget::NowPlayingCompact
                            | Widget::NowPlayingMini
                            | Widget::NowPlayingBar
                    )
                )
            });
        crate::media::set_active(any_media_pinned || self.media_panel.visible());
        let media_playing =
            any_media_pinned && crate::media::snapshot().is_some_and(|media| media.playing);
        let visualizing =
            now_playing_pinned && settings.media_visualizer != Visualizer::Off && media_playing;
        let dancing = now_playing_pinned
            && settings.media_visualizer_appearance.pets.contains(&true)
            && media_playing;
        let reduced_motion = settings.reduced_motion || !self.system_motion.get();
        crate::audio_visualizer::enable(visualizing || (dancing && !reduced_motion));
        let stopwatch_pinned = settings
            .pins
            .iter()
            .any(|pin| Widget::of(pin) == Some(Widget::Stopwatch));
        let pomodoro_pinned = settings
            .pins
            .iter()
            .any(|pin| Widget::of(pin) == Some(Widget::Pomodoro));
        let timer_pinned = settings
            .pins
            .iter()
            .any(|pin| Widget::of(pin) == Some(Widget::Timer));
        let clock_with_seconds_pinned = settings
            .pins
            .iter()
            .any(|pin| Widget::of(pin) == Some(Widget::Clock));
        let (stopwatch_running, pomodoro_or_timer_running) = {
            let widgets = self.widgets.borrow();
            (
                stopwatch_pinned && widgets.running(),
                widgets.local.timers_running(pomodoro_pinned, timer_pinned),
            )
        };
        drop(settings);
        let delay = widget_tick_delay_ms(WidgetTickInputs {
            any_dock_visible: visible,
            reduced_motion,
            visualizing,
            dancing,
            battery_charging: self.battery.get().charging,
            stopwatch_running,
            pomodoro_or_timer_running,
            clock_with_seconds_pinned,
            media_pinned: any_media_pinned,
            media_playing,
            time_to_minute_ms: Widgets::time_to_minute_ms(),
        });
        unsafe {
            if let Some(delay) = delay {
                SetTimer(Some(self.dock), WIDGET_TICK, delay, None);
            } else {
                let _ = KillTimer(Some(self.dock), WIDGET_TICK);
            }
        }
    }

    /// Widgets on the library page that is showing.
    fn library_widgets(&self) -> Vec<Widget> {
        self.studio.visible_widget_kinds()
    }

    /// Widgets that need live data now: pinned to a dock or shown in the library.
    fn active_widgets(&self) -> Vec<Widget> {
        let mut widgets: Vec<Widget> = self
            .settings
            .borrow()
            .pins
            .iter()
            .filter_map(Widget::of)
            .collect();
        widgets.extend(self.library_widgets());
        widgets.sort();
        widgets.dedup();
        widgets
    }

    fn remote_context(&self) -> crate::widget_data::RemoteContext {
        let settings = self.settings.borrow();
        crate::widget_data::RemoteContext {
            weather_city: settings.weather_city.clone(),
            stock_symbols: settings.stock_symbols.clone(),
            crypto_symbols: settings.crypto_symbols.clone(),
            // No TikTok provider exists in `social::Provider` yet, so there is
            // no saved handle or manual count to pass along.
            tiktok_handle: None,
            tiktok_manual_count: None,
            ai_limits_providers: settings.ai_limits_providers(),
            ..Default::default()
        }
    }

    fn request_widget_data(&self, force: bool) {
        if self.ai_loading.get() {
            return;
        }
        let mut widgets: Vec<Widget> = self
            .active_widgets()
            .into_iter()
            .filter(|&widget| crate::widget_data::uses_remote(widget))
            .collect();
        if !force {
            let attempts = self.remote_attempts.borrow();
            let data = self.widgets.borrow();
            widgets.retain(|widget| {
                crate::widget_data::refresh_due(
                    *widget,
                    attempts.get(widget).map(Instant::elapsed),
                    matches!(data.data.get(widget), Some(Err(_))),
                    false,
                )
            });
        }
        if widgets.is_empty() {
            return;
        }
        let now = Instant::now();
        self.remote_attempts
            .borrow_mut()
            .extend(widgets.iter().map(|&widget| (widget, now)));
        let context = self.remote_context();
        self.ai_loading.set(true);
        self.work(move || {
            Event::AiUsage(crate::widget_data::fetch_remote_batch(&widgets, &context))
        });
    }

    /// Forgets cached forecast widgets so they reload for a new weather city.
    fn reset_weather_widgets(&self) {
        let mut attempts = self.remote_attempts.borrow_mut();
        let mut widgets = self.widgets.borrow_mut();
        for widget in Widget::ALL {
            if crate::widget_data::is_weather_extra(widget) {
                attempts.remove(&widget);
                widgets.data.remove(&widget);
            }
        }
    }

    /// Copies cheap, non-blocking state into `Widgets::local`. With `full`, also
    /// mirrors settings-derived inputs and app lists.
    fn refresh_local_inputs(&self, full: bool) {
        let weather = self.weather.borrow().clone();
        let reading = self
            .sampler
            .borrow()
            .as_ref()
            .map(crate::resource_data::Sampler::reading);
        let media = crate::media::snapshot();
        let keyboard = crate::widget_data::system::read_keyboard_locks();
        let battery = self.battery.get();
        let apps_needed = full
            && self.active_widgets().into_iter().any(|widget| {
                matches!(
                    widget,
                    Widget::Apps | Widget::RecentlyOpened | Widget::Search | Widget::Commands
                )
            });
        let settings = self.settings.borrow();
        let mut widgets = self.widgets.borrow_mut();
        let local = &mut widgets.local;
        local.battery = battery;
        local.weather = weather;
        local.media = media;
        local.keyboard = keyboard;
        if let Some(reading) = reading {
            local.reading = reading;
        }
        let dirty = full
            && (self.local_inputs_dirty.replace(false)
                || (apps_needed && local.installed_apps.is_empty()));
        if !dirty {
            return;
        }
        local.calendar = settings
            .calendar_events
            .iter()
            .chain(self.calendar_remote.borrow().iter().flatten())
            .cloned()
            .collect();
        local.shortcut_label = settings.shortcut.label().to_owned();
        local.todos.clone_from(&settings.todos);
        local.notes.clone_from(&settings.notes);
        if local.commands.is_empty() {
            local.commands = apps::actions().to_vec();
        }
        if apps_needed {
            local.installed_apps.clone_from(&self.index.borrow());
            local.pinned_apps = settings
                .pins
                .iter()
                .filter(|pin| pin.is_app())
                .cloned()
                .collect();
            local.recent_apps.clone_from(&settings.recent_apps);
            let documents = self.recent_documents.borrow();
            local.recent_docs = if documents.is_empty() {
                settings.recent_documents.clone()
            } else {
                documents.clone()
            };
        }
    }

    /// Starts or stops the background resource sampler depending on whether a
    /// widget that reads it is pinned or shown in the library.
    fn update_sampler(&self) {
        let needed = self
            .active_widgets()
            .into_iter()
            .any(crate::widget_data::needs_sampler);
        let mut sampler = self.sampler.borrow_mut();
        if needed {
            self.sampler_idle.set(None);
            if sampler.is_none() {
                *sampler = Some(crate::resource_data::Sampler::start());
            }
        } else if sampler.is_some() {
            let since = self.sampler_idle.get().unwrap_or_else(|| {
                let now = Instant::now();
                self.sampler_idle.set(Some(now));
                now
            });
            // Keep the sampler warm briefly so closing and reopening the
            // library does not restart it.
            if since.elapsed() >= std::time::Duration::from_secs(60) {
                *sampler = None;
                self.sampler_idle.set(None);
                self.widgets.borrow_mut().local.reading = Default::default();
            }
        }
    }

    fn request_local_probe(&self) {
        use crate::widget_data::needs_probe;
        if self.probe_loading.get() {
            return;
        }
        let active: Vec<Widget> = self
            .active_widgets()
            .into_iter()
            .filter(|&widget| needs_probe(widget))
            .collect();
        if active.is_empty()
            || !crate::widget_data::probe_due(self.probe_attempt.get().map(|at| at.elapsed()))
        {
            return;
        }
        let need_audio = active
            .iter()
            .any(|widget| matches!(widget, Widget::AudioOutput | Widget::Microphone));
        let need_recycle_bin = active.contains(&Widget::RecycleBin);
        let need_temperature = active.contains(&Widget::Temperature);
        self.probe_attempt.set(Some(Instant::now()));
        self.probe_loading.set(true);
        let previous = self.widgets.borrow().local.probe.clone();
        self.work(move || {
            Event::LocalProbe(
                crate::widget_data::sample_local_probe(
                    &previous,
                    need_audio,
                    need_recycle_bin,
                    need_temperature,
                ),
                None,
            )
        });
    }

    fn local_widget_tick(&self) {
        self.update_status();
        self.update_sampler();
        self.refresh_local_inputs(true);
        self.tick_timers();
        self.request_local_probe();
        self.request_widget_data(false);
        let active = self.active_widgets();
        let providers: Vec<_> = self
            .settings
            .borrow()
            .pins
            .iter()
            .filter_map(Widget::of)
            .filter_map(Widget::social_provider)
            .collect();
        for provider in providers {
            self.refresh_social(provider, false);
        }
        let mut settings = self.settings.borrow_mut();
        let tracking = settings
            .pins
            .iter()
            .any(|item| Widget::of(item) == Some(Widget::ScreenTime));
        let monitoring = settings
            .pins
            .iter()
            .any(|item| Widget::of(item) == Some(Widget::SystemMonitor));
        let upcoming = settings
            .pins
            .iter()
            .any(|item| Widget::of(item) == Some(Widget::Upcoming));
        let previous = settings.screen_time;
        let monitor_open = self.resource_monitor.visible();
        let studio_widgets_open = self.studio.widgets_visible();
        let live_metrics = needs_live_metrics(&active, monitor_open, studio_widgets_open);
        let mut widgets = self.widgets.borrow_mut();
        let prev_resources = widgets.metrics.resources;
        widgets
            .metrics
            .sample_gpu(monitoring || monitor_open || studio_widgets_open);
        if live_metrics || tracking {
            widgets.tick_metrics(&mut settings.screen_time, tracking);
        }
        let resource_usage = widgets.metrics.resources;
        let timers_running = widgets.running() || widgets.local.timers_running(true, true);
        drop(widgets);
        let changed = settings.screen_time != previous;
        drop(settings);
        if (upcoming || unsafe { IsWindowVisible(self.calendar.hwnd).as_bool() })
            && self
                .calendar_last_refresh
                .get()
                .is_none_or(|last| last.elapsed().as_secs() >= 900)
        {
            self.refresh_calendar();
        }
        if changed {
            self.screen_time_dirty.set(true);
        }
        if self.screen_time_dirty.get()
            && self.screen_time_checkpoint.get().elapsed().as_secs() >= 60
        {
            self.screen_time_checkpoint.set(Instant::now());
            self.defer_save();
        }
        if (changed || (monitoring && resource_usage != prev_resources)) && self.any_dock_visible()
        {
            self.render_soon();
        }
        if monitor_open || monitoring {
            self.resource_monitor.refresh(resource_usage, monitoring);
        }
        self.trim_hidden_buffers();
        let interval = local_tick_interval_ms(live_metrics, timers_running);
        if self.local_tick_ms.replace(interval) != interval {
            unsafe {
                SetTimer(Some(self.dock), LOCAL_WIDGET_TICK, interval, None);
            }
        }
    }

    fn trim_hidden_buffers(&self) {
        let now = Instant::now();
        let mut freed = false;
        freed |= self.studio.trim_if_hidden(now);
        freed |= self.calendar.trim_if_hidden(now);
        freed |= self.resource_monitor.trim_if_hidden(now);
        freed |= self.media_panel.trim_if_hidden(now);
        freed |= self.quick_panel.trim_if_hidden(now);
        freed |= self.launcher.trim_if_hidden(now);
        freed |= self.panel.trim_if_hidden(now);
        freed |= self.tray_flyout.trim_if_hidden(now);
        freed |= self.wallpaper_browser.trim_if_hidden(now);
        for dock in self.docks_snapshot() {
            freed |= dock.trim_if_hidden(now);
        }
        let any_popup_visible = self.panel.open.get()
            || self.media_panel.visible()
            || self.quick_panel.visible()
            || self.launcher.visible()
            || self.resource_monitor.visible()
            || self.tray_flyout.visible()
            || self.wallpaper_browser.visible()
            || unsafe {
                IsWindowVisible(self.studio.hwnd).as_bool()
                    || IsWindowVisible(self.calendar.hwnd).as_bool()
            };
        if freed && !any_popup_visible {
            crate::perf::trim_working_set();
        }
    }

    fn update_status(&self) {
        if self.battery_checked.get().elapsed().as_secs() >= 10 {
            let current = Battery::read();
            if self.battery.replace(current).level.is_some() != current.level.is_some() {
                self.rebuild_dock();
            }
            self.battery_checked.set(Instant::now());
            self.request_weather();
        }
    }

    fn toggle_overflow(&self) {
        let dock = self.active_dock();
        if self.tray_flyout.visible() && self.tray_dock.get() == Some(dock.hwnd) {
            self.tray_flyout.hide();
            self.tray_dock.set(None);
            unsafe {
                let _ = KillTimer(Some(self.dock), TRAY_DISMISS);
            }
            return;
        }
        self.dismiss_panel(false, false);
        self.studio.hide();
        self.tray_dock.set(Some(dock.hwnd));
        let layout = dock.layout.get();
        let area = dock.area.get();
        let position = TrayFlyout::position(layout, area);
        let (material, hidden) = {
            let settings = self.settings.borrow();
            (
                crate::glass::Material {
                    scale: layout.scale,
                    contrast: settings.high_contrast || self.system_contrast.get(),
                    opacity: settings.opacity,
                    tint: settings.tint,
                },
                settings.hidden_apps.clone(),
            )
        };
        let generation = self.tray_flyout.show(position, area, material);
        unsafe {
            let _ = SetTimer(Some(self.dock), TRAY_DISMISS, 40, None);
        }
        self.work(move || {
            let scanned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let Ok(_apartment) = apps::Apartment::enter() else {
                    return (Vec::new(), "Could not read tray shortcuts".into());
                };
                TrayFlyout::scan(hidden)
            }));
            match scanned {
                Ok((icons, message)) => Event::TrayIcons(generation, icons, message),
                Err(_) => {
                    Event::TrayIcons(generation, Vec::new(), "Could not load tray icons".into())
                }
            }
        });
    }

    fn activate_tray_entry(&self, index: usize, menu: bool) {
        let Some(entry) = self.tray_flyout.entry(index) else {
            return;
        };
        self.tray_flyout.hide();
        if !menu && TrayFlyout::invoke_native(&entry) {
            return;
        }
        let Some(item) = entry.app else { return };
        if !menu {
            self.open_app(item);
            return;
        }
        let hidden = self.settings.borrow().is_hidden(&item);
        let mut actions = vec![(1, "Open app", false)];
        if hidden {
            actions.push((2, "Restore to dock", false));
        }
        match self.popup(self.active_dock().hwnd, cursor(), &actions) {
            1 => self.open_app(item),
            2 => {
                if self.settings.borrow().pins.len() < MAX_PINS {
                    self.pin_app(item);
                } else {
                    self.settings.borrow_mut().show_app(&item);
                    self.changed_pins();
                }
            }
            _ => {}
        }
    }

    fn dismiss_tray_outside_click(&self) {
        if !self.tray_flyout.visible() {
            unsafe {
                let _ = KillTimer(Some(self.dock), TRAY_DISMISS);
            }
            return;
        }
        let pressed = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 };
        if !pressed {
            return;
        }
        let pointer = cursor();
        let inside = |hwnd| {
            let mut rect = RECT::default();
            unsafe {
                GetWindowRect(hwnd, &mut rect).is_ok()
                    && pointer.x >= rect.left
                    && pointer.x < rect.right
                    && pointer.y >= rect.top
                    && pointer.y < rect.bottom
            }
        };
        let inside_any_dock = self.docks_snapshot().iter().any(|dock| inside(dock.hwnd));
        if !inside(self.tray_flyout.hwnd) && !inside_any_dock {
            self.tray_flyout.hide();
            unsafe {
                let _ = KillTimer(Some(self.dock), TRAY_DISMISS);
            }
        }
    }

    fn request_weather(&self) {
        let city = self.settings.borrow().weather_city.clone();
        if city.is_empty()
            || self
                .weather_attempt
                .get()
                .is_some_and(|last| last.elapsed().as_secs() < 900)
        {
            return;
        }
        self.weather_attempt.set(Some(Instant::now()));
        self.work(move || {
            let result = status::weather(&city);
            Event::Weather(city, result)
        });
    }

    fn show_calendar(&self, weather: bool) {
        self.dismiss_panel(false, false);
        self.hide_preview();
        let settings = self.settings.borrow();
        self.calendar.show(
            &settings.weather_city,
            weather,
            settings.high_contrast || self.system_contrast.get(),
        );
        drop(settings);
        self.redraw_calendar();
        if let Some(value) = self.weather.borrow().as_ref() {
            self.calendar.notice(&format!(
                "{} · {} · {} · Open-Meteo",
                value.place, value.condition, value.display
            ));
        }
        if self
            .calendar_last_refresh
            .get()
            .is_none_or(|last| last.elapsed().as_secs() >= 900)
        {
            self.refresh_calendar();
        }
    }

    fn redraw_calendar(&self) {
        let settings = self.settings.borrow();
        let remote = self.calendar_remote.borrow();
        self.calendar
            .account_notice(if settings.calendar_feeds.is_empty() {
                "Add a local event or connect a calendar feed."
            } else {
                "Showing local events and events from connected feeds."
            });
        self.calendar.redraw(
            &settings.calendar_events,
            &remote[..],
            settings
                .todos
                .items
                .iter()
                .map(|todo| (todo.text.clone(), todo.done))
                .collect(),
        );
    }

    fn refresh_calendar(&self) {
        if self.calendar_connecting.get() {
            return;
        }
        let feeds = self.settings.borrow().calendar_feeds.clone();
        if feeds.is_empty() {
            return;
        }
        self.calendar_last_refresh.set(Some(Instant::now()));
        let id = self.calendar_generation.get().wrapping_add(1);
        self.calendar_generation.set(id);
        self.calendar.notice("Updating calendar feeds…");
        self.work(move || {
            Event::Calendar(
                id,
                feeds
                    .iter()
                    .map(|feed| (feed.provider, feed.fetch()))
                    .collect(),
            )
        });
    }

    fn calendar_command(&self, id: usize) {
        if let Some(provider) = id
            .checked_sub(agenda::FIRST_PROVIDER)
            .filter(|&index| index < agenda::PROVIDERS.len())
        {
            self.calendar.select_provider(provider);
            self.redraw_calendar();
            return;
        }
        let todo = |first: usize| id.checked_sub(first).filter(|&index| index < 100);
        if let Some(index) = todo(agenda::TODO_TOGGLE) {
            self.settings.borrow_mut().todos.toggle(index);
            self.save();
            self.redraw_calendar();
            return;
        }
        if let Some(index) = todo(agenda::TODO_REMOVE) {
            self.settings.borrow_mut().todos.remove(index);
            self.save();
            self.redraw_calendar();
            return;
        }
        match id {
            agenda::SETTINGS => self.calendar.set_setup(true),
            agenda::DONE => self.calendar.set_setup(false),
            agenda::ESCAPE => {
                self.calendar.hide();
                return;
            }
            agenda::TODO_ADD => {
                let was_menu_open = self.panel.menu_open.replace(true);
                let text =
                    studio::prompt_on_top(self.calendar.hwnd, "New to-do", "What is to be done?");
                self.panel.menu_open.set(was_menu_open);
                if let Some(text) = text
                    && self.settings.borrow_mut().todos.add(&text)
                {
                    self.save();
                }
            }
            agenda::ENTRY_KIND => {
                self.calendar
                    .choose_kind(|point, entries| self.popup(self.calendar.hwnd, point, entries));
                return;
            }
            agenda::MINIMIZE => {
                self.calendar.end_drag();
                unsafe {
                    let _ = ShowWindow(self.calendar.hwnd, SW_MINIMIZE);
                }
                return;
            }
            agenda::CLOSE => {
                self.calendar.hide();
                return;
            }
            agenda::TODAY => self.calendar.today(),
            agenda::ADD | agenda::ENTER => {
                if let Some(item) = self.calendar.local_entry() {
                    self.settings.borrow_mut().calendar_events.push(item);
                    self.save();
                }
            }
            agenda::REMOVE => {
                if let Some(index) = self.calendar.selection()
                    && index < self.settings.borrow().calendar_events.len()
                {
                    self.settings.borrow_mut().calendar_events.remove(index);
                    self.save();
                }
            }
            agenda::CONNECT => {
                let provider = self.calendar.source();
                let Some(name) = agenda::PROVIDERS.get(provider) else {
                    return;
                };
                // The link lives on the provider's site, so open that page first.
                let hint = match agenda::FEED_PAGES[provider] {
                    Some((page, hint)) => {
                        self.open_app(apps::action(&format!("{name} calendar settings"), page));
                        hint
                    }
                    None => {
                        "1. Open your calendar in its website or app.\n\
                         2. Find its share, publish or export settings.\n\
                         3. Look for an ICS, iCal or \"subscribe\" link.\n\
                         4. Copy it (starts with https:// or webcal://).\n\
                         5. Paste it below and press Save.\n\
                         A downloaded .ics file will not work, only a link."
                    }
                };
                let was_menu_open = self.panel.menu_open.replace(true);
                let url = studio::prompt_on_top(
                    self.calendar.hwnd,
                    &format!("Connect {name} calendar"),
                    hint,
                );
                self.panel.menu_open.set(was_menu_open);
                let Some(url) = url else {
                    return;
                };
                let Some(feed) = agenda::Feed::new(provider, url.trim()) else {
                    self.calendar.notice(
                        "Enter an HTTPS or webcal iCalendar address that Windows can protect.",
                    );
                    return;
                };
                let generation = self.calendar_generation.get().wrapping_add(1);
                self.calendar_generation.set(generation);
                self.calendar_last_refresh.set(Some(Instant::now()));
                self.calendar_connecting.set(true);
                self.calendar.notice("Checking calendar feed…");
                self.work(move || {
                    let result = feed.fetch();
                    Event::CalendarConnect(generation, feed, result)
                });
                return;
            }
            agenda::DISCONNECT => {
                let provider = self.calendar.source();
                if provider < agenda::PROVIDERS.len() {
                    let mut settings = self.settings.borrow_mut();
                    let count = settings.calendar_feeds.len();
                    settings
                        .calendar_feeds
                        .retain(|old| old.provider != provider);
                    let changed = count != settings.calendar_feeds.len();
                    drop(settings);
                    if !changed {
                        self.calendar.notice("This provider has no connected feed.");
                        return;
                    }
                    self.calendar_remote.borrow_mut()[provider].clear();
                    self.calendar_generation
                        .set(self.calendar_generation.get().wrapping_add(1));
                    self.calendar_last_refresh.set(None);
                    self.calendar_connecting.set(false);
                    self.save();
                    self.calendar.notice("Calendar feed disconnected.");
                }
            }
            agenda::REFRESH => self.refresh_calendar(),
            agenda::WEATHER => {
                let city = self.calendar.city();
                self.settings.borrow_mut().weather_city.clone_from(&city);
                self.weather.replace(None);
                self.weather_attempt.set(None);
                self.reset_weather_widgets();
                self.calendar.notice(if city.is_empty() {
                    "Weather location cleared."
                } else {
                    "Looking up weather…"
                });
                self.save();
                self.request_weather();
                self.render_soon();
            }
            _ => return,
        }
        self.redraw_calendar();
        self.update_studio();
        self.render_soon();
    }

    fn set_hotkey(&self, shortcut: Shortcut) -> bool {
        let old = self.hotkey.get();
        if old.is_some_and(|(old, _)| old == shortcut) {
            return true;
        }
        let (modifiers, key) = match shortcut {
            Shortcut::CtrlAltSpace => (MOD_CONTROL | MOD_ALT, VK_SPACE.0),
            Shortcut::CtrlShiftSpace => (MOD_CONTROL | MOD_SHIFT, VK_SPACE.0),
            Shortcut::CtrlAltK => (MOD_CONTROL | MOD_ALT, u16::from(b'K')),
        };
        let id = if old.is_some_and(|(_, id)| id == HOTKEY) {
            HOTKEY + 1
        } else {
            HOTKEY
        };
        unsafe {
            if RegisterHotKey(
                Some(self.dock),
                id,
                modifiers | MOD_NOREPEAT,
                u32::from(key),
            )
            .is_err()
            {
                return false;
            }
            if let Some((_, previous_id)) = old {
                let _ = UnregisterHotKey(Some(self.dock), previous_id);
            }
        }
        self.hotkey.set(Some((shortcut, id)));
        self.update_tooltips();
        true
    }

    fn sync_list_hotkeys(&self) {
        let (todo_mode, notes_mode) = {
            let settings = self.settings.borrow();
            (settings.todo_hotkey, settings.notes_hotkey)
        };
        for (id, mode, key) in [
            (TODO_HOTKEY, todo_mode, b'T'),
            (NOTES_HOTKEY, notes_mode, b'N'),
        ] {
            unsafe {
                let _ = UnregisterHotKey(Some(self.dock), id);
                let modifiers = match mode {
                    crate::settings::HotkeyMode::CtrlAlt => MOD_CONTROL | MOD_ALT,
                    crate::settings::HotkeyMode::CtrlShift => MOD_CONTROL | MOD_SHIFT,
                    crate::settings::HotkeyMode::Disabled => continue,
                };
                // Another program may own the combination; the tiles still work.
                let _ = RegisterHotKey(
                    Some(self.dock),
                    id,
                    modifiers | MOD_NOREPEAT,
                    u32::from(key),
                );
            }
        }
    }

    fn pick_settings_file(&self, owner: HWND, save: bool) -> Option<PathBuf> {
        use windows::Win32::Foundation::ERROR_CANCELLED;
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
        use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
        use windows::Win32::UI::Shell::{
            FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FileOpenDialog,
            FileSaveDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
        };
        unsafe {
            let filters = [COMDLG_FILTERSPEC {
                pszName: w!("GlassDrift settings (*.json)"),
                pszSpec: w!("*.json"),
            }];
            let item = if save {
                let dialog: IFileSaveDialog =
                    CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                let _ = dialog.SetTitle(w!("Export GlassDrift settings"));
                let _ = dialog.SetOptions(
                    dialog.GetOptions().unwrap_or_default()
                        | FOS_FORCEFILESYSTEM
                        | FOS_OVERWRITEPROMPT,
                );
                let _ = dialog.SetFileTypes(&filters);
                let _ = dialog.SetDefaultExtension(w!("json"));
                let _ = dialog.SetFileName(w!("glassdrift-settings.json"));
                if let Err(err) = dialog.Show(Some(owner)) {
                    let _ = err.code() == ERROR_CANCELLED.to_hresult();
                    return None;
                }
                dialog.GetResult().ok()?
            } else {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                let _ = dialog.SetTitle(w!("Import GlassDrift settings"));
                let _ = dialog.SetOptions(
                    dialog.GetOptions().unwrap_or_default()
                        | FOS_FORCEFILESYSTEM
                        | FOS_FILEMUSTEXIST,
                );
                let _ = dialog.SetFileTypes(&filters);
                if let Err(err) = dialog.Show(Some(owner)) {
                    let _ = err.code() == ERROR_CANCELLED.to_hresult();
                    return None;
                }
                dialog.GetResult().ok()?
            };
            let path = apps::shell_string(item.GetDisplayName(SIGDN_FILESYSPATH).ok()?);
            (!path.is_empty()).then(|| PathBuf::from(path))
        }
    }

    fn tools_menu(&self, point: POINT) {
        let owner = if unsafe { IsWindowVisible(self.studio.hwnd).as_bool() } {
            self.studio.hwnd
        } else {
            self.active_dock().hwnd
        };
        let (todo_label, notes_label, clip_count) = {
            let settings = self.settings.borrow();
            (
                format!("To-do hotkey: {}", settings.todo_hotkey.label('T')),
                format!("Notes hotkey: {}", settings.notes_hotkey.label('N')),
                self.clipboard_history.borrow().len(),
            )
        };
        let clear_label = if clip_count > 0 {
            format!("Clear clipboard history ({clip_count})")
        } else {
            "Clear clipboard history".into()
        };
        let choices = [
            (1, "Export settings…", false),
            (2, "Import settings…", false),
            (3, todo_label.as_str(), false),
            (4, notes_label.as_str(), false),
            (5, clear_label.as_str(), false),
            (6, "Set world clocks…", false),
            (7, "Set search shortcuts…", false),
        ];
        match self.popup(owner, point, &choices) {
            1 => {
                if let Some(path) = self.pick_settings_file(owner, true) {
                    if let Err(error) = self.settings.borrow().export_to(&path) {
                        self.message("Could not export settings", &error.to_string());
                    } else {
                        self.message(
                            "Settings exported",
                            &format!(
                                "Saved preferences (without API keys) to {}.",
                                path.display()
                            ),
                        );
                    }
                }
            }
            2 => {
                if let Some(path) = self.pick_settings_file(owner, false) {
                    match Settings::import_from(&path) {
                        Ok(imported) => {
                            let shortcut = imported.shortcut;
                            if let Err(error) = imported.save(&self.settings_file) {
                                self.message(
                                    "Could not save imported settings",
                                    &error.to_string(),
                                );
                                return;
                            }
                            *self.settings.borrow_mut() = imported;
                            self.sync_taskbar();
                            self.sync_list_hotkeys();
                            let _ = self.set_hotkey(shortcut);
                            {
                                let settings = self.settings.borrow();
                                theme::set_accent(&settings.accent);
                                theme::configure(settings.appearance, settings.glass_finish);
                                theme::set_high_contrast(
                                    self.system_contrast.get() || settings.high_contrast,
                                );
                            }
                            self.changed_pins();
                            self.update_studio();
                            self.update_tooltips();
                            self.render_soon();
                        }
                        Err(error) => {
                            self.message(
                                "Invalid settings file",
                                &format!("Could not import {}: {error}", path.display()),
                            );
                        }
                    }
                }
            }
            3 => {
                {
                    let mut settings = self.settings.borrow_mut();
                    settings.todo_hotkey = settings.todo_hotkey.next();
                }
                self.sync_list_hotkeys();
                if let Err(error) = self.settings.borrow().save(&self.settings_file) {
                    self.message("Could not save settings", &error.to_string());
                }
            }
            4 => {
                {
                    let mut settings = self.settings.borrow_mut();
                    settings.notes_hotkey = settings.notes_hotkey.next();
                }
                self.sync_list_hotkeys();
                if let Err(error) = self.settings.borrow().save(&self.settings_file) {
                    self.message("Could not save settings", &error.to_string());
                }
            }
            5 => {
                self.clipboard_history.borrow_mut().clear();
                if crate::clipboard::query(&self.panel.query()).is_some() {
                    self.refresh_rows(false);
                }
            }
            6 => {
                let current =
                    crate::ui_tools::format_world_clocks(&self.settings.borrow().world_clocks);
                if let Some(input) = self.prompt(
                    owner,
                    "World Clocks",
                    "Up to 3 LABEL=Windows Time Zone entries (blank resets defaults)",
                    &current,
                ) {
                    match crate::ui_tools::parse_world_clocks(&input) {
                        Ok(clocks) => {
                            self.settings.borrow_mut().world_clocks = clocks;
                            if let Err(error) = self.settings.borrow().save(&self.settings_file) {
                                self.message("Could not save settings", &error.to_string());
                            }
                            self.render_soon();
                        }
                        Err(error) => self.message("Invalid world clocks", &error),
                    }
                }
            }
            7 => {
                let current = crate::ui_tools::format_search_shortcuts(
                    &self.settings.borrow().search_shortcuts,
                );
                if let Some(input) = self.prompt(
                    owner,
                    "Search Shortcuts",
                    "Comma-separated key=https://...{query} entries (blank clears all)",
                    &current,
                ) {
                    match crate::ui_tools::parse_search_shortcuts(&input) {
                        Ok(shortcuts) => {
                            self.settings.borrow_mut().search_shortcuts = shortcuts;
                            if let Err(error) = self.settings.borrow().save(&self.settings_file) {
                                self.message("Could not save settings", &error.to_string());
                            }
                        }
                        Err(error) => self.message("Invalid search shortcuts", &error),
                    }
                }
            }
            _ => {}
        }
    }

    fn popup(&self, owner: HWND, point: POINT, entries: &[(usize, &str, bool)]) -> usize {
        // The menu takes focus, which must not dismiss the window it came from.
        let was_menu_open = self.panel.menu_open.replace(true);
        let choice = menu::track(owner, point, entries);
        self.panel.menu_open.set(was_menu_open);
        choice
    }

    fn prompt(&self, owner: HWND, title: &str, label: &str, current: &str) -> Option<String> {
        let was_menu_open = self.panel.menu_open.replace(true);
        let value = studio::prompt(owner, title, label, current);
        self.panel.menu_open.set(was_menu_open);
        value
    }

    fn prompt_secret(&self, owner: HWND, title: &str, label: &str) -> Option<String> {
        let was_menu_open = self.panel.menu_open.replace(true);
        let value = studio::prompt_secret(owner, title, label);
        self.panel.menu_open.set(was_menu_open);
        value
    }

    fn message(&self, title: &str, message: &str) {
        let owner = if self.panel.open.get() {
            self.panel.hwnd
        } else if unsafe { IsWindowVisible(self.studio.hwnd).as_bool() } {
            self.studio.hwnd
        } else {
            self.active_dock().hwnd
        };
        let was_menu_open = self.panel.menu_open.replace(true);
        studio::show_notice(owner, title, message);
        self.panel.menu_open.set(was_menu_open);
    }

    fn add_tray(&self) {
        let mut info = self.tray_info();
        info.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        info.uCallbackMessage = TRAY;
        info.hIcon =
            unsafe { LoadIconW(Some(self.instance), PCWSTR(std::ptr::without_provenance(1))) }
                .unwrap_or_default();
        for (slot, value) in info.szTip.iter_mut().zip("GlassDrift".encode_utf16()) {
            *slot = value;
        }
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &info);
        }
    }

    fn remove_tray(&self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.tray_info());
        }
    }

    fn tray_info(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.dock,
            uID: 1,
            ..Default::default()
        }
    }

    fn hide_modes(&self) -> (bool, bool) {
        let settings = self.settings.borrow();
        (settings.auto_hide_fullscreen, settings.auto_hide_overlap)
    }

    fn dock_should_hide(dock: &DockWindow, (fullscreen, overlap): (bool, bool)) -> bool {
        (fullscreen && dock.fullscreen.get()) || (overlap && dock.overlapping.get())
    }

    fn show_dock(&self) {
        let paused = self.paused.get();
        let mode = self.hide_modes();
        for dock in self.docks_snapshot() {
            self.set_dock_window_visible(&dock, !paused && !Self::dock_should_hide(&dock, mode));
        }
        self.sync_auto_hide_timer();
    }

    fn sync_auto_hide_timer(&self) {
        let mode = self.hide_modes();
        let any_obstructed = self
            .docks_snapshot()
            .iter()
            .any(|dock| Self::dock_should_hide(dock, mode));
        let active = should_poll_auto_hide(self.paused.get(), mode.0 || mode.1, any_obstructed);
        if self.auto_hide_polling.get() == active {
            return;
        }
        unsafe {
            if active {
                self.auto_hide_polling
                    .set(SetTimer(Some(self.dock), AUTO_HIDE_POLL, 70, None) != 0);
            } else {
                let _ = KillTimer(Some(self.dock), AUTO_HIDE_POLL);
                self.auto_hide_polling.set(false);
            }
        }
    }

    fn schedule_overlap_refresh(&self) {
        if !self.overlap_refresh_pending.replace(true)
            && unsafe { SetTimer(Some(self.dock), WINDOW_OVERLAP_REFRESH, 35, None) } == 0
        {
            self.overlap_refresh_pending.set(false);
            self.update_fullscreen();
        }
    }

    fn set_dock_window_visible(&self, dock: &DockWindow, visible: bool) {
        if !visible && self.media_dock.get() == Some(dock.hwnd) {
            self.media_panel.hide();
        }
        if !visible && self.quick_dock.get() == Some(dock.hwnd) {
            self.quick_panel.hide();
        }
        if !visible && self.launcher_dock.get() == Some(dock.hwnd) {
            self.launcher.hide();
        }
        if visible == unsafe { IsWindowVisible(dock.hwnd).as_bool() } {
            return;
        }
        let sample_active = {
            let settings = self.settings.borrow();
            settings.sample_backdrop && !settings.high_contrast && !self.system_contrast.get()
        };
        if visible {
            {
                let mut tracker = dock.idle.get();
                tracker.mark_shown();
                dock.idle.set(tracker);
            }
            dock.last_frame_hash.set(0);
            self.capture_dock_backdrop(dock, sample_active);
            self.draw_single_or_report(dock);
            unsafe {
                let _ = SetWindowPos(
                    dock.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        } else {
            if self.tray_dock.get() == Some(dock.hwnd) {
                self.tray_flyout.hide();
            }
            if self.hover_dock.get() == Some(dock.hwnd) {
                self.hover_dock.set(None);
                self.hide_preview();
            }
            {
                let mut visual = dock.visual.borrow_mut();
                (visual.hover, visual.pointer) = (None, None);
            }
            {
                let mut tracker = dock.idle.get();
                tracker.mark_hidden(Instant::now());
                dock.idle.set(tracker);
            }
            unsafe {
                let _ = ShowWindow(dock.hwnd, SW_HIDE);
            }
        }
        self.capture_backdrops(true);
        self.schedule_widgets();
    }

    fn auto_hide_poll(&self) {
        let mode = self.hide_modes();
        if self.paused.get() || !(mode.0 || mode.1) {
            self.sync_auto_hide_timer();
            return;
        }

        let pointer = cursor();
        let pointer_monitor =
            monitor_info(unsafe { MonitorFromPoint(pointer, MONITOR_DEFAULTTONULL) })
                .map(|info| info.rcMonitor);
        let capture = unsafe { GetCapture() };
        let focused = unsafe { GetFocus() };
        for dock in self.docks_snapshot() {
            if !Self::dock_should_hide(&dock, mode) {
                continue;
            }
            let visible = unsafe { IsWindowVisible(dock.hwnd).as_bool() };
            let held_open = visible
                && (capture == dock.hwnd
                    || focused == dock.hwnd
                    || (self.panel.open.get() && self.panel_dock.get() == Some(dock.hwnd))
                    || (self.tray_flyout.visible() && self.tray_dock.get() == Some(dock.hwnd))
                    || (self.media_panel.visible() && self.media_dock.get() == Some(dock.hwnd))
                    || (self.quick_panel.visible() && self.quick_dock.get() == Some(dock.hwnd))
                    || (self.launcher.visible() && self.launcher_dock.get() == Some(dock.hwnd))
                    || (self.hover_dock.get() == Some(dock.hwnd)
                        && self
                            .preview
                            .borrow()
                            .as_ref()
                            .is_some_and(|preview| preview.contains(pointer))));
            let revealed = pointer_monitor.is_some_and(|monitor| {
                pointer_reveals_dock(pointer, dock.dock_rect(), monitor, visible)
            });
            self.set_dock_window_visible(&dock, held_open || revealed);
        }
    }

    fn reveal_dock(&self) {
        self.paused.set(false);
        self.rebuild_dock();
        self.show_dock();
        self.set_dock_window_visible(&self.active_dock(), true);
    }

    fn update_fullscreen(&self) {
        let (hide_fullscreen, hide_overlap) = self.hide_modes();
        if !hide_fullscreen && !hide_overlap {
            return;
        }

        let overlap_frames: Vec<_> = if hide_overlap {
            self.windows
                .borrow()
                .iter()
                .filter_map(window_overlap_frame)
                .collect()
        } else {
            Vec::new()
        };
        let fullscreen_frames = hide_fullscreen.then(foreground_window_frames).flatten();
        let mut visibility_changed = false;
        for dock in self.docks_snapshot() {
            let previous = Self::dock_should_hide(&dock, (hide_fullscreen, hide_overlap));
            let rect = dock.dock_rect();
            let monitor = dock.monitor.get();
            if let Some(frames) = fullscreen_frames {
                dock.fullscreen
                    .set(frames.into_iter().flatten().any(|(bounds, maximized)| {
                        window_covers_dock(bounds, maximized, rect, dock.work.get(), monitor)
                    }));
            } else if !hide_fullscreen {
                dock.fullscreen.set(false);
            }
            dock.overlapping
                .set(overlap_frames.iter().any(|&(bounds, maximized_on)| {
                    window_reaches_dock(bounds, maximized_on, rect, monitor)
                }));
            let hidden = Self::dock_should_hide(&dock, (hide_fullscreen, hide_overlap));
            if previous != hidden {
                self.set_dock_window_visible(&dock, !self.paused.get() && !hidden);
                visibility_changed = true;
            }
        }
        if visibility_changed {
            self.capture_backdrops(true);
        }
        self.sync_auto_hide_timer();
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct WidgetTickInputs {
    any_dock_visible: bool,
    reduced_motion: bool,
    visualizing: bool,
    dancing: bool,
    battery_charging: bool,
    stopwatch_running: bool,
    pomodoro_or_timer_running: bool,
    clock_with_seconds_pinned: bool,
    media_pinned: bool,
    media_playing: bool,
    time_to_minute_ms: u32,
}

fn widget_tick_delay_ms(inputs: WidgetTickInputs) -> Option<u32> {
    if !inputs.any_dock_visible {
        return None;
    }
    if !inputs.reduced_motion && (inputs.dancing || inputs.visualizing) {
        return Some(33);
    }
    if inputs.stopwatch_running {
        return Some(250);
    }
    if inputs.pomodoro_or_timer_running
        || inputs.clock_with_seconds_pinned
        || (inputs.battery_charging && !inputs.reduced_motion)
        || (inputs.media_pinned && inputs.media_playing)
    {
        return Some(1_000);
    }
    if inputs.media_pinned {
        return Some(2_000);
    }
    Some(inputs.time_to_minute_ms.max(1_000))
}

fn should_poll_auto_hide(paused: bool, auto_hide_fullscreen: bool, any_fullscreen: bool) -> bool {
    !paused && auto_hide_fullscreen && any_fullscreen
}

fn backdrop_timer_ms(panel_sampling: bool, any_window_backed: bool, still: u32) -> Option<u32> {
    if panel_sampling {
        Some(glass::STILL_INTERVAL_MS)
    } else if any_window_backed && still <= 6 {
        Some(if still < 2 {
            250
        } else {
            glass::STILL_INTERVAL_MS
        })
    } else {
        None
    }
}

fn needs_live_metrics(active: &[Widget], monitor_open: bool, studio_widgets_open: bool) -> bool {
    monitor_open
        || studio_widgets_open
        || active.iter().any(|w| {
            matches!(
                w,
                Widget::SystemMonitor
                    | Widget::Cpu
                    | Widget::Ram
                    | Widget::TopCpu
                    | Widget::TopRam
                    | Widget::Network
                    | Widget::ScreenTime
                    | Widget::DayTimeline
            )
        })
}

fn local_tick_interval_ms(live_metrics: bool, timers_running: bool) -> u32 {
    if live_metrics || timers_running {
        2_000
    } else {
        10_000
    }
}

fn layout_rect(layout: Layout) -> RECT {
    RECT {
        left: layout.origin.x,
        top: layout.origin.y,
        right: layout.origin.x + layout.width,
        bottom: layout.origin.y + layout.height,
    }
}

fn window_covers_dock(
    window: RECT,
    maximized: bool,
    dock: RECT,
    work_area: RECT,
    monitor: RECT,
) -> bool {
    dock_on_monitor(dock, monitor) && window_fills_display(window, work_area, monitor, maximized)
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info)
}

fn is_foreign_application(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut class = [0; 64];
        let len = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        pid != 0
            && pid != std::process::id()
            && !style.contains(WS_EX_NOACTIVATE)
            && !apps::is_click_through(style)
            && hwnd != GetShellWindow()
            && !matches!(
                String::from_utf16_lossy(&class[..len]).as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
    }
}

fn foreground_window_frames() -> Option<[Option<(RECT, bool)>; 2]> {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_invalid() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        if pid == std::process::id() {
            return None;
        }
        let frame = |window: HWND| {
            let mut rect = RECT::default();
            (is_foreign_application(window)
                && !IsIconic(window).as_bool()
                && GetWindowRect(window, &mut rect).is_ok())
            .then(|| (rect, IsZoomed(window).as_bool()))
        };
        let owner = GetAncestor(foreground, GA_ROOTOWNER);
        Some([
            frame(foreground),
            (owner != foreground).then(|| frame(owner)).flatten(),
        ])
    }
}

// Adapted from Smooth's overlap detection (GPL-3.0-only). See THIRD_PARTY_NOTICES.md.
fn window_overlap_frame(window: &OpenWindow) -> Option<(RECT, Option<RECT>)> {
    let hwnd = HWND(window.handle as *mut _);
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != window.pid || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        if cloaked != 0 {
            return None;
        }

        // DWM bounds exclude invisible resize borders.
        let mut bounds = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut bounds as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut bounds).is_err()
        {
            return None;
        }
        let maximized_on = IsZoomed(hwnd)
            .as_bool()
            .then(|| {
                monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))
                    .map(|monitor| monitor.rcMonitor)
            })
            .flatten();
        Some((bounds, maximized_on))
    }
}

fn window_reaches_dock(
    bounds: RECT,
    maximized_on: Option<RECT>,
    dock: RECT,
    monitor: RECT,
) -> bool {
    // A maximized frame can extend across an adjoining display by a few pixels.
    maximized_on.is_none_or(|source| source == monitor) && dock_on_monitor(bounds, dock)
}

fn window_fills_display(window: RECT, work_area: RECT, monitor: RECT, maximized: bool) -> bool {
    let covers = |bounds: RECT| {
        const FRAME_TOLERANCE: i32 = 2;
        window.left <= bounds.left + FRAME_TOLERANCE
            && window.top <= bounds.top + FRAME_TOLERANCE
            && window.right >= bounds.right - FRAME_TOLERANCE
            && window.bottom >= bounds.bottom - FRAME_TOLERANCE
    };
    covers(monitor) || (maximized && covers(work_area))
}

fn dock_on_monitor(dock: RECT, monitor: RECT) -> bool {
    dock.left < monitor.right
        && dock.right > monitor.left
        && dock.top < monitor.bottom
        && dock.bottom > monitor.top
}

fn pointer_reveals_dock(pointer: POINT, dock: RECT, monitor: RECT, visible: bool) -> bool {
    let top = if visible {
        dock.top
    } else {
        monitor.bottom - 2
    };
    dock_on_monitor(dock, monitor)
        && pointer.x >= dock.left
        && pointer.x < dock.right
        && pointer.y >= top
        && pointer.y < monitor.bottom
}

fn primary_monitor() -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(primary, &mut info);
    }
    info
}

fn primary_area() -> (RECT, u32) {
    let mut area = RECT::default();
    unsafe {
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut area as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_err()
        {
            area.right = GetSystemMetrics(SM_CXSCREEN);
            area.bottom = GetSystemMetrics(SM_CYSCREEN);
        }
        (area, GetDpiForSystem().max(96))
    }
}

fn device_name(raw: &[u16]) -> String {
    let end = raw.iter().position(|&ch| ch == 0).unwrap_or(raw.len());
    String::from_utf16_lossy(&raw[..end])
}

fn monitor_dpi(monitor: HMONITOR, fallback: u32) -> u32 {
    let (mut x, mut y) = (fallback, fallback);
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_ok() {
        x.max(96)
    } else {
        fallback.max(96)
    }
}

fn enumerate_display_infos(system_dpi: u32) -> Vec<DisplayInfo> {
    struct Context {
        system_dpi: u32,
        displays: Vec<DisplayInfo>,
    }
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        let mut info = MONITORINFOEXW {
            monitorInfo: MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool() {
            let context = unsafe { &mut *(data.0 as *mut Context) };
            context.displays.push(DisplayInfo {
                name: device_name(&info.szDevice),
                monitor: info.monitorInfo.rcMonitor,
                work: info.monitorInfo.rcWork,
                dpi: monitor_dpi(monitor, context.system_dpi),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        windows::core::BOOL(1)
    }
    let mut context = Context {
        system_dpi: system_dpi.max(96),
        displays: Vec::new(),
    };
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut context as *mut _ as isize),
        );
    }
    context.displays.sort_by_key(|display| !display.primary);
    context.displays
}

fn fallback_display(system_dpi: u32) -> DisplayInfo {
    let primary = primary_monitor();
    let work = primary_area().0;
    let monitor = if primary.rcMonitor.right > primary.rcMonitor.left
        && primary.rcMonitor.bottom > primary.rcMonitor.top
    {
        primary.rcMonitor
    } else {
        work
    };
    DisplayInfo {
        name: String::new(),
        monitor,
        work,
        dpi: system_dpi.max(96),
        primary: true,
    }
}

fn select_dock_displays(
    mode: &str,
    monitors: &[DisplayInfo],
    fallback: &DisplayInfo,
) -> Vec<DisplayInfo> {
    if mode == "all" {
        if monitors.is_empty() {
            vec![fallback.clone()]
        } else {
            monitors.to_vec()
        }
    } else if mode == "primary" {
        let chosen = monitors
            .iter()
            .find(|monitor| monitor.primary)
            .unwrap_or(fallback);
        vec![chosen.clone()]
    } else {
        let chosen = mode
            .strip_prefix("monitor:")
            .and_then(|name| monitors.iter().find(|monitor| monitor.name == name))
            .unwrap_or(fallback);
        vec![chosen.clone()]
    }
}

fn dock_layouts_for_displays(
    displays: &[DisplayInfo],
    dock_size: u8,
    dock_width: Option<f32>,
    slot_widths: &[f32],
    counts: [usize; 2],
    battery: bool,
) -> Vec<(RECT, Layout)> {
    displays
        .iter()
        .map(|display| {
            let area = display.work;
            let layout = Layout::new(
                area,
                display.dpi,
                dock_size,
                dock_width,
                slot_widths,
                counts,
                battery,
            );
            (area, layout)
        })
        .collect()
}

fn system_high_contrast() -> bool {
    let mut settings = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            settings.cbSize,
            Some((&mut settings as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    settings.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0
}

fn system_animations() -> bool {
    let mut animations = 1i32;
    // SPI_GETCLIENTAREAANIMATION writes a Win32 BOOL.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut animations as *mut i32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    animations != 0
}

fn point(data: LPARAM) -> POINT {
    POINT {
        x: data.0 as i16 as i32,
        y: (data.0 >> 16) as i16 as i32,
    }
}

fn calendar_date(time: SYSTEMTIME) -> u32 {
    u32::from(time.wYear) * 10_000 + u32::from(time.wMonth) * 100 + u32::from(time.wDay)
}

fn calendar_start(event: &agenda::Entry) -> Option<(u32, Option<(u16, u16)>)> {
    if event.time.is_empty() || event.time == "All day" {
        return Some((event.date, None));
    }
    let is_utc = event.time.ends_with(" UTC");
    let clock = event.time.strip_suffix(" UTC").unwrap_or(&event.time);
    let (hour, minute) = clock.split_once(':')?;
    let (hour, minute) = (hour.parse::<u16>().ok()?, minute.parse::<u16>().ok()?);
    if hour >= 24 || minute >= 60 {
        return None;
    }
    if !is_utc {
        return Some((event.date, Some((hour, minute))));
    }
    let utc = SYSTEMTIME {
        wYear: (event.date / 10_000).try_into().ok()?,
        wMonth: (event.date / 100 % 100) as u16,
        wDay: (event.date % 100) as u16,
        wHour: hour,
        wMinute: minute,
        ..Default::default()
    };
    let mut local = SYSTEMTIME::default();
    unsafe {
        windows::Win32::System::Time::SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local)
    }
    .ok()?;
    Some((calendar_date(local), Some((local.wHour, local.wMinute))))
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    point
}

unsafe extern "system" fn window_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_WINDOW.0
        && child == 0
        && !hwnd.is_invalid()
        && let Some(app) = state()
    {
        if event == EVENT_OBJECT_LOCATIONCHANGE {
            let foreground = hwnd == unsafe { GetForegroundWindow() };
            if app.settings.borrow().auto_hide_overlap {
                if foreground || app.running_handles.borrow().contains(&(hwnd.0 as isize)) {
                    app.schedule_overlap_refresh();
                }
            } else if foreground {
                app.update_fullscreen();
            }
            return;
        }
        let refresh = if event == EVENT_SYSTEM_FOREGROUND || event == EVENT_SYSTEM_MOVESIZEEND {
            app.update_fullscreen();
            true
        } else if event == EVENT_OBJECT_SHOW || event == EVENT_OBJECT_UNCLOAKED {
            // Child and untitled utility windows do not participate in activation.
            unsafe {
                GetAncestor(hwnd, GA_ROOT) == hwnd
                    && GetWindowTextLengthW(hwnd) > 0
                    && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            }
        } else {
            app.running_handles.borrow().contains(&(hwnd.0 as isize))
        };
        if refresh {
            app.schedule_refresh();
        }
    }
}

unsafe extern "system" fn dock_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        match message {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_PRINT | WM_PRINTCLIENT => {
                if let Some(dock) = app.dock_for(hwnd) {
                    dock.renderer.borrow().print(HDC(wparam.0 as *mut _));
                }
            }
            WM_MOUSEMOVE => app.mouse_move(hwnd, point(lparam)),
            WM_MOUSELEAVE => {
                if app.hover_dock.get() == Some(hwnd)
                    && app
                        .preview
                        .borrow()
                        .as_ref()
                        .is_some_and(|preview| preview.contains(cursor()))
                {
                    return LRESULT(0);
                }
                if let Some(dock) = app.dock_for(hwnd) {
                    let mut visual = dock.visual.borrow_mut();
                    (visual.hover, visual.pointer) = (None, None);
                }
                if app.hover_dock.get() == Some(hwnd) {
                    app.hover_dock.set(None);
                    app.hide_preview();
                }
                app.render_soon();
            }
            WM_LBUTTONDOWN => app.mouse_down(hwnd, point(lparam)),
            WM_LBUTTONUP => app.mouse_up(hwnd, point(lparam)),
            WM_SETCURSOR if lparam.0 as u16 == HTCLIENT as u16 => unsafe {
                let mut pointer = cursor();
                let edge = match app.resize.get() {
                    Some(DockResize::Height { .. }) => Some(ResizeEdge::Top),
                    Some(DockResize::Width { .. }) => Some(ResizeEdge::Left),
                    None if ScreenToClient(hwnd, &mut pointer).as_bool() => app
                        .dock_for(hwnd)
                        .and_then(|dock| dock.layout.get().resize_edge(pointer)),
                    None => None,
                };
                if let Some(edge) = edge
                    && let Ok(caret) = LoadCursorW(
                        None,
                        if matches!(edge, ResizeEdge::Top) {
                            IDC_SIZENS
                        } else {
                            IDC_SIZEWE
                        },
                    )
                {
                    SetCursor(Some(caret));
                    return LRESULT(1);
                }
                return DefWindowProcW(hwnd, message, wparam, lparam);
            },
            WM_CAPTURECHANGED => {
                app.finish_resize();
                app.remove_pressed.set(None);
                app.pointer.set(None);
                for dock in app.docks_snapshot() {
                    let mut visual = dock.visual.borrow_mut();
                    visual.pressed = None;
                    visual.insertion = None;
                }
                app.render_soon();
            }
            WM_DROPFILES => app.drop_files(hwnd, HDROP(wparam.0 as *mut _)),
            WM_RBUTTONUP => {
                app.active_dock.set(hwnd);
                let hit = app
                    .dock_for(hwnd)
                    .and_then(|dock| dock.layout.get().hit(point(lparam), &dock.visual.borrow()));
                match hit {
                    Some(Item::Brand) => crate::widget_data::system::open_windows_quick_menu(),
                    Some(Item::Pin(index)) => app.pin_menu(index, cursor()),
                    _ => app.show_menu(cursor()),
                }
            }
            WM_MBUTTONUP => app.launch_dock_app(hwnd, point(lparam)),
            WM_CONTEXTMENU => {
                if lparam.0 == -1 {
                    app.active_dock.set(hwnd);
                    app.show_menu(cursor());
                }
            }
            WM_KEYDOWN => app.dock_key(hwnd, wparam.0 as u16),
            WM_KILLFOCUS => {
                if let Some(dock) = app.dock_for(hwnd) {
                    dock.visual.borrow_mut().focus = None;
                    app.update_dock_focus_tooltip(&dock);
                }
                app.render_soon();
            }
            WM_HOTKEY if wparam.0 == TODO_HOTKEY as usize => {
                app.show_list(Widget::Todos, quick_panel::Page::Todos);
            }
            WM_HOTKEY if wparam.0 == NOTES_HOTKEY as usize => {
                app.show_list(Widget::Notes, quick_panel::Page::Notes);
            }
            WM_HOTKEY => {
                if app
                    .hotkey
                    .get()
                    .is_some_and(|(_, id)| id as usize == wparam.0)
                {
                    app.open_panel(true);
                }
            }
            message if message == crate::clipboard::UPDATE_MESSAGE => app.capture_clipboard(),
            FRAME => {
                app.pacer.arrived();
                crate::perf::record_timer(crate::perf::TimerKind::DockAnimate);
                app.animate();
            }
            WM_TIMER if wparam.0 == BACKDROP => {
                crate::perf::record_timer(crate::perf::TimerKind::DockBackdrop);
                app.capture_backdrops(true);
            }
            WM_TIMER if wparam.0 == DOCK_RESIZE => {
                crate::perf::record_timer(crate::perf::TimerKind::DockAnimate);
                app.resize_dock();
                unsafe {
                    if GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0 {
                        app.finish_resize();
                        if app.is_dock_window(GetCapture()) {
                            let _ = ReleaseCapture();
                        }
                    }
                }
            }
            WM_TIMER if wparam.0 == TRAY_DISMISS => {
                crate::perf::record_timer(crate::perf::TimerKind::TrayDismiss);
                app.dismiss_tray_outside_click();
            }
            WM_TIMER if wparam.0 == HOVER_PREVIEW => {
                crate::perf::record_timer(crate::perf::TimerKind::DockHoverTooltip);
                app.show_preview();
            }
            PREVIEW_ACTIVATE => app.activate_preview_window(wparam.0 as isize),
            PREVIEW_LEAVE => app.preview_pointer_left(),
            WM_TIMER if wparam.0 == WIDGET_TICK => {
                crate::perf::record_timer(crate::perf::TimerKind::DockWidget);
                app.update_status();
                app.tick_timers();
                app.refresh_local_inputs(false);
                app.schedule_widgets();
                if app.media_panel.visible() {
                    app.media_panel.update(app.media_selection());
                    app.media_panel.refresh();
                }
                app.draw_or_report();
            }
            WM_TIMER if wparam.0 == WINDOW_REFRESH => {
                crate::perf::record_timer(crate::perf::TimerKind::DockRefresh);
                unsafe {
                    let _ = KillTimer(Some(hwnd), WINDOW_REFRESH);
                }
                app.refresh_windows();
            }
            WM_TIMER if wparam.0 == WINDOW_OVERLAP_REFRESH => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), WINDOW_OVERLAP_REFRESH);
                }
                app.overlap_refresh_pending.set(false);
                app.update_fullscreen();
            }
            WM_TIMER if wparam.0 == AUTO_HIDE_POLL => {
                crate::perf::record_timer(crate::perf::TimerKind::DockAutoHide);
                app.auto_hide_poll();
            }
            WM_TIMER if wparam.0 == LOCAL_WIDGET_TICK => {
                crate::perf::record_timer(crate::perf::TimerKind::DockLocalWidget);
                app.local_widget_tick();
            }
            WM_TIMER if wparam.0 == TASKBAR_TICK => app.sync_taskbar(),
            WM_TIMER if wparam.0 == STATS_TICK => {
                crate::perf::record_timer(crate::perf::TimerKind::DockStats);
                crate::perf::report_interval();
            }
            WM_TIMER if wparam.0 == FILE_SEARCH_DEBOUNCE => {
                crate::perf::record_timer(crate::perf::TimerKind::DockRefresh);
                unsafe {
                    let _ = KillTimer(Some(hwnd), FILE_SEARCH_DEBOUNCE);
                }
                app.file_search.borrow_mut().debounce_elapsed();
                app.start_file_search();
            }
            WM_TIMER if wparam.0 == SAVE_RECENT => {
                crate::perf::record_timer(crate::perf::TimerKind::DockRefresh);
                unsafe {
                    let _ = KillTimer(Some(hwnd), SAVE_RECENT);
                }
                if app.recent_unsaved.get() {
                    app.save();
                }
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED | WM_POWERBROADCAST => {
                if hwnd != app.dock {
                    if message == WM_DPICHANGED {
                        unsafe {
                            let _ =
                                PostMessageW(Some(app.dock), DISPLAY_LAYOUT, WPARAM(0), LPARAM(0));
                        }
                    }
                    return LRESULT(0);
                }
                if message == WM_POWERBROADCAST {
                    app.battery.set(Battery::read());
                    app.schedule_widgets();
                }
                if message == WM_SETTINGCHANGE {
                    theme::refresh_system_appearance();
                    app.system_contrast.set(system_high_contrast());
                    theme::set_high_contrast(
                        app.system_contrast.get() || app.settings.borrow().high_contrast,
                    );
                    app.update_tooltips();
                    app.calendar.set_high_contrast(
                        app.system_contrast.get() || app.settings.borrow().high_contrast,
                    );
                    app.update_studio();
                    app.system_motion.set(system_animations());
                }
                if let Err(error) = app.relayout() {
                    eprintln!("Dock layout: {error}");
                }
                if message == WM_DISPLAYCHANGE {
                    app.update_fullscreen();
                    app.show_dock();
                }
                app.schedule_refresh();
            }
            WM_QUERYENDSESSION => return LRESULT(1),
            WM_ENDSESSION if wparam.0 != 0 => {
                if app.recent_unsaved.replace(false) {
                    app.save();
                }
                crate::taskbar::restore(&Settings::path().unwrap_or_default());
                unsafe { PostQuitMessage(0) };
            }
            WM_CLOSE => unsafe {
                PostQuitMessage(0);
            },
            ASYNC => app.events(),
            RENDER => {
                app.render_pending.set(false);
                app.animate();
            }
            studio::COMMAND => app.studio_command(wparam.0),
            studio::DRAG => app.studio_drag(wparam.0 != 0),
            studio::DROP => {
                app.set_insertion_marker(None);
                if let Some(widget) = Widget::ALL.get(wparam.0)
                    && let Some((target_hwnd, insertion)) = app.dock_insertion_at(cursor())
                {
                    app.active_dock.set(target_hwnd);
                    app.pin_at(widget.item(), insertion);
                }
            }
            TRAY => match lparam.0 as u32 {
                WM_LBUTTONUP => {
                    app.active_dock.set(app.dock_at_point(cursor()).hwnd);
                    app.open_panel(false);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    app.active_dock.set(app.dock_at_point(cursor()).hwnd);
                    app.show_menu(cursor());
                }
                _ => {}
            },
            DISPLAY_LAYOUT => app.rebuild_dock(),
            msg if msg == app.taskbar_created => {
                app.add_tray();
                app.sync_taskbar();
                let _ = app.relayout();
                app.schedule_refresh();
            }
            _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

unsafe extern "system" fn studio_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(app) = state()
        && let Some(result) = app.studio.message(message, wparam, lparam, app.dock)
    {
        return result;
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

unsafe extern "system" fn media_panel_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        let panel = &app.media_panel;
        match msg {
            WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => {
                panel.hide();
                app.sync_media_active();
            }
            WM_CLOSE => {
                panel.hide();
                app.sync_media_active();
            }
            WM_TIMER if wp.0 == crate::media_panel::GLASS_TIMER => {
                crate::perf::record_timer(crate::perf::TimerKind::MediaPanelGlass);
                panel.refresh_glass();
            }
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
                panel.hover(Some(point(lp)));
            }
            WM_MOUSELEAVE => panel.hover(None),
            WM_TIMER if wp.0 == crate::media_panel::PROGRESS_TIMER => panel.tick(),
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(hwnd);
                }
                panel.press(point(lp));
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(action) = panel.release(point(lp)) {
                    app.media_action(action);
                }
            }
            WM_KEYDOWN => match wp.0 as u16 {
                key if key == VK_ESCAPE.0 => {
                    panel.hide();
                    app.sync_media_active();
                }
                key if key == VK_LEFT.0 || key == VK_UP.0 => panel.keyboard(-1),
                key if key == VK_TAB.0 => {
                    panel.keyboard(if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 {
                        -1
                    } else {
                        1
                    })
                }
                key if key == VK_RIGHT.0 || key == VK_DOWN.0 => panel.keyboard(1),
                key if key == VK_RETURN.0 || key == VK_SPACE.0 => {
                    if let Some(action) = panel.activate_focused() {
                        app.media_action(action);
                    }
                }
                _ => {}
            },
            WM_PAINT => panel.paint(),
            WM_ERASEBKGND => return LRESULT(1),
            _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn run_power(power: launcher::Power) -> std::result::Result<(), String> {
    use launcher::Power;
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Power::SetSuspendState;
    use windows::Win32::System::Shutdown::LockWorkStation;
    let shutdown = |arguments: &[&str]| {
        let folder = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        std::process::Command::new(std::path::Path::new(&folder).join("System32\\shutdown.exe"))
            .args(arguments)
            // No console window flashes up.
            .creation_flags(0x0800_0000)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    match power {
        Power::Lock => unsafe { LockWorkStation() }.map_err(|error| error.to_string()),
        Power::Sleep => {
            if unsafe { SetSuspendState(false, false, false) } {
                Ok(())
            } else {
                Err("Windows did not let the PC sleep.".to_owned())
            }
        }
        Power::SignOut => shutdown(&["/l"]),
        Power::Restart => shutdown(&["/r", "/t", "0"]),
        Power::Shutdown => shutdown(&["/s", "/t", "0"]),
    }
}

unsafe extern "system" fn launcher_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(app) = state() {
        let panel = &app.launcher;
        match msg {
            launcher::ICONS => panel.take_icons(),
            WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => panel.hide(),
            WM_CLOSE => panel.hide(),
            WM_TIMER if wp.0 == launcher::GLASS_TIMER => panel.refresh_glass(),
            WM_TIMER if wp.0 == launcher::ANIMATE_TIMER => panel.animation_frame(),
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
                panel.hover(Some(point(lp)));
            }
            WM_MOUSELEAVE => panel.hover(None),
            WM_LBUTTONDOWN => panel.press(point(lp)),
            WM_LBUTTONUP => {
                if let Some(command) = panel.release(point(lp)) {
                    app.launcher_command(command);
                }
            }
            WM_RBUTTONUP => {
                if let Some(command) = panel.pin(point(lp)) {
                    app.launcher_command(command);
                }
            }
            WM_MOUSEWHEEL => panel.wheel((wp.0 >> 16) as u16 as i16),
            WM_CHAR => panel.character(wp.0 as u16),
            WM_KEYDOWN => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                if let Some(command) = panel.key(wp.0 as u16, shift) {
                    app.launcher_command(command);
                }
            }
            WM_PAINT => panel.paint(),
            WM_ERASEBKGND => return LRESULT(1),
            _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
}

unsafe extern "system" fn quick_panel_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        let panel = &app.quick_panel;
        match msg {
            quick_panel::NEWS => app.quick_news(),
            WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => panel.hide(),
            WM_CLOSE => panel.hide(),
            WM_TIMER if wp.0 == quick_panel::GLASS_TIMER => panel.refresh_glass(),
            WM_TIMER if wp.0 == quick_panel::ANIMATE_TIMER => panel.animation_frame(),
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
                panel.hover(Some(point(lp)));
            }
            WM_MOUSELEAVE => panel.hover(None),
            WM_LBUTTONDOWN => {
                if panel.press(point(lp)) {
                    unsafe {
                        SetCapture(hwnd);
                    }
                }
            }
            WM_LBUTTONUP => {
                let command = panel.release(point(lp));
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(command) = command {
                    app.quick_command(command);
                }
            }
            WM_CAPTURECHANGED => panel.cancel_drag(),
            WM_MOUSEWHEEL => panel.wheel((wp.0 >> 16) as u16 as i16),
            WM_KEYDOWN => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                if let Some(command) = panel.key(wp.0 as u16, shift) {
                    app.quick_command(command);
                }
            }
            WM_CHAR => panel.character(wp.0 as u16),
            WM_PAINT => panel.paint(),
            WM_ERASEBKGND => return LRESULT(1),
            _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

unsafe extern "system" fn tray_flyout_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        match message {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let mut screen = point(lparam);
                unsafe {
                    let _ = ClientToScreen(hwnd, &mut screen);
                    let track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let mut track = track;
                    let _ = TrackMouseEvent(&mut track);
                }
                app.tray_flyout.hover(Some(screen));
            }
            WM_MOUSELEAVE => app.tray_flyout.hover(None),
            WM_LBUTTONUP => {
                if let Some(index) = app.tray_flyout.app_at(cursor()) {
                    app.activate_tray_entry(index, false);
                } else {
                    app.tray_flyout.hide();
                }
            }
            WM_RBUTTONUP => {
                if let Some(index) = app.tray_flyout.app_at(cursor()) {
                    app.activate_tray_entry(index, true);
                }
            }
            WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => app.tray_flyout.hide(),
            WM_CLOSE => app.tray_flyout.hide(),
            WM_PAINT => app.tray_flyout.paint(),
            WM_ERASEBKGND => return LRESULT(1),
            _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

unsafe extern "system" fn wallpaper_browser_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        match message {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => app.wallpaper_browser.paint(),
            WM_CLOSE => app.wallpaper_browser.hide(),
            WM_CTLCOLOREDIT => {
                return app.wallpaper_browser.ctl_color_edit(HDC(wp.0 as *mut _));
            }
            WM_COMMAND => {
                let id = wp.0 & 0xffff;
                let code = ((wp.0 >> 16) & 0xffff) as u32;
                if id == wallpaper_browser::EDIT_ID
                    && code == EN_CHANGE
                    && app.wallpaper_browser.read_edit_query()
                {
                    app.wallpaper_browser.schedule_debounce();
                }
            }
            WM_TIMER if wp.0 == wallpaper_browser::GLASS_TIMER => {
                crate::perf::record_timer(crate::perf::TimerKind::WallpaperBrowser);
                app.wallpaper_browser.refresh_glass();
            }
            WM_TIMER if wp.0 == wallpaper_browser::DEBOUNCE_TIMER => {
                crate::perf::record_timer(crate::perf::TimerKind::WallpaperBrowser);
                app.wallpaper_browser.cancel_debounce();
                app.trigger_pixabay_search();
            }
            WM_KEYDOWN => match wp.0 as u16 {
                key if key == VK_ESCAPE.0 => app.wallpaper_browser.hide(),
                key if key == VK_RETURN.0 => {
                    app.wallpaper_browser.read_edit_query();
                    app.wallpaper_browser.cancel_debounce();
                    app.trigger_pixabay_search();
                }
                _ => return unsafe { DefWindowProcW(hwnd, message, wp, lp) },
            },
            WM_LBUTTONDOWN => {
                let client = point(lp);
                let mut screen = client;
                unsafe {
                    let _ = ClientToScreen(hwnd, &mut screen);
                }
                if app.wallpaper_browser.begin_drag(client, screen) {
                    unsafe {
                        SetCapture(hwnd);
                    }
                }
            }
            WM_MOUSEMOVE => {
                let mut screen = point(lp);
                unsafe {
                    let _ = ClientToScreen(hwnd, &mut screen);
                }
                app.wallpaper_browser.drag_move(screen);
            }
            WM_LBUTTONUP => {
                let was_dragging = app.wallpaper_browser.end_drag();
                if was_dragging {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                } else {
                    let action = app.wallpaper_browser.click(point(lp));
                    app.handle_wallpaper_browser_action(action);
                }
            }
            WM_CAPTURECHANGED => app.wallpaper_browser.cancel_drag(),
            WM_RBUTTONUP => {
                let client = point(lp);
                let mut screen = client;
                unsafe {
                    let _ = ClientToScreen(hwnd, &mut screen);
                }
                let action = app.wallpaper_browser.right_click(client, screen);
                app.handle_wallpaper_browser_action(action);
            }
            _ => return unsafe { DefWindowProcW(hwnd, message, wp, lp) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

unsafe extern "system" fn resource_monitor_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        let monitor = &app.resource_monitor;
        match message {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => monitor.paint(),
            WM_CLOSE => monitor.hide(),
            WM_TIMER if wp.0 == resource_monitor::GLASS_TIMER => {
                crate::perf::record_timer(crate::perf::TimerKind::ResourceMonitor);
                monitor.refresh_glass();
            }
            WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => monitor.hide(),
            WM_LBUTTONUP => match monitor.click(point(lp)) {
                resource_monitor::Action::Close => monitor.hide(),
                resource_monitor::Action::TaskManager => {
                    monitor.hide();
                    app.launch(apps::action("Task Manager", "taskmgr.exe"));
                }
                resource_monitor::Action::None => {}
            },
            WM_MOUSEWHEEL => monitor.scroll((wp.0 >> 16) as u16 as i16),
            WM_KEYDOWN => match wp.0 as u16 {
                key if key == VK_ESCAPE.0 => monitor.hide(),
                key if key == VK_LEFT.0 => monitor.cycle(true),
                key if key == VK_RIGHT.0 => monitor.cycle(false),
                key if key == VK_PRIOR.0 => monitor.scroll(1),
                key if key == VK_NEXT.0 => monitor.scroll(-1),
                key if key == VK_TAB.0 => {
                    monitor.cycle(unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 })
                }
                _ => return unsafe { DefWindowProcW(hwnd, message, wp, lp) },
            },
            _ => return unsafe { DefWindowProcW(hwnd, message, wp, lp) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

unsafe extern "system" fn calendar_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        match message {
            WM_DRAWITEM if lp.0 != 0 => {
                let item = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
                if app.calendar.draw_kind(item) {
                    return LRESULT(1);
                }
            }
            WM_CTLCOLOREDIT => {
                let brush = app.calendar.edit_colors(HDC(wp.0 as *mut _));
                return LRESULT(brush.0 as isize);
            }
            WM_NCHITTEST => {
                let mut screen = POINT {
                    x: lp.0 as u16 as i16 as i32,
                    y: (lp.0 >> 16) as u16 as i16 as i32,
                };
                if unsafe { ScreenToClient(hwnd, &mut screen) }.as_bool() {
                    let screen = app.calendar.logical_point(screen);
                    if (0..66).contains(&screen.y)
                        && (screen.y < 6 || screen.y >= 60 || screen.x < 6 || screen.x >= 1074)
                    {
                        return unsafe { DefWindowProcW(hwnd, message, wp, lp) };
                    }
                    if (0..66).contains(&screen.y) {
                        return LRESULT(if (976..=1058).contains(&screen.x) {
                            HTCLIENT as isize
                        } else {
                            HTCAPTION as isize
                        });
                    }
                }
                return unsafe { DefWindowProcW(hwnd, message, wp, lp) };
            }
            WM_CLOSE => app.calendar.hide(),
            WM_ENTERSIZEMOVE => app.calendar.begin_drag(),
            WM_MOVE => app.calendar.on_move(),
            WM_EXITSIZEMOVE => app.calendar.end_drag(),
            WM_TIMER if wp.0 == agenda::GLASS_TIMER => {
                crate::perf::record_timer(crate::perf::TimerKind::AgendaGlass);
                app.calendar.on_glass_timer();
            }
            WM_PAINT => app.calendar.paint(),
            WM_ERASEBKGND => return LRESULT(1),
            WM_LBUTTONUP => {
                if let Some(command) = app.calendar.click(point(lp)) {
                    if command == 0 {
                        app.redraw_calendar();
                    } else {
                        app.calendar_command(command);
                    }
                }
            }
            WM_MOUSEWHEEL => app.calendar.scroll_entries((wp.0 >> 16) as i16),
            WM_COMMAND => app.calendar_command(wp.0 & 0xffff),
            _ => return unsafe { DefWindowProcW(hwnd, message, wp, lp) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

unsafe extern "system" fn panel_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(app) = state() {
        match message {
            WM_CLOSE => app.dismiss_panel(true, true),
            WM_LBUTTONUP if app.panel.button_at(point(lparam)).is_some() => {
                if let Some(index) = app.panel.button_at(point(lparam)) {
                    app.browse(index);
                }
            }
            WM_LBUTTONDOWN if app.panel.drag_header(point(lparam)) => unsafe {
                app.panel.begin_drag(cursor());
                SetCapture(hwnd);
            },
            WM_MOUSEMOVE => app.panel.drag_to(cursor()),
            WM_TIMER if wparam.0 == crate::panel::DRAG_FRAME => {
                crate::perf::record_timer(crate::perf::TimerKind::PanelGlass);
                app.panel.draw_drag_frame();
            }
            WM_LBUTTONUP => unsafe {
                app.panel.drag_to(cursor());
                app.finish_panel_drag();
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            },
            WM_CAPTURECHANGED => app.finish_panel_drag(),
            WM_SETCURSOR if lparam.0 as u16 == HTCLIENT as u16 => unsafe {
                let mut pointer = cursor();
                if ScreenToClient(hwnd, &mut pointer).as_bool()
                    && app.panel.drag_header(pointer)
                    && let Ok(caret) = LoadCursorW(None, IDC_SIZEALL)
                {
                    SetCursor(Some(caret));
                    return LRESULT(1);
                }
                return DefWindowProcW(hwnd, message, wparam, lparam);
            },
            WM_ACTIVATE
                if wparam.0 & 0xffff == WA_INACTIVE as usize && !app.panel.menu_open.get() =>
            {
                app.dismiss_panel(false, true)
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xffff;
                let reason = (wparam.0 >> 16) as u32;
                if id == QUERY && reason == EN_CHANGE {
                    unsafe {
                        // Over glass the edit draws no background of its own.
                        let _ = InvalidateRect(Some(app.panel.edit), None, true);
                        let _ = PostMessageW(Some(hwnd), UPDATE_ROWS, WPARAM(0), LPARAM(0));
                    }
                } else if id == RESULTS && reason == LBN_DBLCLK {
                    app.open_selection();
                }
            }
            UPDATE_ROWS => app.finish_search(),
            crate::panel::ICONS => app.panel.take_icons(),
            WM_CONTEXTMENU => {
                if lparam.0 != -1 {
                    app.panel.select_at(point(lparam));
                }
                app.result_menu(if lparam.0 == -1 {
                    cursor()
                } else {
                    point(lparam)
                });
            }
            WM_PAINT => app.panel.paint(),
            WM_PRINTCLIENT => app.panel.paint_for_capture(HDC(wparam.0 as *mut _)),
            WM_ERASEBKGND => return LRESULT(1),
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                return LRESULT(
                    app.panel
                        .control_color(HDC(wparam.0 as *mut _), message == WM_CTLCOLOREDIT),
                );
            }
            WM_DRAWITEM if wparam.0 == RESULTS => {
                unsafe {
                    let _ = InvalidateRect(Some(app.panel.list), None, false);
                }
                return LRESULT(1);
            }
            _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

unsafe extern "system" fn panel_keys(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if let Some(app) = state() {
        let key = wparam.0 as u16;
        if hwnd == app.panel.list {
            match message {
                WM_PAINT => {
                    app.panel.paint_results();
                    return LRESULT(0);
                }
                WM_PRINTCLIENT => {
                    app.panel.paint_results_contents(HDC(wparam.0 as *mut _));
                    return LRESULT(0);
                }
                WM_ERASEBKGND => return LRESULT(1),
                WM_LBUTTONDOWN => {
                    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
                    if let Some(selected) = app.panel.selected()
                        && (!selected.is_action() || Widget::of(&selected).is_some())
                    {
                        app.picker_drag.replace(Some((cursor(), selected)));
                    }
                    return result;
                }
                WM_MOUSEMOVE if wparam.0 & 1 != 0 => {
                    if let Some((start, _)) = app.picker_drag.borrow().as_ref() {
                        let insertion = app.picker_insert(cursor(), *start);
                        app.set_insertion_marker(insertion);
                    }
                }
                WM_LBUTTONUP => {
                    let drag = app.picker_drag.borrow_mut().take();
                    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
                    if let Some((start, item)) = drag {
                        app.finish_picker_drop(start, item, cursor());
                    }
                    return result;
                }
                WM_CAPTURECHANGED => {
                    app.picker_drag.borrow_mut().take();
                    app.set_insertion_marker(None);
                }
                _ => {}
            }
        }
        if message == WM_KEYDOWN {
            match key {
                x if x == VK_ESCAPE.0 => app.dismiss_panel(true, true),
                x if x == VK_RETURN.0 => app.open_selection(),
                x if x == VK_UP.0 => app.panel.navigate(-1),
                x if x == VK_DOWN.0 => app.panel.navigate(1),
                x if (u16::from(b'1')..=u16::from(b'4')).contains(&x)
                    && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 =>
                {
                    app.browse(usize::from(x - u16::from(b'1')));
                }
                x if x == VK_TAB.0 && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 => {
                    app.toggle_window_switcher();
                    unsafe {
                        let _ = SetFocus(Some(app.panel.edit));
                    }
                }
                x if x == VK_TAB.0 => unsafe {
                    let _ = SetFocus(Some(if hwnd == app.panel.edit {
                        app.panel.list
                    } else {
                        app.panel.edit
                    }));
                },
                x if x == u16::from(b'P') && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 => {
                    app.pin_selected()
                }
                x if x == VK_A.0 && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 => unsafe {
                    let _ = SetFocus(Some(app.panel.edit));
                    SendMessageW(app.panel.edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                },
                _ => return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
            }
            return LRESULT(0);
        }
        if message == WM_CHAR && matches!(key, 1 | 9 | 13 | 27 | 16) {
            return LRESULT(0);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
use crate::agenda::{self, Calendar};
use crate::menu;
use crate::status::{self, Battery};
use crate::theme;

/// The app's replacement for the system right-click menu of a text field.
pub(crate) fn edit_menu(edit: HWND, lparam: LPARAM) -> bool {
    let Some(app) = state() else {
        return false;
    };
    let Ok(owner) = (unsafe { GetParent(edit) }) else {
        return false;
    };
    let point = if lparam.0 == -1 {
        let mut bounds = RECT::default();
        unsafe {
            let _ = GetWindowRect(edit, &mut bounds);
        }
        POINT {
            x: bounds.left,
            y: bounds.bottom,
        }
    } else {
        POINT {
            x: lparam.0 as u16 as i16 as i32,
            y: (lparam.0 >> 16) as u16 as i16 as i32,
        }
    };
    unsafe {
        let _ = SetFocus(Some(edit));
    }
    let choice = app.popup(
        owner,
        point,
        &[
            (1, "Undo", false),
            (0, "", false),
            (2, "Cut", false),
            (3, "Copy", false),
            (4, "Paste", false),
            (0, "", false),
            (5, "Select all", false),
        ],
    );
    let (message, wparam, lparam) = match choice {
        1 => (WM_UNDO, WPARAM(0), LPARAM(0)),
        2 => (WM_CUT, WPARAM(0), LPARAM(0)),
        3 => (WM_COPY, WPARAM(0), LPARAM(0)),
        4 => (WM_PASTE, WPARAM(0), LPARAM(0)),
        5 => (EM_SETSEL, WPARAM(0), LPARAM(-1)),
        _ => return true,
    };
    unsafe {
        SendMessageW(edit, message, Some(wparam), Some(lparam));
    }
    true
}

/// Wakes the dock once per screen refresh while something moves. A window timer
/// only ticks every 15.6 ms or so and drifts against the display, which shows
/// as stutter.
struct Pacer {
    wake: std::sync::mpsc::Sender<()>,
    waiting: Cell<bool>,
}

impl Pacer {
    fn new(dock: HWND) -> Self {
        let (wake, woken) = std::sync::mpsc::channel();
        let dock = dock.0 as isize;
        std::thread::spawn(move || {
            // Ends when the sender goes away with the app.
            while woken.recv().is_ok() {
                unsafe {
                    if windows::Win32::Graphics::Dwm::DwmFlush().is_err() {
                        std::thread::sleep(std::time::Duration::from_millis(8));
                    }
                    let dock = HWND(dock as *mut _);
                    let _ = PostMessageW(Some(dock), FRAME, WPARAM(0), LPARAM(0));
                }
            }
        });
        Self {
            wake,
            waiting: Cell::new(false),
        }
    }

    fn next_frame(&self) {
        if !self.waiting.replace(true) {
            let _ = self.wake.send(());
        }
    }

    fn arrived(&self) {
        self.waiting.set(false);
    }
}

#[cfg(test)]
mod dock_visibility_tests {
    use super::*;

    const DISPLAY: RECT = RECT {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    const WORK: RECT = RECT {
        bottom: 1032,
        ..DISPLAY
    };
    const DOCK: RECT = RECT {
        left: -1300,
        top: 960,
        right: -620,
        bottom: 1020,
    };

    #[test]
    fn maximized_and_borderless_windows_hide_the_dock() {
        assert!(window_fills_display(WORK, WORK, DISPLAY, true));
        assert!(window_fills_display(DISPLAY, WORK, DISPLAY, false));
        assert!(!window_fills_display(WORK, WORK, DISPLAY, false));
        assert!(!window_fills_display(
            RECT {
                right: -960,
                ..WORK
            },
            WORK,
            DISPLAY,
            true
        ));
        assert!(!dock_on_monitor(
            DOCK,
            RECT {
                left: 0,
                right: 1920,
                ..DISPLAY
            }
        ));
    }

    #[test]
    fn reveal_stays_open_between_the_display_edge_and_dock() {
        let pointer = |x, y| POINT { x, y };
        assert!(pointer_reveals_dock(
            pointer(-960, 1079),
            DOCK,
            DISPLAY,
            false
        ));
        assert!(!pointer_reveals_dock(
            pointer(-1500, 1079),
            DOCK,
            DISPLAY,
            false
        ));
        assert!(!pointer_reveals_dock(
            pointer(-960, 1050),
            DOCK,
            DISPLAY,
            false
        ));
        assert!(pointer_reveals_dock(
            pointer(-960, 1050),
            DOCK,
            DISPLAY,
            true
        ));
        assert!(pointer_reveals_dock(
            pointer(-960, 975),
            DOCK,
            DISPLAY,
            true
        ));
        assert!(!pointer_reveals_dock(
            pointer(-960, 950),
            DOCK,
            DISPLAY,
            true
        ));
        assert!(!pointer_reveals_dock(
            pointer(-960, 1080),
            DOCK,
            DISPLAY,
            true
        ));
    }

    fn mixed_dpi_monitor_setup() -> [DisplayInfo; 3] {
        [
            DisplayInfo {
                name: r"\\.\DISPLAY3".into(),
                monitor: RECT {
                    left: 0,
                    top: 0,
                    right: 2560,
                    bottom: 1440,
                },
                work: RECT {
                    left: 0,
                    top: 0,
                    right: 2560,
                    bottom: 1392,
                },
                dpi: 144,
                primary: true,
            },
            DisplayInfo {
                name: r"\\.\DISPLAY1".into(),
                monitor: RECT {
                    left: -1630,
                    top: -1440,
                    right: 930,
                    bottom: 0,
                },
                work: RECT {
                    left: -1630,
                    top: -1440,
                    right: 930,
                    bottom: -48,
                },
                dpi: 96,
                primary: false,
            },
            DisplayInfo {
                name: r"\\.\DISPLAY2".into(),
                monitor: RECT {
                    left: 930,
                    top: -1440,
                    right: 3490,
                    bottom: 0,
                },
                work: RECT {
                    left: 930,
                    top: -1440,
                    right: 3490,
                    bottom: 0,
                },
                dpi: 120,
                primary: false,
            },
        ]
    }

    #[test]
    fn all_screens_places_an_independent_dpi_scaled_dock_on_each_monitor() {
        let monitors = mixed_dpi_monitor_setup();
        let fallback = monitors[0].clone();
        let selected = select_dock_displays("all", &monitors, &fallback);
        assert_eq!(selected, monitors);

        let slots = [crate::dock::APP_SLOT_WIDTH; 6];
        let layouts = dock_layouts_for_displays(&selected, 100, None, &slots, [5, 1], false);
        assert_eq!(layouts.len(), 3);

        for (display, (area, layout)) in monitors.iter().zip(&layouts) {
            assert_eq!(*area, display.work);
            let rect = layout_rect(*layout);
            assert!(rect.left >= display.work.left && rect.right <= display.work.right);
            assert!(rect.top >= display.work.top && rect.bottom <= display.work.bottom);
            assert!(dock_on_monitor(rect, display.monitor));
            // Compact pill width rather than spanning the monitor or virtual desktop.
            assert!(layout.width < display.work.right - display.work.left);

            let display_center = (display.work.left + display.work.right) / 2;
            let dock_center = (rect.left + rect.right) / 2;
            assert!((dock_center - display_center).abs() <= 1);

            let expected_scale = display.dpi as f32 / 96.0;
            assert!((layout.scale - expected_scale).abs() < 1e-6);
            assert_eq!(
                rect.bottom,
                display.work.bottom - (15.0 * expected_scale).round() as i32
            );
        }

        // Top monitors get docks in y -1440..0 instead of dead space at y=1440.
        let rect_primary = layout_rect(layouts[0].1);
        let rect_top_left = layout_rect(layouts[1].1);
        let rect_top_right = layout_rect(layouts[2].1);
        assert!(rect_top_left.bottom < 0 && rect_top_left.top > -1440);
        assert!(rect_top_right.bottom < 0 && rect_top_right.top > -1440);
        assert!(rect_primary.top > 0 && rect_primary.bottom < 1392);
        // 150% DPI primary dock is taller in physical pixels than 125% and 100% docks.
        assert!(layouts[0].1.height > layouts[2].1.height);
        assert!(layouts[2].1.height > layouts[1].1.height);
    }

    #[test]
    fn single_screen_modes_select_one_monitor_and_preserve_fallbacks() {
        let monitors = mixed_dpi_monitor_setup();
        let fallback = monitors[0].clone();

        let primary = select_dock_displays("primary", &monitors, &fallback);
        assert_eq!(primary.len(), 1);
        assert_eq!(primary[0].name, r"\\.\DISPLAY3");
        assert_eq!(primary[0].work, monitors[0].work);
        assert_eq!(primary[0].dpi, 144);

        let top_left = select_dock_displays(r"monitor:\\.\DISPLAY1", &monitors, &fallback);
        assert_eq!(top_left.len(), 1);
        assert_eq!(top_left[0].name, r"\\.\DISPLAY1");
        assert_eq!(top_left[0].work, monitors[1].work);
        assert_eq!(top_left[0].dpi, monitors[1].dpi);

        let missing = select_dock_displays(r"monitor:\\.\DISPLAY9", &monitors, &fallback);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].work, fallback.work);

        let empty_all = select_dock_displays("all", &[], &fallback);
        assert_eq!(empty_all, vec![fallback]);

        let single_layouts = dock_layouts_for_displays(
            &primary,
            100,
            None,
            &[crate::dock::APP_SLOT_WIDTH; 4],
            [4, 0],
            false,
        );
        assert_eq!(single_layouts.len(), 1);
        assert_eq!(single_layouts[0].0, primary[0].work);
        assert!(layout_rect(single_layouts[0].1).bottom <= primary[0].work.bottom);
    }

    #[test]
    fn per_monitor_fullscreen_and_edge_reveal_stay_isolated_across_vertical_seams() {
        let monitors = mixed_dpi_monitor_setup();
        let layouts = dock_layouts_for_displays(
            &monitors,
            100,
            None,
            &[crate::dock::APP_SLOT_WIDTH; 6],
            [6, 0],
            false,
        );
        let rects: Vec<_> = layouts
            .iter()
            .map(|(_, layout)| layout_rect(*layout))
            .collect();

        // Maximized window on DISPLAY1 with 8px Win32 invisible frame overhang into DISPLAY2/DISPLAY3.
        let maximized_top_left = RECT {
            left: -1638,
            top: -1448,
            right: 938,
            bottom: -40,
        };
        assert!(!window_covers_dock(
            maximized_top_left,
            true,
            rects[0],
            monitors[0].work,
            monitors[0].monitor
        ));
        assert!(window_covers_dock(
            maximized_top_left,
            true,
            rects[1],
            monitors[1].work,
            monitors[1].monitor
        ));
        assert!(!window_covers_dock(
            maximized_top_left,
            true,
            rects[2],
            monitors[2].work,
            monitors[2].monitor
        ));

        // Pointer at bottom 2px of DISPLAY1 (y = -1) reveals DISPLAY1's dock, not DISPLAY3's.
        let top_left_center_x = (rects[1].left + rects[1].right) / 2;
        let seam_pointer = POINT {
            x: top_left_center_x,
            y: -1,
        };
        assert!(pointer_reveals_dock(
            seam_pointer,
            rects[1],
            monitors[1].monitor,
            false
        ));
        assert!(!pointer_reveals_dock(
            seam_pointer,
            rects[0],
            monitors[1].monitor,
            false
        ));
        // Crossing y = 0 onto DISPLAY3 no longer reveals DISPLAY1's dock.
        assert!(!pointer_reveals_dock(
            POINT { x: 100, y: 2 },
            rects[1],
            monitors[0].monitor,
            true
        ));
    }

    #[test]
    fn device_name_stops_at_first_nul() {
        let mut raw = [0u16; 32];
        for (slot, ch) in raw.iter_mut().zip(r"\\.\DISPLAY2".encode_utf16()) {
            *slot = ch;
        }
        raw[15] = u16::from(b'X');
        assert_eq!(device_name(&raw), r"\\.\DISPLAY2");
    }

    #[test]
    fn widget_tick_timer_stops_when_hidden_and_stays_under_one_hz_when_idle() {
        // Hidden dock -> timer stopped completely.
        assert_eq!(
            widget_tick_delay_ms(WidgetTickInputs {
                any_dock_visible: false,
                visualizing: true,
                clock_with_seconds_pinned: true,
                time_to_minute_ms: 45_000,
                ..Default::default()
            }),
            None
        );

        // Idle dock with no seconds clock, no charging, no media, no timers -> waits until minute boundary.
        assert_eq!(
            widget_tick_delay_ms(WidgetTickInputs {
                any_dock_visible: true,
                time_to_minute_ms: 42_000,
                ..Default::default()
            }),
            Some(42_000)
        );

        // Clock showing seconds ticks at 1 Hz.
        assert_eq!(
            widget_tick_delay_ms(WidgetTickInputs {
                any_dock_visible: true,
                clock_with_seconds_pinned: true,
                time_to_minute_ms: 42_000,
                ..Default::default()
            }),
            Some(1_000)
        );

        // Charging stays at 1 Hz (never 95 ms idle spinning).
        assert_eq!(
            widget_tick_delay_ms(WidgetTickInputs {
                any_dock_visible: true,
                battery_charging: true,
                time_to_minute_ms: 42_000,
                ..Default::default()
            }),
            Some(1_000)
        );

        // Paused media backs off to 2 s; playing with visualizer runs at 33 ms.
        assert_eq!(
            widget_tick_delay_ms(WidgetTickInputs {
                any_dock_visible: true,
                media_pinned: true,
                media_playing: false,
                time_to_minute_ms: 42_000,
                ..Default::default()
            }),
            Some(2_000)
        );
        assert_eq!(
            widget_tick_delay_ms(WidgetTickInputs {
                any_dock_visible: true,
                media_pinned: true,
                media_playing: true,
                visualizing: true,
                time_to_minute_ms: 42_000,
                ..Default::default()
            }),
            Some(33)
        );
    }

    #[test]
    fn overlapping_windows_hide_only_the_dock_the_visible_frame_reaches() {
        let left = RECT {
            left: -1000,
            top: 0,
            right: 0,
            bottom: 800,
        };
        let right = RECT {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 800,
        };
        let dock = RECT {
            left: 0,
            top: 720,
            right: 600,
            bottom: 790,
        };
        let window = RECT {
            left: -600,
            top: 100,
            right: 400,
            bottom: 750,
        };
        assert!(window_reaches_dock(window, None, dock, right));
        assert!(window_reaches_dock(window, Some(right), dock, right));
        assert!(!window_reaches_dock(window, Some(left), dock, right));
        assert!(!window_reaches_dock(
            RECT {
                bottom: dock.top,
                ..window
            },
            None,
            dock,
            right
        ));
    }

    #[test]
    fn auto_hide_and_backdrop_timers_stop_when_idle() {
        assert!(!should_poll_auto_hide(false, true, false));
        assert!(!should_poll_auto_hide(true, true, true));
        assert!(!should_poll_auto_hide(false, false, true));
        assert!(should_poll_auto_hide(false, true, true));

        // Backdrop timer stops once settled behind a window, and stays 1 Hz while panel is open.
        assert_eq!(backdrop_timer_ms(false, false, 0), None);
        assert_eq!(backdrop_timer_ms(false, true, 0), Some(250));
        assert_eq!(
            backdrop_timer_ms(false, true, 3),
            Some(glass::STILL_INTERVAL_MS)
        );
        assert_eq!(backdrop_timer_ms(false, true, 7), None);
        assert_eq!(
            backdrop_timer_ms(true, false, 99),
            Some(glass::STILL_INTERVAL_MS)
        );
    }

    #[test]
    fn local_widget_tick_slows_when_no_live_metrics_or_timers_are_active() {
        assert!(!needs_live_metrics(
            &[Widget::DockWeather, Widget::Clock],
            false,
            false
        ));
        assert!(needs_live_metrics(&[Widget::Cpu], false, false));
        assert!(needs_live_metrics(&[], true, false));
        assert!(needs_live_metrics(&[], false, true));

        assert_eq!(local_tick_interval_ms(false, false), 10_000);
        assert_eq!(local_tick_interval_ms(true, false), 2_000);
        assert_eq!(local_tick_interval_ms(false, true), 2_000);
    }
}
