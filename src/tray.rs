use crate::{
    apps::{self, App},
    dock::{Dib, Layout},
    glass::{self, Material, Sampler},
    theme::{self, Palette},
    wide,
};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io::Cursor;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, POINT, RECT,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSIDFromString, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const WIDTH: i32 = 260;
const HEIGHT: i32 = 172;
const COLUMNS: usize = 5;
const CELL: i32 = 44;
const CELL_PIXELS: usize = (CELL as usize) * (CELL as usize);
const ICON_EDGE: usize = 26;
const GRID_TOP: i32 = 12;
const LOADING_MESSAGE: &str = "Loading tray icons…";
const EMPTY_MESSAGE: &str = "No tray icons found";
const UIA_SCAN_TIMEOUT: Duration = Duration::from_millis(800);

#[derive(Clone)]
pub struct TrayIcon {
    pixels: Vec<u32>,
    name: String,
    pub native: Option<usize>,
    pub app: Option<App>,
}

struct TrayState {
    visible: bool,
    generation: u64,
    icons: Vec<TrayIcon>,
    empty_message: String,
    hover: Option<usize>,
}

impl TrayState {
    fn new() -> Self {
        Self {
            visible: false,
            generation: 0,
            icons: Vec::new(),
            empty_message: LOADING_MESSAGE.into(),
            hover: None,
        }
    }

    fn open(&mut self) -> u64 {
        self.visible = true;
        self.generation = self.generation.wrapping_add(1);
        self.icons.clear();
        self.empty_message = LOADING_MESSAGE.into();
        self.hover = None;
        self.generation
    }

    fn close(&mut self) {
        self.visible = false;
        self.generation = self.generation.wrapping_add(1);
        self.hover = None;
    }

    fn apply_scan(&mut self, generation: u64, icons: Vec<TrayIcon>, message: String) -> bool {
        if !self.visible || generation != self.generation {
            return false;
        }
        self.icons = icons;
        self.empty_message = if self.icons.is_empty() && message.trim().is_empty() {
            EMPTY_MESSAGE.into()
        } else {
            message
        };
        self.hover = self.hover.filter(|&index| index < self.icons.len());
        true
    }
}

pub struct TrayFlyout {
    pub hwnd: HWND,
    origin: Cell<POINT>,
    state: RefCell<TrayState>,
    bitmap: RefCell<Option<Dib>>,
    sampler: RefCell<Sampler>,
    glass: RefCell<Option<Dib>>,
    idle: Cell<crate::perf::BufferIdleTracker>,
}

