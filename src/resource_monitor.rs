use crate::dock::Dib;
use crate::local_metrics::ResourceUsage;
use crate::resource_data::{Reading, Sample, Sampler};
use crate::theme::{self, Palette};
use crate::wide;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

const WIDTH: i32 = 560;
const HEIGHT: i32 = 664;
pub const GLASS_TIMER: usize = 1;
const CLOSE: BoxRect = [507, 17, 539, 49];
const TASK_MANAGER: BoxRect = [369, 619, 540, 650];
type BoxRect = [i32; 4];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Cpu,
    Gpu,
    Memory,
    Storage,
    Network,
}
const PAGES: [Page; 6] = [
    Page::Overview,
    Page::Cpu,
    Page::Gpu,
    Page::Memory,
    Page::Storage,
    Page::Network,
];
const LABELS: [&str; 6] = ["Overview", "CPU", "GPU", "Memory", "Storage", "Network"];

pub enum Action {
    None,
    Close,
    TaskManager,
}

pub struct Monitor {
    pub hwnd: HWND,
    scale: Cell<f32>,
    page: Cell<Page>,
    offset: Cell<usize>,
    snapshot: RefCell<Option<Sampler>>,
    resources: Cell<ResourceUsage>,
    system_history: RefCell<VecDeque<Sample>>,
    gpu_history: RefCell<VecDeque<Option<f32>>>,
    buffer: RefCell<Option<Dib>>,
    glass: RefCell<crate::glass::LiveGlass>,
    idle: Cell<crate::perf::BufferIdleTracker>,
}

impl Monitor {
    pub fn new(instance: HINSTANCE, procedure: WNDPROC) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftResourceMonitor");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: procedure,
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class,
                w!("GlassDrift Resource Monitor"),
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
            Ok(Self {
                hwnd,
                scale: Cell::new(1.0),
                page: Cell::new(Page::Overview),
                offset: Cell::new(0),
                snapshot: Default::default(),
                resources: Default::default(),
                system_history: Default::default(),
                gpu_history: Default::default(),
                buffer: Default::default(),
                glass: RefCell::new(crate::glass::LiveGlass::new()),
                idle: Cell::new(crate::perf::BufferIdleTracker::new()),
            })
        }
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn show(&self, anchor: POINT, work: RECT, dpi_scale: f32, resources: ResourceUsage) {
        {
            let mut tracker = self.idle.get();
            tracker.mark_shown();
            self.idle.set(tracker);
        }
        let scale = dpi_scale
            .min((work.right - work.left - 16) as f32 / WIDTH as f32)
            .min((work.bottom - work.top - 16) as f32 / HEIGHT as f32)
            .max(0.25);
        self.scale.set(scale);
        let (width, height) = (
            (WIDTH as f32 * scale).round() as i32,
            (HEIGHT as f32 * scale).round() as i32,
        );
        let x = (anchor.x - width / 2).clamp(work.left, (work.right - width).max(work.left));
        let y = (anchor.y - height - 10).clamp(work.top, (work.bottom - height).max(work.top));
        self.page.set(Page::Overview);
        self.offset.set(0);
        self.resources.set(resources);
        self.snapshot.replace(Some(Sampler::start()));
        let area = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        self.glass.borrow_mut().capture(
            self.hwnd,
            area,
            Palette::current().high,
            scale,
            19.0,
            None,
        );
        unsafe {
            let corner = (38.0 * scale).round() as i32;
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, corner, corner);
            if SetWindowRgn(self.hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                width,
                height,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
            SetTimer(
                Some(self.hwnd),
                GLASS_TIMER,
                crate::glass::STILL_INTERVAL_MS,
                None,
            );
        }
        self.invalidate();
    }

    pub fn hide(&self) {
        self.snapshot.borrow_mut().take();
        self.glass.borrow_mut().end_drag();
        {
            let mut tracker = self.idle.get();
            tracker.mark_hidden(std::time::Instant::now());
            self.idle.set(tracker);
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), GLASS_TIMER);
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
        let buf = self.buffer.borrow_mut().take().is_some();
        let glass = self.glass.borrow_mut().release_buffers(self.hwnd);
        tracker.mark_released();
        self.idle.set(tracker);
        buf || glass
    }

    pub fn refresh_glass(&self) {
        if !self.visible() {
            return;
        }
        let mut area = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut area) }.is_err() {
            return;
        }
        if self.glass.borrow_mut().capture(
            self.hwnd,
            area,
            Palette::current().high,
            self.scale.get(),
            19.0,
            None,
        ) {
            self.invalidate();
        }
    }

    pub fn refresh(&self, usage: ResourceUsage, pinned: bool) {
        let visible = self.visible();
        if !visible && !pinned {
            self.system_history.borrow_mut().clear();
            self.gpu_history.borrow_mut().clear();
            return;
        }
        self.resources.set(usage);
        append(
            &mut self.system_history.borrow_mut(),
            Sample {
                cpu: usage.cpu.map(f32::from),
                ram: usage.memory.map(f32::from),
                ..Default::default()
            },
            450,
        );
        append(
            &mut self.gpu_history.borrow_mut(),
            usage.gpu.map(f32::from),
            54,
        );
        if visible {
            self.invalidate();
        }
    }

    pub fn cycle(&self, reverse: bool) {
        let index = PAGES
            .iter()
            .position(|&page| page == self.page.get())
            .unwrap_or(0);
        let next = if reverse {
            (index + PAGES.len() - 1) % PAGES.len()
        } else {
            (index + 1) % PAGES.len()
        };
        self.change_page(PAGES[next]);
    }

    pub fn scroll(&self, direction: i16) {
        let snapshot = self.snapshot.borrow();
        let Some(sample) = snapshot.as_ref().map(Sampler::reading) else {
            return;
        };
        let count = row_count(self.page.get(), &sample);
        let limit = count.saturating_sub(visible_rows(self.page.get()));
        let offset = self.offset.get();
        self.offset.set(if direction < 0 {
            (offset + 1).min(limit)
        } else {
            offset.saturating_sub(1)
        });
        self.invalidate();
    }

    pub fn click(&self, point: POINT) -> Action {
        let point = [
            (point.x as f32 / self.scale.get()) as i32,
            (point.y as f32 / self.scale.get()) as i32,
        ];
        if within(point, CLOSE) {
            return Action::Close;
        }
        if within(point, TASK_MANAGER) {
            return Action::TaskManager;
        }
        if let Some(page) = PAGES
            .iter()
            .copied()
            .enumerate()
            .find_map(|(i, page)| within(point, tab(i)).then_some(page))
        {
            self.change_page(page);
        } else if self.page.get() == Page::Overview {
            for (bounds, page) in [
                (tile(0, 0), Page::Cpu),
                (tile(1, 0), Page::Gpu),
                (tile(0, 1), Page::Memory),
                (tile(1, 1), Page::Storage),
                (tile(0, 2), Page::Network),
            ] {
                if within(point, bounds) {
                    self.change_page(page);
                    break;
                }
            }
        }
        Action::None
    }

    fn change_page(&self, page: Page) {
        self.page.set(page);
        self.offset.set(0);
        self.invalidate();
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn paint(&self) {
        crate::panel::paint_buffered(self.hwnd, &self.buffer, |dc| {
            let surface = Surface {
                dc,
                scale: self.scale.get(),
            };
            let snapshot = self.snapshot.borrow();
            let data = snapshot.as_ref().map(Sampler::reading).unwrap_or_default();
            self.draw(&surface, &data);
        });
    }

    fn draw(&self, surface: &Surface, data: &Reading) {
        let dc = surface.dc;
        let usage = self.resources.get();
        let page = self.page.get();
        let area = surface.rect([0, 0, WIDTH, HEIGHT]);
        let palette = Palette::current();
        match self.glass.borrow().image() {
            Some(glass) if !palette.high => {
                unsafe {
                    let _ = BitBlt(
                        dc,
                        0,
                        0,
                        area.right,
                        area.bottom,
                        Some(glass.dc),
                        0,
                        0,
                        SRCCOPY,
                    );
                }
                // Small figures need a body of their own: over a page of
                // text the bare glass reads through them.
                let thick = if theme::is_dark() { 0.45 } else { 0.66 };
                theme::veil(dc, area, theme::skin().surface, thick);
            }
            _ => theme::backdrop(dc, area, &palette),
        }
        surface.text(
            "Resource Monitor",
            [20, 14, 345, 51],
            24,
            600,
            ink(),
            DT_LEFT,
        );
        surface.card([451, 30, 458, 37], 7, mint(), mint());
        surface.text("Live", [464, 17, 496, 49], 12, 600, muted(), DT_LEFT);
        surface.card(CLOSE, 32, card(), edge());
        surface.icon("\u{E8BB}", CLOSE, 11, ink());
        for (i, name) in LABELS.iter().enumerate() {
            let bounds = tab(i);
            let active = page == PAGES[i];
            surface.card(
                bounds,
                32,
                if active {
                    Palette::current().selected
                } else {
                    card()
                },
                if active {
                    Palette::current().selected
                } else {
                    edge()
                },
            );
            surface.text(
                name,
                bounds,
                13,
                600,
                if active { rgb(255, 255, 255) } else { muted() },
                DT_CENTER,
            );
        }
        match page {
            Page::Overview => self.overview(surface, data, usage),
            Page::Cpu => self.cpu(surface, data, usage),
            Page::Gpu => self.gpu(surface, data, usage),
            Page::Memory => self.memory(surface, data, usage),
            Page::Storage => self.storage(surface, data),
            Page::Network => self.network(surface, data),
        }
        surface.line([20, 613], [540, 613], edge(), 1);
        let status = if row_count(page, data) > visible_rows(page) {
            "Scroll for more entries"
        } else if data.history.is_empty() {
            "Collecting system data…"
        } else {
            "Refreshes every 2 seconds"
        };
        surface.text(status, [20, 619, 360, 650], 12, 400, muted(), DT_LEFT);
        surface.card(TASK_MANAGER, 28, card(), edge());
        surface.icon("\u{E9D9}", [380, 619, 402, 650], 13, sky());
        surface.text(
            "Open Task Manager",
            [402, 619, 532, 650],
            12,
            600,
            ink(),
            DT_CENTER,
        );
    }

    fn overview(&self, p: &Surface, data: &Reading, usage: ResourceUsage) {
        let current = data.current();
        let drive = data.drives.first();
        let disk = drive.map(|drive| ratio(drive.total - drive.free, drive.total));
        let cpu_sub = data.frequency_mhz.map_or_else(
            || "Processor utilization".into(),
            |mhz| {
                format!(
                    "{:.2} GHz · {} logical processors",
                    f64::from(mhz) / 1000.0,
                    data.logical_processors
                )
            },
        );
        let ram_sub = data.memory.map_or_else(
            || "Physical memory".into(),
            |(total, free)| format!("{} / {}", bytes(total - free.min(total)), bytes(total)),
        );
        let power_title = if data.battery.is_some() {
            "Battery"
        } else {
            "Uptime"
        };
        let power_value = data.battery.map_or_else(
            || {
                if data.history.is_empty() {
                    "—".into()
                } else {
                    uptime(data.uptime_seconds)
                }
            },
            |reading| format!("{}%", reading.percent),
        );
        let power_sub = data.battery.map_or_else(
            || "Since Windows started".into(),
            |reading| {
                let state = if reading.charging {
                    "Charging"
                } else if reading.plugged {
                    "Plugged in"
                } else {
                    "On battery"
                };
                if let Some(seconds) = reading.remaining_seconds.filter(|_| !reading.plugged) {
                    format!("{state} · {} left", uptime(u64::from(seconds)))
                } else {
                    state.into()
                }
            },
        );
        for (bounds, glyph, name, value, note, level, link) in [
            (
                tile(0, 0),
                "\u{E950}",
                "CPU",
                pct(current.cpu.or(usage.cpu.map(f32::from))),
                cpu_sub,
                current.cpu.or(usage.cpu.map(f32::from)),
                true,
            ),
            (
                tile(1, 0),
                "\u{E7F4}",
                "GPU",
                pct(usage.gpu.map(f32::from)),
                "Busiest GPU engine".into(),
                usage.gpu.map(f32::from),
                true,
            ),
            (
                tile(0, 1),
                "\u{E964}",
                "Memory",
                pct(current.ram.or(usage.memory.map(f32::from))),
                ram_sub,
                current.ram.or(usage.memory.map(f32::from)),
                true,
            ),
            (
                tile(1, 1),
                "\u{EDA2}",
                "Storage",
                pct(disk),
                drive.map_or_else(
                    || "Fixed volumes".into(),
                    |drive| format!("{}   {} free", drive.name, bytes(drive.free)),
                ),
                disk,
                true,
            ),
            (
                tile(0, 2),
                "\u{E774}",
                "Network",
                rate(current.download),
                format!("Download · upload {}", rate(current.upload)),
                None,
                true,
            ),
            (
                tile(1, 2),
                if data.battery.is_some() {
                    "\u{E83F}"
                } else {
                    "\u{E823}"
                },
                power_title,
                power_value,
                power_sub,
                data.battery.map(|battery| f32::from(battery.percent)),
                false,
            ),
        ] {
            p.summary(bounds, glyph, name, &value, &note, level, link);
        }
        p.card([20, 447, 540, 604], 25, card(), edge());
        p.text(
            "Utilization history",
            [34, 450, 277, 481],
            15,
            600,
            ink(),
            DT_LEFT,
        );
        p.legend("CPU", 330, 466, sky());
        p.legend("GPU", 397, 466, mint());
        p.legend("RAM", 464, 466, amber());
        let bounds = [36, 491, 525, 587];
        p.grid(bounds);
        let history = self.system_history.borrow();
        p.history(bounds, &history, amber(), |row| row.ram, 100.0);
        p.gpu_line(bounds, &self.gpu_history.borrow(), mint());
        p.history(bounds, &history, sky(), |row| row.cpu, 100.0);
        p.text("100%", [491, 492, 521, 505], 9, 500, muted(), DT_RIGHT);
    }

    fn cpu(&self, p: &Surface, data: &Reading, usage: ResourceUsage) {
        let current = data.current();
        p.card([20, 117, 540, 263], 25, card(), edge());
        p.text(
            "CPU utilization",
            [35, 122, 293, 152],
            16,
            600,
            ink(),
            DT_LEFT,
        );
        p.text(
            &pct(current.cpu.or(usage.cpu.map(f32::from))),
            [404, 120, 522, 157],
            25,
            650,
            sky(),
            DT_RIGHT,
        );
        let bounds = [36, 168, 525, if data.cores.is_empty() { 246 } else { 211 }];
        p.grid(bounds);
        let history = self.system_history.borrow();
        p.history(bounds, &history, sky(), |sample| sample.cpu, 100.0);
        if !data.cores.is_empty() {
            p.text(
                "Logical processors",
                [36, 219, 165, 252],
                11,
                500,
                muted(),
                DT_LEFT,
            );
            p.cores([177, 221, 525, 250], &data.cores);
        }
        p.card([20, 274, 540, 438], 25, card(), edge());
        p.metric([36, 282, 180, 326], "User", &pct(data.cpu_user), ink());
        p.metric([205, 282, 351, 326], "System", &pct(data.cpu_system), ink());
        p.metric([374, 282, 521, 326], "Idle", &pct(data.cpu_idle), ink());
        p.line([36, 328], [525, 328], edge(), 1);
        p.metric(
            [36, 332, 220, 376],
            "Reported clock",
            &data.frequency_mhz.map_or_else(
                || "—".into(),
                |mhz| format!("{:.2} GHz", f64::from(mhz) / 1000.0),
            ),
            ink(),
        );
        p.metric(
            [255, 332, 521, 376],
            "Uptime",
            &uptime(data.uptime_seconds),
            ink(),
        );
        p.line([36, 379], [525, 379], edge(), 1);
        for (i, minutes) in [1, 5, 15].into_iter().enumerate() {
            let x = 36 + i as i32 * 169;
            p.metric(
                [x, 385, x + 150, 430],
                &format!("{minutes} min avg"),
                &pct(crate::resource_data::average_cpu(&history, minutes)),
                ink(),
            );
        }
        p.processes(
            [20, 450, 540, 603],
            "Top processes by CPU",
            &data.cpu_processes[self
                .offset
                .get()
                .min(data.cpu_processes.len().saturating_sub(4))..],
            true,
            4,
        );
    }

    fn gpu(&self, p: &Surface, data: &Reading, usage: ResourceUsage) {
        p.card([20, 117, 540, 351], 25, card(), edge());
        p.text(
            "GPU utilization",
            [35, 123, 254, 157],
            17,
            600,
            ink(),
            DT_LEFT,
        );
        p.text(
            &pct(usage.gpu.map(f32::from)),
            [387, 119, 522, 164],
            29,
            650,
            sky(),
            DT_RIGHT,
        );
        p.text(
            "Busiest engine across adapters",
            [36, 155, 355, 177],
            12,
            400,
            muted(),
            DT_LEFT,
        );
        let bounds = [36, 187, 525, 328];
        p.grid(bounds);
        p.gpu_line(bounds, &self.gpu_history.borrow(), sky());
        p.card([20, 363, 540, 501], 25, card(), edge());
        p.text(
            "Video memory in use",
            [36, 370, 521, 408],
            16,
            600,
            ink(),
            DT_LEFT,
        );
        p.metric(
            [36, 420, 252, 484],
            "Dedicated",
            &data.gpu_dedicated.map_or_else(|| "—".into(), bytes),
            ink(),
        );
        p.metric(
            [290, 420, 521, 484],
            "Shared",
            &data.gpu_shared.map_or_else(|| "—".into(), bytes),
            ink(),
        );
    }

    fn memory(&self, p: &Surface, data: &Reading, usage: ResourceUsage) {
        let current = data.current();
        p.card([20, 117, 540, 300], 25, card(), edge());
        p.text(
            "Physical memory utilization",
            [35, 122, 389, 155],
            17,
            600,
            ink(),
            DT_LEFT,
        );
        p.text(
            &pct(current.ram.or(usage.memory.map(f32::from))),
            [399, 120, 522, 161],
            26,
            650,
            sky(),
            DT_RIGHT,
        );
        let bounds = [36, 172, 525, 279];
        p.grid(bounds);
        p.history(
            bounds,
            &self.system_history.borrow(),
            sky(),
            |sample| sample.ram,
            100.0,
        );
        p.card([20, 312, 540, 427], 25, card(), edge());
        if let Some((total, available)) = data.memory {
            for (i, (label, value)) in [
                ("In use", total.saturating_sub(available)),
                ("Available", available),
                ("Total", total),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 36 + i as i32 * 169;
                p.metric([x, 318, x + 150, 366], label, &bytes(value), ink());
            }
        }
        if let Some((limit, available)) = data.memory_commit {
            p.line([36, 375], [525, 375], edge(), 1);
            p.text(
                &format!(
                    "Committed   {} / {}",
                    bytes(limit.saturating_sub(available)),
                    bytes(limit)
                ),
                [36, 381, 522, 417],
                14,
                500,
                muted(),
                DT_LEFT,
            );
        }
        p.processes(
            [20, 439, 540, 603],
            "Top processes by working set",
            &data.ram_processes[self
                .offset
                .get()
                .min(data.ram_processes.len().saturating_sub(4))..],
            false,
            4,
        );
    }

    fn storage(&self, p: &Surface, data: &Reading) {
        let current = data.current();
        p.card([20, 117, 540, 291], 25, card(), edge());
        p.text(
            "Disk activity",
            [36, 121, 521, 150],
            16,
            600,
            ink(),
            DT_LEFT,
        );
        p.legend(&format!("Read {}", rate(current.disk_read)), 36, 166, sky());
        p.legend(
            &format!("Write {}", rate(current.disk_write)),
            285,
            166,
            amber(),
        );
        let bounds = [36, 187, 525, 270];
        let max = max_rates(
            &data.history,
            |sample| sample.disk_read,
            |sample| sample.disk_write,
        );
        p.grid(bounds);
        p.history(bounds, &data.history, sky(), |sample| sample.disk_read, max);
        p.history(
            bounds,
            &data.history,
            amber(),
            |sample| sample.disk_write,
            max,
        );
        p.text(
            "Fixed volumes",
            [20, 301, 540, 330],
            16,
            600,
            ink(),
            DT_LEFT,
        );
        for (i, drive) in data
            .drives
            .iter()
            .skip(self.offset.get())
            .take(visible_rows(Page::Storage))
            .enumerate()
        {
            let y = 337 + i as i32 * 64;
            p.card([20, y, 540, y + 56], 21, card(), edge());
            p.text(
                &drive.name,
                [35, y + 4, 175, y + 28],
                14,
                600,
                ink(),
                DT_LEFT,
            );
            p.text(
                &format!("{} free of {}", bytes(drive.free), bytes(drive.total)),
                [180, y + 4, 524, y + 28],
                13,
                500,
                muted(),
                DT_RIGHT,
            );
            p.bar(
                [36, y + 37, 525, y + 43],
                Some(ratio(drive.total - drive.free, drive.total)),
                sky(),
            );
        }
        if data.drives.is_empty() {
            p.text(
                "No fixed volumes reported",
                [20, 338, 540, 384],
                13,
                400,
                muted(),
                DT_LEFT,
            );
        }
    }

    fn network(&self, p: &Surface, data: &Reading) {
        let current = data.current();
        p.card([20, 117, 540, 291], 25, card(), edge());
        p.text(
            "Network activity",
            [36, 121, 521, 150],
            16,
            600,
            ink(),
            DT_LEFT,
        );
        p.legend(
            &format!("Download {}", rate(current.download)),
            36,
            166,
            sky(),
        );
        p.legend(
            &format!("Upload {}", rate(current.upload)),
            285,
            166,
            mint(),
        );
        let bounds = [36, 187, 525, 270];
        let max = max_rates(
            &data.history,
            |sample| sample.download,
            |sample| sample.upload,
        );
        p.grid(bounds);
        p.history(bounds, &data.history, sky(), |sample| sample.download, max);
        p.history(bounds, &data.history, mint(), |sample| sample.upload, max);
        p.text(
            "Active physical adapters",
            [20, 301, 540, 330],
            16,
            600,
            ink(),
            DT_LEFT,
        );
        for (i, adapter) in data
            .adapters
            .iter()
            .skip(self.offset.get())
            .take(visible_rows(Page::Network))
            .enumerate()
        {
            let y = 337 + i as i32 * 84;
            p.card([20, y, 540, y + 76], 21, card(), edge());
            p.text(
                &adapter.name,
                [35, y + 4, 359, y + 29],
                15,
                600,
                ink(),
                DT_LEFT,
            );
            if adapter.link > 0 {
                p.text(
                    &format!("{} Mbps link", adapter.link / 1_000_000),
                    [363, y + 4, 525, y + 29],
                    12,
                    500,
                    muted(),
                    DT_RIGHT,
                );
            }
            let ips = adapter
                .ips
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let local = if ips.is_empty() {
                "No local IPv4 address".into()
            } else {
                format!("Local IP   {ips}")
            };
            p.text(&local, [35, y + 28, 524, y + 47], 12, 500, muted(), DT_LEFT);
            p.text(
                &format!(
                    "{} received · {} sent",
                    bytes(adapter.received),
                    bytes(adapter.sent)
                ),
                [35, y + 48, 524, y + 67],
                12,
                500,
                muted(),
                DT_LEFT,
            );
        }
        if data.adapters.is_empty() {
            p.text(
                "No active Ethernet or Wi-Fi adapters reported",
                [20, 338, 540, 384],
                13,
                400,
                muted(),
                DT_LEFT,
            );
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.snapshot.get_mut().take();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

struct Surface {
    dc: HDC,
    scale: f32,
}

impl Surface {
    fn px(&self, value: i32) -> i32 {
        (value as f32 * self.scale).round() as i32
    }
    fn rect(&self, [l, t, r, b]: BoxRect) -> RECT {
        RECT {
            left: self.px(l),
            top: self.px(t),
            right: self.px(r),
            bottom: self.px(b),
        }
    }
    fn card(&self, bounds: BoxRect, corner: i32, fill: COLORREF, edge: COLORREF) {
        let rect = self.rect(bounds);
        if corner == 0 {
            unsafe {
                let brush = CreateSolidBrush(fill);
                FillRect(self.dc, &rect, brush);
                let _ = DeleteObject(brush.into());
            }
            return;
        }
        theme::round(self.dc, rect, self.px(corner), fill, edge, 1);
    }
    fn line(&self, start: [i32; 2], end: [i32; 2], color: COLORREF, width: i32) {
        self.path(&[start, end], color, width);
    }
    fn path(&self, points: &[[i32; 2]], color: COLORREF, width: i32) {
        if points.len() < 2 {
            return;
        }
        let points: Vec<_> = points
            .iter()
            .map(|&[x, y]| POINT {
                x: self.px(x),
                y: self.px(y),
            })
            .collect();
        unsafe {
            let pen = CreatePen(PS_SOLID, self.px(width).max(1), color);
            let old = SelectObject(self.dc, pen.into());
            let _ = Polyline(self.dc, &points);
            SelectObject(self.dc, old);
            let _ = DeleteObject(pen.into());
        }
    }
    fn text(
        &self,
        value: &str,
        bounds: BoxRect,
        size: i32,
        weight: i32,
        color: COLORREF,
        align: DRAW_TEXT_FORMAT,
    ) {
        let mut units = wide(value);
        let count = units.len().saturating_sub(1);
        let mut bounds = self.rect(bounds);
        unsafe {
            let font = crate::theme::font(-self.px(size), weight);
            let old = SelectObject(self.dc, font.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, color);
            crate::theme::draw_text(
                self.dc,
                &mut units[..count],
                &mut bounds,
                align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            let _ = DeleteObject(font.into());
        }
    }
    fn bar(&self, [l, t, r, b]: BoxRect, pct: Option<f32>, color: COLORREF) {
        self.card([l, t, r, b], b - t, edge(), edge());
        let w = ((r - l) as f32 * pct.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0).round() as i32;
        if w > 0 {
            self.card([l, t, l + w, b], b - t, color, color);
        }
    }
    fn metric(&self, [l, t, r, b]: BoxRect, label: &str, value: &str, color: COLORREF) {
        self.text(label, [l, t, r, t + 19], 12, 500, muted(), DT_LEFT);
        self.text(value, [l, t + 18, r, b], 20, 650, color, DT_LEFT);
    }
    fn icon(&self, glyph: &str, bounds: BoxRect, size: i32, color: COLORREF) {
        let units = wide(glyph);
        let mut rect = self.rect(bounds);
        unsafe {
            let font = theme::icon_font(-self.px(size));
            let old = SelectObject(self.dc, font.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, color);
            theme::draw_text(
                self.dc,
                &mut units[..units.len() - 1].to_vec(),
                &mut rect,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            let _ = DeleteObject(font.into());
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn summary(
        &self,
        [l, t, r, b]: BoxRect,
        glyph: &str,
        label: &str,
        value: &str,
        note: &str,
        level: Option<f32>,
        link: bool,
    ) {
        self.card([l, t, r, b], 25, card(), edge());
        let chip = [l + 12, t + 9, l + 36, t + 33];
        let accent = Palette::current().selected;
        self.card(chip, 16, accent, accent);
        self.icon(glyph, chip, 13, rgb(255, 255, 255));
        self.text(
            label,
            [l + 44, t + 9, r - 32, t + 33],
            13,
            600,
            ink(),
            DT_LEFT,
        );
        if link {
            self.icon("\u{E76C}", [r - 30, t + 9, r - 10, t + 33], 11, muted());
        }
        self.text(
            value,
            [l + 13, t + 35, r - 14, t + 66],
            24,
            650,
            ink(),
            DT_LEFT,
        );
        self.text(
            note,
            [l + 14, t + 66, r - 14, t + 84],
            11,
            400,
            muted(),
            DT_LEFT,
        );
        if let Some(value) = level {
            // Colour only says something when the figure runs high.
            let color = if value >= 85.0 { amber() } else { sky() };
            self.bar([l + 14, b - 11, r - 14, b - 7], level, color);
        }
    }
    fn legend(&self, label: &str, x: i32, y: i32, color: COLORREF) {
        self.card([x, y - 3, x + 7, y + 4], 6, color, color);
        let right = if x < 300 { x + 235 } else { (x + 60).min(540) };
        self.text(
            label,
            [x + 13, y - 12, right, y + 12],
            11,
            500,
            muted(),
            DT_LEFT,
        );
    }
    fn grid(&self, bounds: BoxRect) {
        self.card(bounds, 14, inset(), inset());
        let [l, t, r, b] = bounds;
        for i in 1..4 {
            let y = t + (b - t) * i / 4;
            self.line([l + 3, y], [r - 3, y], edge(), 1);
        }
    }
    fn history(
        &self,
        bounds: BoxRect,
        samples: &VecDeque<Sample>,
        color: COLORREF,
        select: fn(&Sample) -> Option<f32>,
        max: f32,
    ) {
        let len = samples.len().min(54);
        self.series(
            bounds,
            len,
            samples.iter().skip(samples.len() - len).map(select),
            color,
            max,
        );
    }
    fn gpu_line(&self, bounds: BoxRect, samples: &VecDeque<Option<f32>>, color: COLORREF) {
        self.series(bounds, samples.len(), samples.iter().copied(), color, 100.0);
    }
    fn series(
        &self,
        [l, t, r, b]: BoxRect,
        len: usize,
        values: impl Iterator<Item = Option<f32>>,
        color: COLORREF,
        max: f32,
    ) {
        let area = self.rect([l, t, r, b]);
        let [width, height] = [area.right - area.left, area.bottom - area.top];
        let inset = 5.0 * self.scale;
        // Runs of readings, in the chart's own pixels; a gap starts a new run.
        let mut runs: Vec<Vec<[f32; 2]>> = vec![Vec::new()];
        for (index, value) in values.enumerate() {
            let Some(value) = value else {
                runs.push(Vec::new());
                continue;
            };
            let back = len.saturating_sub(1 + index) as f32 / 53.0;
            let x = width as f32 - inset - (width as f32 - 2.0 * inset) * back;
            let y = height as f32
                - inset
                - (height as f32 - 2.0 * inset) * (value / max).clamp(0.0, 1.0);
            if let Some(run) = runs.last_mut() {
                run.push([x, y]);
            }
        }
        let Ok(mut image) = Dib::new(width.max(1), height.max(1)) else {
            return;
        };
        let mut cover = vec![0.0f32; (width.max(1) * height.max(1)) as usize];
        let half = 0.9 * self.scale;
        let floor = height as f32 - inset;
        for run in &runs {
            let single = [run.first(), run.first()];
            let pairs = run.windows(2).map(|w| [w.first(), w.get(1)]);
            for [a, b] in pairs.chain((run.len() == 1).then_some(single)) {
                let (Some(&[ax, ay]), Some(&[bx, by])) = (a, b) else {
                    continue;
                };
                let left = (ax.min(bx) - half - 1.0).max(0.0) as i32;
                let right = (ax.max(bx) + half + 2.0).min(width as f32) as i32;
                let [dx, dy] = [bx - ax, by - ay];
                let length = (dx * dx + dy * dy).max(1e-6);
                for x in left..right {
                    let px = x as f32 + 0.5;
                    let under = if px >= ax && px < bx {
                        Some(ay + dy * (px - ax) / dx)
                    } else {
                        None
                    };
                    for y in 0..height {
                        let py = y as f32 + 0.5;
                        let along = (((px - ax) * dx + (py - ay) * dy) / length).clamp(0.0, 1.0);
                        let off = (px - ax - dx * along).hypot(py - ay - dy * along);
                        let mut alpha = (half + 0.5 - off).clamp(0.0, 1.0);
                        if let Some(top) = under
                            && py > top
                            && py < floor
                        {
                            alpha = alpha.max(0.16 * (floor - py) / (floor - top).max(1.0));
                        }
                        let slot = &mut cover[(y * width + x) as usize];
                        *slot = slot.max(alpha);
                    }
                }
            }
        }
        let [red, green, blue] = theme::channels(color);
        for (pixel, alpha) in image.pixels().iter_mut().zip(cover) {
            let [r, g, b] = [red, green, blue].map(|c| (f32::from(c) * alpha).round() as u32);
            *pixel = (((alpha * 255.0).round() as u32) << 24) | (r << 16) | (g << 8) | b;
        }
        unsafe {
            let _ = GdiFlush();
            let _ = AlphaBlend(
                self.dc,
                area.left,
                area.top,
                width,
                height,
                image.dc,
                0,
                0,
                width,
                height,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    ..Default::default()
                },
            );
        }
    }
    fn cores(&self, [l, t, r, b]: BoxRect, cores: &[f32]) {
        let group = cores.len().div_ceil(32);
        let chunks = cores.chunks(group);
        let step = (r - l) / chunks.len().max(1) as i32;
        for (i, values) in chunks.enumerate() {
            let x = l + i as i32 * step;
            let value = values.iter().copied().reduce(f32::max).unwrap_or(0.0);
            self.card([x, t, x + step - 2, b], 5, inset(), edge());
            let height = ((b - t) as f32 * value / 100.0).round() as i32;
            if height > 0 {
                self.card([x, b - height, x + step - 2, b], 5, sky(), sky());
            }
        }
    }
    fn processes(
        &self,
        [l, t, r, b]: BoxRect,
        heading: &str,
        processes: &[crate::resource_data::Process],
        cpu: bool,
        limit: usize,
    ) {
        self.card([l, t, r, b], 25, card(), edge());
        self.text(
            heading,
            [l + 15, t + 4, r - 14, t + 34],
            15,
            600,
            ink(),
            DT_LEFT,
        );
        if processes.is_empty() {
            self.text(
                "Waiting for process samples…",
                [l + 15, t + 43, r - 14, t + 77],
                13,
                400,
                muted(),
                DT_LEFT,
            );
        }
        for (i, process) in processes.iter().take(limit).enumerate() {
            let y = t + 36 + i as i32 * 26;
            let value = if cpu {
                pct(process.cpu)
            } else {
                process.ram.map_or_else(|| "—".into(), bytes)
            };
            self.line([l + 15, y], [r - 15, y], edge(), 1);
            self.text(
                &process.name,
                [l + 15, y + 1, r - 121, y + 26],
                13,
                500,
                ink(),
                DT_LEFT,
            );
            self.text(
                &value,
                [r - 115, y + 1, r - 15, y + 26],
                13,
                600,
                muted(),
                DT_RIGHT,
            );
        }
    }
}

fn ink() -> COLORREF {
    Palette::current().ink
}
fn muted() -> COLORREF {
    Palette::current().muted
}
fn card() -> COLORREF {
    Palette::current().control
}
fn inset() -> COLORREF {
    Palette::current().header
}
fn edge() -> COLORREF {
    Palette::current().edge
}
fn mint() -> COLORREF {
    Palette::current().positive
}
fn sky() -> COLORREF {
    Palette::current().accent
}
fn amber() -> COLORREF {
    Palette::current().warning
}
const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | (g << 8) | (b << 16))
}
fn tab(i: usize) -> BoxRect {
    let x = 20 + i as i32 * 87;
    [x, 73, x + 81, 105]
}
fn tile(col: i32, row: i32) -> BoxRect {
    let (x, y) = (20 + col * 268, 117 + row * 110);
    [x, y, x + 252, y + 100]
}
fn within([x, y]: [i32; 2], [l, t, r, b]: BoxRect) -> bool {
    (l..r).contains(&x) && (t..b).contains(&y)
}
fn visible_rows(page: Page) -> usize {
    if page == Page::Network { 3 } else { 4 }
}
fn row_count(page: Page, data: &Reading) -> usize {
    match page {
        Page::Cpu => data.cpu_processes.len(),
        Page::Memory => data.ram_processes.len(),
        Page::Storage => data.drives.len(),
        Page::Network => data.adapters.len(),
        _ => 0,
    }
}

fn append<T>(history: &mut VecDeque<T>, value: T, limit: usize) {
    if history.len() == limit {
        history.pop_front();
    }
    history.push_back(value);
}
fn pct(value: Option<f32>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{value:.0}%"))
}
fn ratio(used: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        100.0 * used as f32 / total as f32
    }
}
fn bytes(value: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut size = value as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit + 1 < units.len() {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size:.0} {}", units[unit])
    } else {
        format!("{size:.1} {}", units[unit])
    }
}
fn rate(value: Option<f32>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{}/s", bytes(value as u64)))
}
fn uptime(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes >= 1440 {
        format!("{}d {}h", minutes / 1440, minutes / 60 % 24)
    } else if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}
fn max_rates(history: &VecDeque<Sample>, first: SeriesSelector, second: SeriesSelector) -> f32 {
    history
        .iter()
        .rev()
        .take(54)
        .flat_map(|item| [first(item), second(item)])
        .flatten()
        .fold(1.0, f32::max)
}
type SeriesSelector = fn(&Sample) -> Option<f32>;

#[cfg(test)]
mod pictures {
    use super::*;
    use crate::resource_data::{Adapter, Drive, Process};

    unsafe extern "system" fn inert(
        hwnd: HWND,
        message: u32,
        wp: windows::Win32::Foundation::WPARAM,
        lp: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wp, lp) }
    }

    #[test]
    #[ignore = "pictures the resource monitor with made-up readings; run with --test-threads=1"]
    fn render_readme_monitor() {
        use crate::settings::{Appearance, GlassFinish};
        theme::register_fonts();
        theme::set_accent("#a78bfa");
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) };
        let monitor = Monitor::new(instance.unwrap().into(), Some(inert)).unwrap();
        // A longer run than the chart holds, so each picture can move it along.
        let all: Vec<Sample> = (0..80)
            .map(|i| {
                let wave = (i as f32 * 0.45).sin();
                Sample {
                    cpu: Some(26.0 + 14.0 * wave.max(-0.4) + if i % 11 == 0 { 18.0 } else { 0.0 }),
                    ram: Some(42.0 + i as f32 * 0.1),
                    disk_read: Some(2.4e6 * (1.1 + (i as f32 * 0.31).sin())),
                    disk_write: Some(1.1e6 * (1.1 + (i as f32 * 0.57).cos())),
                    download: Some(68_000.0 + 40_000.0 * wave),
                    upload: Some(21_000.0 - 9000.0 * (i as f32 * 0.3).cos()),
                }
            })
            .collect();
        let process = |name: &str, cpu: f32, ram: u64| Process {
            name: name.into(),
            cpu: Some(cpu),
            ram: Some(ram),
        };
        let processes = vec![
            process("browser.exe", 11.0, 2_400_000_000),
            process("editor.exe", 7.0, 1_300_000_000),
            process("glassdrift.exe", 1.0, 86_000_000),
            process("player.exe", 1.0, 64_000_000),
        ];
        let mut data = Reading {
            cpu_user: Some(19.0),
            cpu_system: Some(8.0),
            cpu_idle: Some(73.0),
            cores: (0..24).map(|i| ((i * 37 + 11) % 71) as f32 + 6.0).collect(),
            frequency_mhz: Some(3700),
            logical_processors: 24,
            memory: Some((68_600_000_000, 38_300_000_000)),
            memory_commit: Some((73_000_000_000, 36_000_000_000)),
            gpu_dedicated: Some(3_200_000_000),
            gpu_shared: Some(640_000_000),
            uptime_seconds: 597_600,
            cpu_processes: processes.clone(),
            ram_processes: processes,
            drives: vec![
                Drive {
                    name: "C:".into(),
                    total: 1_000_000_000_000,
                    free: 420_000_000_000,
                },
                Drive {
                    name: "D:".into(),
                    total: 2_000_000_000_000,
                    free: 1_300_000_000_000,
                },
            ],
            adapters: vec![Adapter {
                name: "Wi-Fi".into(),
                ips: vec![std::net::Ipv4Addr::new(192, 168, 1, 24)],
                link: 866_000_000,
                received: 4_800_000_000,
                sent: 620_000_000,
            }],
            ..Default::default()
        };
        theme::configure(Appearance::Dark, GlassFinish::Liquid);
        let size = [WIDTH, HEIGHT];
        let canvas = [WIDTH + 80, HEIGHT + 60];
        let mut behind = Dib::new(WIDTH, HEIGHT).unwrap();
        crate::glass::stage::glass(&mut behind, [40, 30], canvas, 19.0);
        monitor.glass.borrow_mut().show_image(behind);
        let mut page = Dib::new(WIDTH, HEIGHT).unwrap();
        let surface = Surface {
            dc: page.dc,
            scale: 1.0,
        };
        let views = [
            Page::Overview,
            Page::Overview,
            Page::Overview,
            Page::Cpu,
            Page::Gpu,
            Page::Memory,
            Page::Storage,
            Page::Network,
        ];
        for (i, view) in views.into_iter().enumerate() {
            data.history = all.iter().skip(i * 3).take(54).copied().collect();
            monitor.system_history.replace(data.history.clone());
            monitor.gpu_history.replace(
                (0..54)
                    .map(|n| Some(18.0 + ((n + i * 3) / 9 % 4) as f32 * 3.0))
                    .collect(),
            );
            let now = data.history.back().copied().unwrap_or_default();
            monitor.resources.set(ResourceUsage {
                cpu: now.cpu.map(|v| v as u8),
                gpu: Some(24),
                memory: now.ram.map(|v| v as u8),
            });
            monitor.page.set(view);
            monitor.draw(&surface, &data);
            unsafe {
                let _ = GdiFlush();
            }
            crate::glass::stage::save(
                &folder.join(format!("readme-monitor-{i}.png")),
                page.pixels(),
                size,
                [40, 30],
                canvas,
                19.0,
            );
        }
    }
}