impl TrayFlyout {
    pub fn new(instance: windows::Win32::Foundation::HINSTANCE, proc: WNDPROC) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftTrayFlyout");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            }) == 0
                && GetLastError() != ERROR_CLASS_ALREADY_EXISTS
            {
                return Err(windows::core::Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class,
                w!("GlassDrift tray icons"),
                WS_POPUP,
                0,
                0,
                WIDTH,
                HEIGHT,
                None,
                None,
                Some(instance),
                None,
            )?;
            let region = CreateRoundRectRgn(0, 0, WIDTH, HEIGHT, 24, 24);
            if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            let corner = windows::Win32::Graphics::Dwm::DWMWCP_ROUND;
            let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                hwnd,
                windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corner as *const windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE)
                    .cast(),
                4,
            );
            Ok(Self {
                hwnd,
                origin: Cell::new(POINT::default()),
                state: RefCell::new(TrayState::new()),
                bitmap: RefCell::new(None),
                sampler: RefCell::new(Sampler::new()),
                glass: RefCell::new(None),
                idle: Cell::new(crate::perf::BufferIdleTracker::new()),
            })
        }
    }

    pub fn position(layout: Layout, work: RECT) -> POINT {
        let x = layout.origin.x + (layout.center(crate::dock::Item::Hidden) * layout.scale) as i32;
        POINT {
            x: (x - WIDTH / 2).clamp(work.left, (work.right - WIDTH).max(work.left)),
            y: (layout.origin.y - HEIGHT - 8).clamp(work.top, (work.bottom - HEIGHT).max(work.top)),
        }
    }

    /// Shows the flyout in the loading state and returns the scan generation token.
    /// Drops all `RefCell` borrows before calling Win32 windowing APIs.
    pub fn show(&self, position: POINT, monitor: RECT, material: Material) -> u64 {
        {
            let mut tracker = self.idle.get();
            tracker.mark_shown();
            self.idle.set(tracker);
        }
        self.origin.set(position);
        let generation = self.state.borrow_mut().open();
        self.render_glass(monitor, material);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                position.x,
                position.y,
                WIDTH,
                HEIGHT,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.invalidate();
        generation
    }

    pub fn apply_scan(&self, generation: u64, icons: Vec<TrayIcon>, empty_message: String) -> bool {
        let applied = self
            .state
            .borrow_mut()
            .apply_scan(generation, icons, empty_message);
        if applied {
            self.invalidate();
        }
        applied
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn hide(&self) {
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.close();
        }
        {
            let mut tracker = self.idle.get();
            tracker.mark_hidden(std::time::Instant::now());
            self.idle.set(tracker);
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn trim_if_hidden(&self, now: std::time::Instant) -> bool {
        if self.visible() {
            return false;
        }
        let mut tracker = self.idle.get();
        if !tracker.should_release(now) {
            return false;
        }
        let bmp = self
            .bitmap
            .try_borrow_mut()
            .is_ok_and(|mut slot| slot.take().is_some());
        let glass = self
            .glass
            .try_borrow_mut()
            .is_ok_and(|mut slot| slot.take().is_some());
        let sampler = self
            .sampler
            .try_borrow_mut()
            .is_ok_and(|mut s| s.release_buffers());
        tracker.mark_released();
        self.idle.set(tracker);
        bmp || glass || sampler
    }

    pub fn app_at(&self, point: POINT) -> Option<usize> {
        let origin = self.origin.get();
        let x = point.x - origin.x - (WIDTH - COLUMNS as i32 * CELL) / 2;
        let y = point.y - origin.y - GRID_TOP;
        if x < 0 || y < 0 {
            return None;
        }
        let col = (x / CELL) as usize;
        let row = (y / CELL) as usize;
        let count = self.state.try_borrow().ok()?.icons.len();
        (col < COLUMNS && row < 3)
            .then_some(row * COLUMNS + col)
            .filter(|&index| index < count)
    }

    pub fn hover(&self, point: Option<POINT>) {
        let index = point.and_then(|point| self.app_at(point));
        let changed = self.state.try_borrow_mut().is_ok_and(|mut state| {
            let previous = state.hover;
            state.hover = index;
            previous != index
        });
        if changed {
            self.invalidate();
        }
    }

    pub fn entry(&self, index: usize) -> Option<TrayIcon> {
        self.state.try_borrow().ok()?.icons.get(index).cloned()
    }

    pub fn invoke_native(icon: &TrayIcon) -> bool {
        let Some(index) = icon.native else {
            return false;
        };
        let Some(hwnd) = visible_overflow() else {
            return false;
        };
        let raw_hwnd = hwnd.0 as isize;
        let name = icon.name.clone();
        run_mta_with_timeout(UIA_SCAN_TIMEOUT, move || {
            invoke_tray_button(HWND(raw_hwnd as *mut _), index, &name)
        })
        .unwrap_or(false)
    }

    pub fn scan(hidden: Vec<App>) -> (Vec<TrayIcon>, String) {
        let snapshots = tray_snapshots();
        let running = running_images();
        let mut seen = HashSet::new();
        let mut icons = Vec::new();
        if let Some(hwnd) = visible_overflow() {
            let raw_hwnd = hwnd.0 as isize;
            if let Some(buttons) = run_mta_with_timeout(UIA_SCAN_TIMEOUT, move || {
                automation_button_names(HWND(raw_hwnd as *mut _))
            })
            .flatten()
            {
                for (index, name) in buttons.into_iter().enumerate() {
                    if name.is_empty() || name.eq_ignore_ascii_case("GlassDrift") {
                        continue;
                    }
                    let snapshot = snapshot_for(&snapshots, &name);
                    let app = snapshot.and_then(|item| item.running_app(&running));
                    if let Some(app) = &app {
                        seen.insert(app.key());
                    }
                    let pixels = snapshot
                        .and_then(|item| decode_png(&item.png))
                        .or_else(|| {
                            app.as_ref()
                                .and_then(|app| crate::icons::load(app, ICON_EDGE as i32, None))
                                .and_then(|icon| {
                                    center_icon_pixels(&icon.pixels, icon.width, icon.height)
                                })
                        })
                        .unwrap_or_else(|| fallback_pixels(&name));
                    icons.push(TrayIcon {
                        name,
                        pixels,
                        native: Some(index),
                        app,
                    });
                }
            }
        }
        for app in hidden {
            if !seen.insert(app.key()) {
                continue;
            }
            let name = app.name.clone();
            let pixels = crate::icons::load(&app, ICON_EDGE as i32, None)
                .and_then(|icon| center_icon_pixels(&icon.pixels, icon.width, icon.height))
                .unwrap_or_else(|| fallback_pixels(&name));
            icons.push(TrayIcon {
                pixels,
                native: None,
                name,
                app: Some(app),
            });
        }
        for item in snapshots.iter().filter(|item| !item.promoted) {
            let Some(app) = item.running_app(&running) else {
                continue;
            };
            if !seen.insert(app.key()) {
                continue;
            }
            let name = app.name.clone();
            let pixels = decode_png(&item.png)
                .or_else(|| {
                    crate::icons::load(&app, ICON_EDGE as i32, None)
                        .and_then(|icon| center_icon_pixels(&icon.pixels, icon.width, icon.height))
                })
                .unwrap_or_else(|| fallback_pixels(&name));
            icons.push(TrayIcon {
                pixels,
                native: None,
                name,
                app: Some(app),
            });
        }
        icons.truncate(3 * COLUMNS);
        let message = if icons.is_empty() {
            EMPTY_MESSAGE.into()
        } else {
            String::new()
        };
        (icons, message)
    }

    pub fn paint(&self) {
        // Avoid panicking if a re-entrant WM_PAINT arrives while the back-buffer is borrowed.
        if self.bitmap.try_borrow_mut().is_err() {
            return;
        }
        crate::panel::paint_buffered(self.hwnd, &self.bitmap, |dc| self.paint_contents(dc));
    }

    fn paint_contents(&self, dc: HDC) {
        let panel = RECT {
            left: 1,
            top: 1,
            right: WIDTH - 1,
            bottom: HEIGHT - 1,
        };
        let palette = Palette::current();
        let ink = theme::channels(palette.ink);
        unsafe {
            if let Ok(glass) = self.glass.try_borrow()
                && let Some(glass) = glass.as_ref()
            {
                let _ = BitBlt(dc, 0, 0, WIDTH, HEIGHT, Some(glass.dc), 0, 0, SRCCOPY);
            } else {
                theme::round(dc, panel, 23, palette.background, palette.edge, 1);
            }
            let pen = CreatePen(PS_SOLID, 1, palette.edge);
            let old_pen = SelectObject(dc, pen.into());
            let old_brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
            let _ = RoundRect(dc, panel.left, panel.top, panel.right, panel.bottom, 23, 23);
            SelectObject(dc, old_brush);
            SelectObject(dc, old_pen);
            let _ = DeleteObject(pen.into());
        }
        // Snapshot the state so no RefCell borrow is held across GDI drawing calls.
        let Ok((icons, empty_message, hover)) = self.state.try_borrow().map(|state| {
            (
                state.icons.clone(),
                state.empty_message.clone(),
                state.hover,
            )
        }) else {
            return;
        };
        if icons.is_empty() {
            self.text(dc, &empty_message, 18, 42, 13, ink);
            return;
        }
        let Ok(mut icon_dib) = Dib::new(CELL, CELL) else {
            return;
        };
        for (i, icon) in icons.iter().enumerate() {
            let col = (i % COLUMNS) as i32;
            let row = (i / COLUMNS) as i32;
            let x = (WIDTH - COLUMNS as i32 * CELL) / 2 + col * CELL;
            let y = GRID_TOP + row * CELL;
            // Tray glyphs are usually white, so they keep a dark seat to stay visible.
            let seat = light_glyph(&icon.pixels) && !palette.high;
            let hovered = hover == Some(i);
            if hovered || seat {
                let fill = if seat {
                    theme::rgb(58, 70, 92)
                } else {
                    palette.selection
                };
                theme::round(
                    dc,
                    RECT {
                        left: x + 2,
                        top: y + 2,
                        right: x + CELL - 2,
                        bottom: y + CELL - 2,
                    },
                    12,
                    fill,
                    if hovered { palette.accent } else { fill },
                    if hovered { 2 } else { 1 },
                );
            }
            self.blit(dc, &mut icon_dib, &icon.pixels, x, y);
        }
        let footer = hover.and_then(|index| icons.get(index)).map_or(
            if icons.iter().any(|icon| icon.native.is_some()) {
                "Tray and hidden apps"
            } else {
                "App shortcuts"
            },
            |icon| icon.name.as_str(),
        );
        self.text(dc, footer, 18, 147, 12, ink);
    }

    fn blit(&self, dc: HDC, dib: &mut Dib, pixels: &[u32], x: i32, y: i32) {
        let dest = dib.pixels();
        if pixels.len() != dest.len() {
            return;
        }
        dest.copy_from_slice(pixels);
        unsafe {
            let _ = AlphaBlend(
                dc,
                x,
                y,
                CELL,
                CELL,
                dib.dc,
                0,
                0,
                CELL,
                CELL,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    ..Default::default()
                },
            );
        }
    }

    fn text(&self, dc: HDC, value: &str, x: i32, y: i32, size: i32, color: [u8; 3]) {
        let wide = wide(value);
        let length = wide.len().saturating_sub(1);
        unsafe {
            let font = crate::theme::font(-size, 500);
            let old = SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(
                dc,
                COLORREF(
                    u32::from(color[0]) | (u32::from(color[1]) << 8) | (u32::from(color[2]) << 16),
                ),
            );
            let mut bounds = RECT {
                left: x,
                top: y,
                right: x + size * length as i32,
                bottom: y + size * 2,
            };
            crate::theme::draw_text(
                dc,
                &mut wide[..length].to_vec(),
                &mut bounds,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
        }
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn render_glass(&self, monitor: RECT, material: Material) {
        let origin = self.origin.get();
        let surface = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + WIDTH,
            bottom: origin.y + HEIGHT,
        };
        if material.contrast {
            if let Ok(mut glass) = self.glass.try_borrow_mut() {
                *glass = None;
            }
            return;
        }
        let Ok(mut sampler) = self.sampler.try_borrow_mut() else {
            return;
        };
        let _ = sampler.update_region(surface, None, monitor, material.scale);
        let new_glass = sampler.frosted(material.scale).and_then(|frame| {
            let mut dib = Dib::new(WIDTH, HEIGHT).ok()?;
            let bounds = [
                0.0,
                0.0,
                WIDTH as f32 / material.scale,
                HEIGHT as f32 / material.scale,
            ];
            let width = WIDTH as usize;
            for (index, pixel) in dib.pixels().iter_mut().enumerate() {
                let x = (index % width) as f32 / material.scale;
                let y = (index / width) as f32 / material.scale;
                *pixel = glass::packed(material.liquid(&frame, [x, y], bounds, 12.0));
            }
            Some(dib)
        });
        drop(sampler);
        if let Ok(mut glass) = self.glass.try_borrow_mut() {
            *glass = new_glass;
        }
    }
}

struct TraySnapshot {
    tooltip: String,
    executable: String,
    png: Vec<u8>,
    promoted: bool,
}

impl TraySnapshot {
    fn running_app(&self, running: &HashSet<String>) -> Option<App> {
        let path = resolve_executable(&self.executable)?;
        if !running.contains(&path.to_lowercase()) {
            return None;
        }
        let mut app = App::parse_path(&path)?;
        if !self.tooltip.trim().is_empty() {
            app.name = self.tooltip.lines().next()?.trim().to_owned();
        }
        Some(app)
    }
}

fn visible_overflow() -> Option<HWND> {
    [
        w!("TopLevelWindowForOverflowXamlIsland"),
        w!("NotifyIconOverflowWindow"),
    ]
    .into_iter()
    .filter_map(|class| unsafe { FindWindowW(class, PCWSTR::null()).ok() })
    .find(|&hwnd| unsafe { IsWindowVisible(hwnd).as_bool() })
}

fn resolve_executable(raw: &str) -> Option<String> {
    if Path::new(raw).is_absolute() {
        return Some(raw.to_owned());
    }
    let (folder, relative) = raw.split_once('}')?;
    if !folder.starts_with('{') {
        return None;
    }
    let folder = wide(&format!("{folder}}}"));
    unsafe {
        let guid = CLSIDFromString(PCWSTR(folder.as_ptr())).ok()?;
        let location = SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None).ok()?;
        let root = apps::shell_string(location);
        (!root.is_empty()).then(|| {
            Path::new(&root)
                .join(relative.trim_start_matches(['\\', '/']))
                .to_string_lossy()
                .into_owned()
        })
    }
}

fn running_images() -> HashSet<String> {
    let mut images = HashSet::new();
    unsafe {
        let mut own_session = 0;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut own_session).is_err() {
            return images;
        }
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return images;
        };
        let mut process = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut result = Process32FirstW(snapshot, &mut process);
        while result.is_ok() {
            let pid = process.th32ProcessID;
            let mut session = 0;
            if pid != GetCurrentProcessId()
                && ProcessIdToSessionId(pid, &mut session).is_ok()
                && session == own_session
                && let Some(path) = apps::process_identity(pid).1
            {
                images.insert(path.to_lowercase());
            }
            result = Process32NextW(snapshot, &mut process);
        }
        let _ = CloseHandle(snapshot);
    }
    images
}

/// Whether an icon's visible pixels are mostly near-white.
fn light_glyph(pixels: &[u32]) -> bool {
    let (mut light, mut visible) = (0_usize, 0_usize);
    for &pixel in pixels {
        let [blue, green, red, alpha] = pixel.to_le_bytes();
        if alpha > 96 {
            visible += 1;
            // Channels are premultiplied by alpha.
            let lowest = u32::from(red.min(green).min(blue)) * 255 / u32::from(alpha);
            light += usize::from(lowest > 200);
        }
    }
    visible > 0 && light * 3 > visible * 2
}

/// Runs a UI Automation call in a fresh MTA thread (`COINIT_MULTITHREADED`) with a
/// bounded timeout so a hung Explorer XAML overflow window can never stall the flyout.
fn run_mta_with_timeout<T: Send + 'static>(
    timeout: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("glassdrift-tray-uia".into())
        .spawn(move || {
            let entered = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).ok();
            if entered {
                unsafe { CoUninitialize() };
            }
            if let Some(value) = result {
                let _ = tx.send(value);
            }
        })
        .ok()?;
    rx.recv_timeout(timeout).ok()
}

fn automation_button_names(hwnd: HWND) -> Option<Vec<String>> {
    automation_buttons(hwnd).map(|buttons| buttons.into_iter().map(|(name, _)| name).collect())
}

fn automation_buttons(hwnd: HWND) -> Option<Vec<(String, IUIAutomationElement)>> {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = automation.ElementFromHandle(hwnd).ok()?;
        let condition = automation.CreateTrueCondition().ok()?;
        let descendants = root.FindAll(TreeScope_Descendants, &condition).ok()?;
        let count = descendants.Length().ok()?.clamp(0, 512);
        let mut buttons = Vec::new();
        for index in 0..count {
            let Ok(element) = descendants.GetElement(index) else {
                continue;
            };
            if !element
                .CurrentControlType()
                .is_ok_and(|kind| kind == UIA_ButtonControlTypeId)
            {
                continue;
            }
            let name = element
                .CurrentName()
                .map(|name| name.to_string())
                .unwrap_or_default();
            buttons.push((name, element));
        }
        Some(buttons)
    }
}

fn invoke_tray_button(hwnd: HWND, button_index: usize, expected_name: &str) -> bool {
    let Some(buttons) = automation_buttons(hwnd) else {
        return false;
    };
    let Some((name, element)) = buttons.into_iter().nth(button_index) else {
        return false;
    };
    if name != expected_name {
        return false;
    }
    unsafe {
        element
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            .and_then(|pattern| pattern.Invoke())
            .is_ok()
    }
}

fn tray_snapshots() -> Vec<TraySnapshot> {
    let snapshots = unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\NotifyIconSettings"),
            None,
            KEY_READ,
            &mut root,
        )
        .0 != 0
        {
            Vec::new()
        } else {
            let mut result = Vec::new();
            for index in 0..1024u32 {
                let mut name = [0u16; 256];
                let mut length = name.len() as u32;
                if RegEnumKeyExW(
                    root,
                    index,
                    Some(windows::core::PWSTR(name.as_mut_ptr())),
                    &mut length,
                    None,
                    None,
                    None,
                    None,
                )
                .0 != 0
                {
                    break;
                }
                let key = windows::core::PCWSTR(name.as_ptr());
                let tooltip = registry_string(root, key, w!("InitialTooltip")).unwrap_or_default();
                let executable =
                    registry_string(root, key, w!("ExecutablePath")).unwrap_or_default();
                let Some(png) = registry_binary(root, key, w!("IconSnapshot")) else {
                    continue;
                };
                result.push(TraySnapshot {
                    tooltip,
                    executable,
                    png,
                    promoted: registry_promoted(root, key),
                });
            }
            let _ = RegCloseKey(root);
            result
        }
    };
    if !snapshots.is_empty() {
        return snapshots;
    }
    legacy_toolbar_snapshots()
}

/// Windows 10 (and Windows 11 21H2) fallback: reads tray icons from Explorer's
/// `ToolbarWindow32` notification toolbars because `Control Panel\NotifyIconSettings`
/// does not exist prior to Windows 11 22H2.
fn legacy_toolbar_snapshots() -> Vec<TraySnapshot> {
    let mut results = Vec::new();
    if let Some(tray) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok() }
        && let Some(notify) =
            unsafe { FindWindowExW(Some(tray), None, w!("TrayNotifyWnd"), PCWSTR::null()).ok() }
        && let Some(pager) =
            unsafe { FindWindowExW(Some(notify), None, w!("SysPager"), PCWSTR::null()).ok() }
        && let Some(toolbar) =
            unsafe { FindWindowExW(Some(pager), None, w!("ToolbarWindow32"), PCWSTR::null()).ok() }
    {
        read_toolbar_snapshots(toolbar, true, &mut results);
    }
    if let Some(overflow) =
        unsafe { FindWindowW(w!("NotifyIconOverflowWindow"), PCWSTR::null()).ok() }
        && let Some(toolbar) = unsafe {
            FindWindowExW(Some(overflow), None, w!("ToolbarWindow32"), PCWSTR::null()).ok()
        }
    {
        read_toolbar_snapshots(toolbar, false, &mut results);
    }
    results
}

fn read_toolbar_snapshots(toolbar: HWND, promoted: bool, out: &mut Vec<TraySnapshot>) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ};

    const TB_GETBUTTON: u32 = 0x0417;
    const TB_BUTTONCOUNT: u32 = 0x0418;
    const TBSTATE_HIDDEN: u8 = 0x08;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct TbButton64 {
        i_bitmap: i32,
        id_command: i32,
        fs_state: u8,
        fs_style: u8,
        b_reserved: [u8; 6],
        dw_data: usize,
        i_string: isize,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct TrayData64 {
        hwnd: u64,
        u_id: u32,
        u_callback_message: u32,
        reserved: [u32; 2],
        h_icon: u64,
    }

    struct RemoteGuard {
        process: HANDLE,
        address: *mut std::ffi::c_void,
    }
    impl Drop for RemoteGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.address.is_null() {
                    let _ = VirtualFreeEx(self.process, self.address, 0, MEM_RELEASE);
                }
                let _ = CloseHandle(self.process);
            }
        }
    }

    unsafe {
        let count = SendMessageW(toolbar, TB_BUTTONCOUNT, None, None)
            .0
            .clamp(0, 256) as usize;
        if count == 0 {
            return;
        }
        let mut explorer_pid = 0u32;
        GetWindowThreadProcessId(toolbar, Some(&mut explorer_pid));
        if explorer_pid == 0 {
            return;
        }
        let Ok(process) = OpenProcess(PROCESS_VM_OPERATION | PROCESS_VM_READ, false, explorer_pid)
        else {
            return;
        };
        let remote = VirtualAllocEx(
            process,
            None,
            std::mem::size_of::<TbButton64>(),
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if remote.is_null() {
            let _ = CloseHandle(process);
            return;
        }
        let guard = RemoteGuard {
            process,
            address: remote,
        };
        for index in 0..count {
            let ok = SendMessageW(
                toolbar,
                TB_GETBUTTON,
                Some(windows::Win32::Foundation::WPARAM(index)),
                Some(windows::Win32::Foundation::LPARAM(guard.address as isize)),
            )
            .0 != 0;
            if !ok {
                continue;
            }
            let mut button = TbButton64::default();
            let mut read = 0usize;
            if ReadProcessMemory(
                guard.process,
                guard.address,
                (&mut button as *mut TbButton64).cast(),
                std::mem::size_of::<TbButton64>(),
                Some(&mut read),
            )
            .is_err()
                || read < std::mem::size_of::<TbButton64>()
                || (button.fs_state & TBSTATE_HIDDEN) != 0
                || button.dw_data == 0
            {
                continue;
            }
            let mut data = TrayData64::default();
            read = 0;
            if ReadProcessMemory(
                guard.process,
                button.dw_data as *const std::ffi::c_void,
                (&mut data as *mut TrayData64).cast(),
                std::mem::size_of::<TrayData64>(),
                Some(&mut read),
            )
            .is_err()
                || read < std::mem::size_of::<TrayData64>()
                || data.hwnd == 0
            {
                continue;
            }
            let mut owner_pid = 0u32;
            GetWindowThreadProcessId(HWND(data.hwnd as *mut _), Some(&mut owner_pid));
            let Some(executable) = (owner_pid != 0)
                .then(|| apps::process_identity(owner_pid).1)
                .flatten()
            else {
                continue;
            };
            let tooltip = if (button.i_string as usize) > 0x10000 {
                let mut text = [0u16; 256];
                let mut text_read = 0usize;
                if ReadProcessMemory(
                    guard.process,
                    button.i_string as *const std::ffi::c_void,
                    text.as_mut_ptr().cast(),
                    text.len() * 2,
                    Some(&mut text_read),
                )
                .is_ok()
                    && text_read >= 2
                {
                    let units = (text_read / 2).min(text.len());
                    let end = text[..units]
                        .iter()
                        .position(|&ch| ch == 0)
                        .unwrap_or(units);
                    String::from_utf16_lossy(&text[..end])
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            out.push(TraySnapshot {
                tooltip,
                executable,
                png: Vec::new(),
                promoted,
            });
        }
    }
}

unsafe fn registry_promoted(root: HKEY, key: PCWSTR) -> bool {
    let mut value = 0u32;
    let mut bytes = std::mem::size_of_val(&value) as u32;
    let read = unsafe {
        RegGetValueW(
            root,
            key,
            w!("IsPromoted"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut bytes),
        )
    };
    read.0 == 0 && value != 0
}

unsafe fn registry_string(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut size = 0u32;
    if unsafe { RegGetValueW(root, key, name, RRF_RT_REG_SZ, None, None, Some(&mut size)) }.0 != 0
        || size < 2
    {
        return None;
    }
    let mut value = vec![0u16; (size as usize).div_ceil(2)];
    let mut bytes = (value.len() * 2) as u32;
    if unsafe {
        RegGetValueW(
            root,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .0 != 0
    {
        return None;
    }
    Some(String::from_utf16_lossy(
        &value[..value
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(value.len())],
    ))
}

unsafe fn registry_binary(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<Vec<u8>> {
    let mut size = 0u32;
    if unsafe {
        RegGetValueW(
            root,
            key,
            name,
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
    }
    .0 != 0
        || size == 0
        || size > 1_000_000
    {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    if unsafe {
        RegGetValueW(
            root,
            key,
            name,
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .0 != 0
    {
        return None;
    }
    bytes.truncate(size as usize);
    Some(bytes)
}

fn snapshot_for<'a>(snapshots: &'a [TraySnapshot], name: &str) -> Option<&'a TraySnapshot> {
    let wanted = normalize_name(name);
    snapshots
        .iter()
        .filter_map(|item| {
            let tooltip = normalize_name(&item.tooltip);
            let file = item.executable.replace('/', "\\");
            let stem = Path::new(&file)
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or("");
            let stem = normalize_name(stem.strip_suffix(".Root").unwrap_or(stem));
            let score = if !tooltip.is_empty() && tooltip == wanted {
                100
            } else if !stem.is_empty() && stem == wanted {
                90
            } else if !tooltip.is_empty() && wanted.starts_with(&tooltip) {
                75
            } else if !stem.is_empty() && wanted.starts_with(&stem) {
                65
            } else if !stem.is_empty() && stem.starts_with(&wanted) {
                55
            } else if wanted.starts_with("nvidiasettings") && stem.starts_with("nvdisplay") {
                50
            } else {
                return None;
            };
            Some((score, item))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, item)| item)
}

fn normalize_name(name: &str) -> String {
    name.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn decode_png(bytes: &[u8]) -> Option<Vec<u32>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut source = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut source).ok()?;
    let (width, height) = (frame.width as usize, frame.height as usize);
    if width == 0 || height == 0 || width.checked_mul(height)? > 1_000_000 {
        return None;
    }
    let buf_len = frame.buffer_size().min(source.len());
    let mut rgba = Vec::with_capacity(width * height * 4);
    match frame.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(&source[..buf_len]),
        png::ColorType::Rgb => {
            for rgb in source[..buf_len].as_chunks::<3>().0 {
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        png::ColorType::Grayscale => {
            for gray in &source[..buf_len] {
                rgba.extend_from_slice(&[*gray, *gray, *gray, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for gray_alpha in source[..buf_len].as_chunks::<2>().0 {
                rgba.extend_from_slice(&[
                    gray_alpha[0],
                    gray_alpha[0],
                    gray_alpha[0],
                    gray_alpha[1],
                ]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    if rgba.len() < width * height * 4 {
        return None;
    }
    let scale = (ICON_EDGE as f32 / width as f32).min(ICON_EDGE as f32 / height as f32);
    let draw_w = (width as f32 * scale).round().max(1.0) as usize;
    let draw_h = (height as f32 * scale).round().max(1.0) as usize;
    let left = (CELL as usize - draw_w) / 2;
    let top = (CELL as usize - draw_h) / 2;
    let mut pixels = vec![0u32; CELL as usize * CELL as usize];
    for y in 0..draw_h {
        for x in 0..draw_w {
            let sx = ((x as f32 + 0.5) / scale - 0.5).clamp(0.0, width.saturating_sub(1) as f32);
            let sy = ((y as f32 + 0.5) / scale - 0.5).clamp(0.0, height.saturating_sub(1) as f32);
            let x0 = sx.floor() as usize;
            let y0 = sy.floor() as usize;
            let x1 = (x0 + 1).min(width - 1);
            let y1 = (y0 + 1).min(height - 1);
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;
            let samples = [
                (y0 * width + x0) * 4,
                (y0 * width + x1) * 4,
                (y1 * width + x0) * 4,
                (y1 * width + x1) * 4,
            ];
            // Filter premultiplied channels to avoid dark fringes around
            // transparent glyphs, then let AlphaBlend composite the DIB.
            let channel = |sample: usize, component: usize| -> f32 {
                let alpha = f32::from(rgba[sample + 3]) / 255.0;
                f32::from(rgba[sample + component]) * alpha
            };
            let filtered = |component: usize| {
                let top_value = channel(samples[0], component) * (1.0 - fx)
                    + channel(samples[1], component) * fx;
                let bottom_value = channel(samples[2], component) * (1.0 - fx)
                    + channel(samples[3], component) * fx;
                (top_value * (1.0 - fy) + bottom_value * fy).round() as u32
            };
            let alpha = {
                let top_value = f32::from(rgba[samples[0] + 3]) * (1.0 - fx)
                    + f32::from(rgba[samples[1] + 3]) * fx;
                let bottom_value = f32::from(rgba[samples[2] + 3]) * (1.0 - fx)
                    + f32::from(rgba[samples[3] + 3]) * fx;
                (top_value * (1.0 - fy) + bottom_value * fy).round() as u32
            };
            pixels[(top + y) * CELL as usize + left + x] =
                (alpha << 24) | (filtered(0) << 16) | (filtered(1) << 8) | filtered(2);
        }
    }
    Some(pixels)
}

/// Centers a `width x height` icon pixel slice into a `CELL x CELL` premultiplied BGRA
/// canvas so `blit()` always receives an exact `CELL_PIXELS` buffer.
fn center_icon_pixels(pixels: &[u32], width: usize, height: usize) -> Option<Vec<u32>> {
    let cell = CELL as usize;
    if width == 0 || height == 0 || width > cell || height > cell {
        return None;
    }
    if width.checked_mul(height)? != pixels.len() {
        return None;
    }
    let mut canvas = vec![0u32; CELL_PIXELS];
    let left = (cell - width) / 2;
    let top = (cell - height) / 2;
    for y in 0..height {
        let src = &pixels[y * width..(y + 1) * width];
        let dst = &mut canvas[(top + y) * cell + left..(top + y) * cell + left + width];
        dst.copy_from_slice(src);
    }
    Some(canvas)
}

fn fallback_pixels(name: &str) -> Vec<u32> {
    let mut dib = match Dib::new(CELL, CELL) {
        Ok(dib) => dib,
        Err(_) => return vec![0; CELL as usize * CELL as usize],
    };
    unsafe {
        let brush = CreateSolidBrush(COLORREF(0x00d67842));
        let old_brush = SelectObject(dib.dc, brush.into());
        let _ = RoundRect(dib.dc, 6, 6, CELL - 6, CELL - 6, 10, 10);
        SelectObject(dib.dc, old_brush);
        let _ = DeleteObject(brush.into());
        SetBkMode(dib.dc, TRANSPARENT);
        SetTextColor(dib.dc, COLORREF(0x00ffffff));
        let font = crate::theme::font(-17, 600);
        let old = SelectObject(dib.dc, font.into());
        let first = name.chars().next().unwrap_or('?').to_string();
        let text = wide(&first);
        let mut bounds = RECT {
            left: 6,
            top: 7,
            right: CELL - 6,
            bottom: CELL - 6,
        };
        let _ = crate::theme::draw_text(
            dib.dc,
            &mut text.clone(),
            &mut bounds,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(dib.dc, old);
        let _ = DeleteObject(font.into());
    }
    dib.pixels().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_dock_app_is_available_without_opening_explorer_overflow() {
        let _apartment = apps::Apartment::enter().unwrap();
        let path = std::env::current_exe().unwrap();
        let app = App::parse_path(&path.to_string_lossy()).unwrap();
        let (entries, _) = TrayFlyout::scan(vec![app.clone()]);
        let found = entries.iter().find(|icon| {
            icon.native.is_none()
                && icon
                    .app
                    .as_ref()
                    .is_some_and(|item| item.key() == app.key())
        });
        let found = found.expect("hidden dock app should appear in scan");
        assert_eq!(
            found.pixels.len(),
            CELL_PIXELS,
            "every scanned icon must match CELL x CELL so blit never panics"
        );
    }

    fn sample_icon(name: &str) -> TrayIcon {
        TrayIcon {
            pixels: vec![0xff336699; CELL_PIXELS],
            name: name.into(),
            native: None,
            app: None,
        }
    }

    #[test]
    fn stale_generation_is_ignored_and_current_generation_applies() {
        let mut state = TrayState::new();
        let gen1 = state.open();
        assert_eq!(state.empty_message, LOADING_MESSAGE);

        let gen2 = state.open();
        assert_ne!(gen1, gen2);
        assert!(!state.apply_scan(gen1, vec![sample_icon("Stale")], String::new()));
        assert!(state.icons.is_empty());
        assert_eq!(state.empty_message, LOADING_MESSAGE);

        assert!(state.apply_scan(gen2, vec![sample_icon("Current")], String::new()));
        assert_eq!(state.icons.len(), 1);
        assert_eq!(state.icons[0].name, "Current");

        // A late result from an older generation must not overwrite current icons.
        assert!(!state.apply_scan(gen1, Vec::new(), "Stale empty".into()));
        assert_eq!(state.icons.len(), 1);
        assert_eq!(state.icons[0].name, "Current");
    }

    #[test]
    fn hide_then_show_then_late_result_does_not_leave_loading_stuck() {
        let mut state = TrayState::new();
        let gen1 = state.open();
        state.close();
        assert!(!state.apply_scan(gen1, vec![sample_icon("Hidden")], String::new()));

        let gen2 = state.open();
        assert!(!state.apply_scan(gen1, vec![sample_icon("Late")], String::new()));
        assert_eq!(state.empty_message, LOADING_MESSAGE);

        assert!(state.apply_scan(gen2, Vec::new(), String::new()));
        assert!(state.icons.is_empty());
        assert_eq!(state.empty_message, EMPTY_MESSAGE);
    }

    #[test]
    fn empty_scan_shows_clear_message_and_preserves_errors() {
        let mut state = TrayState::new();
        let gen1 = state.open();
        assert!(state.apply_scan(gen1, Vec::new(), String::new()));
        assert_eq!(state.empty_message, EMPTY_MESSAGE);
        assert_ne!(state.empty_message, LOADING_MESSAGE);

        let gen2 = state.open();
        assert!(state.apply_scan(gen2, Vec::new(), "Could not read tray shortcuts".into()));
        assert_eq!(state.empty_message, "Could not read tray shortcuts");
    }

    #[test]
    fn center_icon_pixels_and_decode_png_handle_sizes_and_corrupt_input() {
        let tight = vec![0xff112233u32; ICON_EDGE * ICON_EDGE];
        let centered = center_icon_pixels(&tight, ICON_EDGE, ICON_EDGE).unwrap();
        assert_eq!(centered.len(), CELL_PIXELS);
        assert_eq!(centered[0], 0);
        let center_index = (CELL as usize / 2) * CELL as usize + (CELL as usize / 2);
        assert_eq!(centered[center_index], 0xff112233);

        assert!(center_icon_pixels(&[1, 2, 3], ICON_EDGE, ICON_EDGE).is_none());
        assert!(center_icon_pixels(&[], 0, 0).is_none());
        assert!(decode_png(b"not a png").is_none());
    }

    #[test]
    fn repeated_show_hide_and_scan_updates_do_not_panic() {
        use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};

        unsafe extern "system" fn noop_proc(
            hwnd: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
        ) -> LRESULT {
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }

        let instance = unsafe {
            windows::Win32::System::LibraryLoader::GetModuleHandleW(PCWSTR::null()).unwrap()
        };
        let flyout = TrayFlyout::new(instance.into(), Some(noop_proc)).unwrap();
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let material = Material {
            scale: 1.0,
            contrast: true,
            opacity: 84,
            tint: 65,
        };

        for cycle in 0..4 {
            let gen_a = flyout.show(POINT { x: 100, y: 100 }, monitor, material);
            flyout.hide();
            let gen_b = flyout.show(POINT { x: 120, y: 120 }, monitor, material);
            assert!(!flyout.apply_scan(gen_a, vec![sample_icon("Stale")], String::new()));
            let icons = if cycle % 2 == 0 {
                vec![sample_icon("Discord")]
            } else {
                Vec::new()
            };
            assert!(flyout.apply_scan(gen_b, icons, String::new()));
            flyout.hover(Some(POINT { x: 145, y: 145 }));
            flyout.paint();
            flyout.hover(None);
            flyout.hide();
        }
        unsafe {
            let _ = DestroyWindow(flyout.hwnd);
        }
    }
}
