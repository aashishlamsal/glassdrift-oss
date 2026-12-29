use crate::{net, wide};
use occur::{
    Occurrence,
    civil::{Date, DateTime},
    sets::{RecurrenceSet, Stamp},
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::{Controls::*, WindowsAndMessaging::*};
use windows::core::{PCWSTR, Result, w};

pub const PROVIDERS: [&str; 4] = ["Google", "Outlook", "iCloud", "Other"];
/// Where each provider shows the subscription link, and how to get it from there.
pub const FEED_PAGES: [Option<(&str, &str)>; 4] = [
    Some((
        "https://calendar.google.com/calendar/u/0/r/settings",
        "1. Sign in, if the page asks.\n\
         2. Scroll the left side down to \"Settings for my calendars\".\n\
         3. Click your calendar's name there.\n\
         4. Click \"Integrate calendar\".\n\
         5. Copy \"Secret address in iCal format\" (ends in .ics).\n\
         6. Paste it below and press Save.",
    )),
    Some((
        "https://outlook.live.com/calendar/0/options/calendar/SharedCalendars",
        "1. Sign in, if the page asks.\n\
         2. Find \"Publish a calendar\".\n\
         3. Pick your calendar and \"Can view all details\".\n\
         4. Press Publish.\n\
         5. Copy the ICS link (not the HTML one).\n\
         6. Paste it below and press Save.",
    )),
    Some((
        "https://www.icloud.com/calendar/",
        "1. Sign in, if the page asks.\n\
         2. Click the share icon beside your calendar's name.\n\
         3. Turn on \"Public Calendar\".\n\
         4. Click Copy Link (starts with webcal://).\n\
         5. Paste it below and press Save.\n\
         Anyone who has this link can read that calendar.",
    )),
    None,
];
pub const KINDS: [&str; 5] = ["Event", "Renewal", "Payout", "AI limit reset", "Due date"];
pub const ADD: usize = 52;
pub const REMOVE: usize = 53;
pub const CONNECT: usize = 54;
pub const DISCONNECT: usize = 55;
pub const REFRESH: usize = 56;
pub const WEATHER: usize = 57;
pub const TODAY: usize = 58;
pub const MINIMIZE: usize = 59;
pub const CLOSE: usize = 60;
pub const SETTINGS: usize = 61;
pub const DONE: usize = 62;
pub const TODO_ADD: usize = 63;
pub const ENTRY_KIND: usize = 51;
/// Enter and Escape, as the dialog keys arrive.
pub const ENTER: usize = 1;
pub const ESCAPE: usize = 2;
/// The to-do at this place is ticked, or taken away.
pub const TODO_TOGGLE: usize = 200;
pub const TODO_REMOVE: usize = 400;
pub const GLASS_TIMER: usize = 1;
const CHROME_HEIGHT: i32 = 66;
const CALENDAR_WIDTH: i32 = 1080;
const CALENDAR_HEIGHT: i32 = 660;
type Bounds = [i32; 4];
// The month, with the quick add under it.
const MONTH_CARD: Bounds = [18, 12, 560, 576];
const MONTH_PREV: Bounds = [470, 28, 506, 64];
const MONTH_NEXT: Bounds = [512, 28, 548, 64];
const DAY_LEFT: i32 = 37;
const NAMES_TOP: i32 = 78;
const DAY_TOP: i32 = 106;
const DAY_WIDTH: i32 = 72;
const DAY_HEIGHT: i32 = 64;
const TITLE_FIELD: Bounds = [34, 514, 366, 560];
const KIND_FIELD: Bounds = [374, 514, 492, 560];
const ADD_BUTTON: Bounds = [500, 514, 544, 560];
// The chosen day, and the to-dos.
const TODAY_BUTTON: Bounds = [878, 20, 958, 56];
const SETTINGS_BUTTON: Bounds = [968, 20, 1060, 56];
const DAY_AGENDA: Bounds = [576, 92, 1060, 336];
const FIRST_EVENT_Y: i32 = 102;
const EVENT_HEIGHT: i32 = 46;
const VISIBLE_EVENTS: usize = 5;
const TODO_CARD: Bounds = [576, 348, 1060, 576];
const TODO_BUTTON: Bounds = [1008, 358, 1048, 390];
const FIRST_TODO_Y: i32 = 398;
const TODO_HEIGHT: i32 = 42;
const VISIBLE_TODOS: usize = 4;
// Feeds and weather, behind "Setup".
const PROVIDER_BUTTONS: [Bounds; 4] = [
    [42, 90, 139, 128],
    [147, 90, 252, 128],
    [260, 90, 350, 128],
    [358, 90, 430, 128],
];
const CONNECT_BUTTON: Bounds = [818, 90, 1036, 128];
const REFRESH_BUTTON: Bounds = [546, 90, 665, 128];
const DISCONNECT_BUTTON: Bounds = [675, 90, 808, 128];
const CITY_FIELD: Bounds = [175, 196, 437, 234];
const SAVE_CITY: Bounds = [445, 196, 550, 234];
const DONE_BUTTON: Bounds = [940, 276, 1036, 314];
pub const FIRST_PROVIDER: usize = 70;
/// Each button: where, what it asks, its words, whether it is the accent's,
/// and whether it belongs to the setup view.
const ACTIONS: [(Bounds, usize, &str, bool, bool); 9] = [
    (TODAY_BUTTON, TODAY, "Today", false, false),
    (SETTINGS_BUTTON, SETTINGS, "Setup", false, false),
    (ADD_BUTTON, ADD, "+", true, false),
    (TODO_BUTTON, TODO_ADD, "+", false, false),
    (CONNECT_BUTTON, CONNECT, "Connect Google feed", true, true),
    (REFRESH_BUTTON, REFRESH, "Refresh feeds", false, true),
    (DISCONNECT_BUTTON, DISCONNECT, "Disconnect", false, true),
    (SAVE_CITY, WEATHER, "Save city", true, true),
    (DONE_BUTTON, DONE, "Done", true, true),
];
const FIELD_FILL: u32 = 0x00ff_ffff;

#[derive(Clone, Deserialize, Serialize)]
pub struct Entry {
    pub date: u32,
    pub time: String,
    pub title: String,
    pub kind: String,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub struct Feed {
    pub provider: usize,
    pub protected_url: Vec<u8>,
}

impl Feed {
    pub fn new(provider: usize, url: &str) -> Option<Self> {
        let normalized = url
            .strip_prefix("webcal://")
            .map(|url| format!("https://{url}"));
        let url = normalized.as_deref().unwrap_or(url);
        if !url.starts_with("https://") || url.len() < 12 {
            return None;
        }
        protect(url.as_bytes(), false).map(|protected_url| Self {
            provider,
            protected_url,
        })
    }

    pub fn fetch(&self) -> std::result::Result<Vec<Entry>, String> {
        let name = PROVIDERS.get(self.provider).ok_or("Unknown provider.")?;
        let bytes = protect(&self.protected_url, true)
            .ok_or("Windows could not unlock the calendar address.")?;
        let url = String::from_utf8(bytes).map_err(|_| "Invalid calendar address.")?;
        let body = net::get(&url)?;
        let text = std::str::from_utf8(&body).map_err(|_| "The feed is not a UTF-8 calendar.")?;
        if !text.contains("BEGIN:VCALENDAR") {
            return Err(
                "That address is a web page, not a calendar. Copy the link that ends in .ics."
                    .into(),
            );
        }
        let now = unsafe { GetLocalTime() };
        let today = Date::new(i32::from(now.wYear), now.wMonth as u8, now.wDay as u8)
            .ok_or("Windows returned an invalid local date.")?;
        parse_calendar(text, name, today)
    }
}

pub(crate) fn protect(input: &[u8], decrypt: bool) -> Option<Vec<u8>> {
    let source = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().ok()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut result = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let success = if decrypt {
            CryptUnprotectData(
                &source,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        } else {
            CryptProtectData(
                &source,
                w!("GlassDrift calendar"),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        };
        success.ok()?;
        if result.pbData.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(result.pbData, result.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(result.pbData.cast())));
        Some(bytes)
    }
}

#[derive(Default)]
struct FeedEvent {
    uid: String,
    title: Option<String>,
    cancelled: bool,
    recurrence_id: Option<String>,
    dates: Vec<String>,
}

fn parse_calendar(
    text: &str,
    provider: &str,
    today: Date,
) -> std::result::Result<Vec<Entry>, String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.trim_start_matches('﻿').lines() {
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if let Some(previous) = lines.last_mut() {
                previous.push_str(rest);
            }
        } else {
            lines.push(line.to_owned());
        }
    }

    let mut zones = String::new();
    let mut in_zone = false;
    let mut event: Option<FeedEvent> = None;
    let mut events = Vec::new();
    let mut subcomponent = 0usize;
    for line in lines {
        if line.eq_ignore_ascii_case("BEGIN:VTIMEZONE") {
            in_zone = true;
        }
        if in_zone {
            zones.push_str(&line);
            zones.push('\n');
            in_zone = !line.eq_ignore_ascii_case("END:VTIMEZONE");
            continue;
        }
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            event = Some(FeedEvent::default());
            subcomponent = 0;
        } else if line.eq_ignore_ascii_case("END:VEVENT") {
            if let Some(event) = event.take() {
                events.push(event);
            }
        } else if let Some(event) = event.as_mut()
            && let Some((property, value)) = line.split_once(':')
        {
            let name = property
                .split(';')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            match name.as_str() {
                "BEGIN" => subcomponent += 1,
                "END" => subcomponent = subcomponent.saturating_sub(1),
                _ if subcomponent > 0 => {}
                "UID" => event.uid = value.into(),
                "SUMMARY" => event.title = Some(unescape_calendar_text(value)),
                "STATUS" => event.cancelled = value.eq_ignore_ascii_case("CANCELLED"),
                "RECURRENCE-ID" => {
                    event.recurrence_id = Some(format!("EXDATE{}", &line[name.len()..]))
                }
                "DTSTART" | "RRULE" | "RDATE" | "EXDATE" => event.dates.push(line),
                _ => {}
            }
        }
    }

    let mut exclusions = HashMap::<&str, Vec<&str>>::new();
    let mut titles = HashMap::<&str, &str>::new();
    for event in &events {
        if event.uid.is_empty() {
            continue;
        }
        if let Some(id) = &event.recurrence_id {
            exclusions.entry(&event.uid).or_default().push(id);
        } else if let Some(title) = &event.title {
            titles.insert(&event.uid, title);
        }
    }

    let mut entries = Vec::new();
    let mut skipped = 0;
    for event in &events {
        const FEED_ENTRY_LIMIT: usize = 20_000;
        if entries.len() >= FEED_ENTRY_LIMIT {
            return Err("The feed contains more than 20,000 event occurrences.".into());
        }
        if event.cancelled {
            continue;
        }
        let mut contents = zones.clone();
        for line in &event.dates {
            contents.push_str(line);
            contents.push('\n');
        }
        if event.recurrence_id.is_none()
            && let Some(excluded) = exclusions.get(event.uid.as_str())
        {
            for line in excluded {
                contents.push_str(line);
                contents.push('\n');
            }
        }
        let options = occur::options::Options::default().with_step_budget(100_000);
        let Ok(set) = RecurrenceSet::parse_with(&contents, &options) else {
            skipped += 1;
            continue;
        };
        let recurring = event.dates.iter().any(|line| {
            line.get(..5)
                .is_some_and(|name| name.eq_ignore_ascii_case("RRULE"))
        });
        let occurrences = if recurring {
            recurrence_window(&set, today)
        } else {
            set.iter().map(|iter| iter.take(1_024).collect())
        };
        let Ok(occurrences) = occurrences else {
            skipped += 1;
            continue;
        };
        let title = event
            .title
            .as_deref()
            .or_else(|| titles.get(event.uid.as_str()).copied())
            .unwrap_or("Busy");
        if entries.len() + occurrences.len() > FEED_ENTRY_LIMIT {
            return Err("The feed contains more than 20,000 event occurrences.".into());
        }
        entries.extend(
            occurrences
                .into_iter()
                .filter_map(|occurrence| feed_entry(occurrence, title, provider)),
        );
    }
    if entries.is_empty() && skipped > 0 {
        return Err("The feed contains calendar events GlassDrift could not read.".into());
    }
    Ok(entries)
}

fn unescape_calendar_text(value: &str) -> String {
    let mut plain = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n' | 'N') => plain.push(' '),
                Some(escaped @ (',' | ';' | '\\')) => plain.push(escaped),
                Some(other) => plain.extend(['\\', other]),
                None => plain.push('\\'),
            }
        } else {
            plain.push(ch);
        }
    }
    plain
}

fn recurrence_window(
    set: &RecurrenceSet,
    today: Date,
) -> std::result::Result<Vec<Occurrence>, occur::Error> {
    let as_stamp = |date| match set.dtstart() {
        Stamp::Date(_) => Stamp::Date(date),
        Stamp::Floating(_) => Stamp::Floating(DateTime::midnight(date)),
        _ => Stamp::Utc(DateTime::midnight(date)),
    };
    let start = as_stamp(today.add_days(-366));
    let end = as_stamp(today.add_days(731));
    set.between_limited(&start, &end, 4_096)
}

fn feed_entry(occurrence: Occurrence, title: &str, provider: &str) -> Option<Entry> {
    let (year, month, day, time) = match occurrence {
        Occurrence::Date(date) => (date.year(), date.month(), date.day(), "All day".into()),
        Occurrence::Floating(value) => {
            let date = value.date();
            (
                date.year(),
                date.month(),
                date.day(),
                format!("{:02}:{:02}", value.hour(), value.minute()),
            )
        }
        _ => {
            use occur::jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
            let local = ZonedDateTime::new(
                Timestamp::from_second(occurrence.key()).ok()?,
                TimeZone::system(),
            );
            (
                i32::from(local.year()),
                local.month() as u8,
                local.day() as u8,
                format!("{:02}:{:02}", local.hour(), local.minute()),
            )
        }
    };
    Some(Entry {
        date: u32::try_from(year).ok()? * 10_000 + u32::from(month) * 100 + u32::from(day),
        time,
        title: title.into(),
        kind: provider.into(),
    })
}

pub struct Calendar {
    pub hwnd: HWND,
    control_font: HFONT,
    edit_brush: HBRUSH,
    dark_edit_brush: HBRUSH,
    paint_buffer: std::cell::RefCell<Option<crate::dock::Dib>>,
    glass: std::cell::RefCell<crate::glass::LiveGlass>,
    title: HWND,
    setup: std::cell::Cell<bool>,
    todos: std::cell::RefCell<Vec<(String, bool)>>,
    kind: HWND,
    selected_kind: std::cell::Cell<usize>,
    selected_provider: std::cell::Cell<usize>,
    city: HWND,
    connect: HWND,
    high_contrast: std::cell::Cell<bool>,
    notice: HWND,
    account_status: std::cell::RefCell<String>,
    visible_local: std::cell::RefCell<Vec<Option<usize>>>,
    selected_date: std::cell::Cell<u32>,
    month_view: std::cell::Cell<(i32, u32)>,
    day_entries: std::cell::RefCell<Vec<Entry>>,
    event_dates: std::cell::RefCell<HashSet<u32>>,
    selected_row: std::cell::Cell<Option<usize>>,
    first_row: std::cell::Cell<usize>,
    viewport: std::cell::Cell<(i32, i32)>,
    controls: Vec<(HWND, [i32; 4])>,
    idle: std::cell::Cell<crate::perf::BufferIdleTracker>,
}

impl Calendar {
    pub fn new(instance: HINSTANCE, procedure: WNDPROC) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftCalendar");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: procedure,
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: HBRUSH((COLOR_WINDOW.0 as usize + 1) as *mut _),
                lpszClassName: class,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_COMPOSITED,
                class,
                w!("GlassDrift Calendar"),
                WS_POPUP | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CALENDAR_WIDTH,
                CALENDAR_HEIGHT,
                None,
                None,
                Some(instance),
                None,
            )?;
            let backdrop = DWMSBT_TRANSIENTWINDOW;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&backdrop as *const DWM_SYSTEMBACKDROP_TYPE).cast(),
                std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            );
            let corners = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&corners as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            );
            let control_font = crate::theme::font(-14, 400);
            let controls = std::cell::RefCell::new(Vec::new());
            let control = |class: PCWSTR,
                           label: PCWSTR,
                           extra: WINDOW_STYLE,
                           id: usize,
                           [x, y, width, height]: [i32; 4]|
             -> Result<HWND> {
                let child = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    label,
                    WS_CHILD | WS_VISIBLE | extra,
                    x,
                    y,
                    width,
                    height,
                    Some(hwnd),
                    (id != 0).then_some(HMENU(id as *mut _)),
                    Some(instance),
                    None,
                )?;
                SendMessageW(
                    child,
                    WM_SETFONT,
                    Some(WPARAM(control_font.0 as usize)),
                    None,
                );
                controls.borrow_mut().push((child, [x, y, width, height]));
                Ok(child)
            };
            let edit = |[left, top, right, _]: Bounds, hint: PCWSTR| -> Result<HWND> {
                let child = control(
                    w!("EDIT"),
                    PCWSTR::null(),
                    WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                    0,
                    [left + 10, CHROME_HEIGHT + top + 10, right - left - 20, 21],
                )?;
                SendMessageW(
                    child,
                    EM_SETMARGINS,
                    Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)),
                    Some(LPARAM(0)),
                );
                crate::theme::style_edit(child, hint);
                Ok(child)
            };
            let title = edit(TITLE_FIELD, w!("Dentist tomorrow 15:00"))?;
            let [left, top, right, bottom] = KIND_FIELD;
            let kind = control(
                w!("BUTTON"),
                w!("Event type: Event"),
                WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                ENTRY_KIND,
                [left, CHROME_HEIGHT + top, right - left, bottom - top],
            )?;
            let city = edit(CITY_FIELD, w!("City"))?;
            let action = |id, text: &str, [left, top, right, bottom]: Bounds| {
                let text = wide(text);
                control(
                    w!("BUTTON"),
                    PCWSTR(text.as_ptr()),
                    WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                    id,
                    [left, CHROME_HEIGHT + top, right - left, bottom - top],
                )
            };
            for (index, (name, bounds)) in PROVIDERS.into_iter().zip(PROVIDER_BUTTONS).enumerate() {
                action(FIRST_PROVIDER + index, name, bounds)?;
            }
            let mut connect = HWND::default();
            for (bounds, id, name, ..) in ACTIONS {
                let child = action(id, name, bounds)?;
                if id == CONNECT {
                    connect = child;
                }
            }
            let notice = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WS_CHILD,
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                Some(instance),
                None,
            )?;
            let now = GetLocalTime();
            let selected_date =
                u32::from(now.wYear) * 10000 + u32::from(now.wMonth) * 100 + u32::from(now.wDay);
            Ok(Self {
                hwnd,
                control_font,
                edit_brush: CreateSolidBrush(COLORREF(FIELD_FILL)),
                dark_edit_brush: CreateSolidBrush(
                    crate::theme::Palette::for_appearance(false, true).control,
                ),
                paint_buffer: Default::default(),
                glass: std::cell::RefCell::new(crate::glass::LiveGlass::new()),
                title,
                setup: Default::default(),
                todos: Default::default(),
                kind,
                selected_kind: Default::default(),
                selected_provider: std::cell::Cell::new(0),
                city,
                connect,
                high_contrast: std::cell::Cell::new(false),
                notice,
                account_status: std::cell::RefCell::new("No calendar account connected".to_owned()),
                visible_local: Default::default(),
                selected_date: std::cell::Cell::new(selected_date),
                month_view: std::cell::Cell::new((i32::from(now.wYear), u32::from(now.wMonth))),
                day_entries: Default::default(),
                event_dates: Default::default(),
                selected_row: std::cell::Cell::new(None),
                first_row: std::cell::Cell::new(0),
                viewport: std::cell::Cell::new((CALENDAR_WIDTH, CALENDAR_HEIGHT)),
                controls: controls.into_inner(),
                idle: std::cell::Cell::new(crate::perf::BufferIdleTracker::new()),
            })
        }
    }

    pub fn show(&self, city: &str, weather: bool, high_contrast: bool) {
        {
            let mut tracker = self.idle.get();
            tracker.mark_shown();
            self.idle.set(tracker);
        }
        self.set_high_contrast(high_contrast);
        set_text(self.city, city);
        self.set_setup(weather);
        unsafe {
            self.fit_to_display();
            let _ = self.capture_glass(false);
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetTimer(
                Some(self.hwnd),
                GLASS_TIMER,
                crate::glass::STILL_INTERVAL_MS,
                None,
            );
            let _ = SetForegroundWindow(self.hwnd);
            windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(if weather {
                self.city
            } else {
                self.title
            }))
            .ok();
        }
    }

    pub fn hide(&self) {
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
        if unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            return false;
        }
        let mut tracker = self.idle.get();
        if !tracker.should_release(now) {
            return false;
        }
        let buf = self.paint_buffer.borrow_mut().take().is_some();
        let glass = self.glass.borrow_mut().release_buffers(self.hwnd);
        tracker.mark_released();
        self.idle.set(tracker);
        buf || glass
    }

    pub fn set_high_contrast(&self, high: bool) {
        if self.high_contrast.replace(high) == high {
            return;
        }
        if unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            let _ = self.capture_glass(false);
        }
        self.invalidate();
        for &(child, _) in &self.controls {
            unsafe {
                let _ = InvalidateRect(Some(child), None, true);
            }
        }
    }

    pub fn begin_drag(&self) {
        if !self.high_contrast.get() {
            let mut area = RECT::default();
            if unsafe { GetWindowRect(self.hwnd, &mut area) }.is_ok() {
                self.glass.borrow_mut().begin_drag(area);
            }
        }
        unsafe {
            let _ = SetTimer(
                Some(self.hwnd),
                GLASS_TIMER,
                crate::glass::DRAG_INTERVAL_MS,
                None,
            );
        }
    }

    pub fn on_move(&self) {
        if self.glass.borrow().is_dragging() && self.glass.borrow().drag_ready() {
            self.refresh_glass(true);
        }
    }

    pub fn end_drag(&self) {
        self.glass.borrow_mut().end_drag();
        unsafe {
            let _ = SetTimer(
                Some(self.hwnd),
                GLASS_TIMER,
                crate::glass::STILL_INTERVAL_MS,
                None,
            );
        }
        self.refresh_glass(true);
    }

    pub fn on_glass_timer(&self) {
        let dragging = self.glass.borrow().is_dragging();
        self.refresh_glass(dragging);
    }

    fn capture_glass(&self, require_visible: bool) -> bool {
        unsafe {
            if (require_visible && !IsWindowVisible(self.hwnd).as_bool())
                || IsIconic(self.hwnd).as_bool()
            {
                return false;
            }
            let mut area = RECT::default();
            if GetWindowRect(self.hwnd, &mut area).is_err() || area.right <= area.left {
                return false;
            }
            let scale = ((area.right - area.left) as f32 / CALENDAR_WIDTH as f32).max(0.25);
            self.glass.borrow_mut().capture(
                self.hwnd,
                area,
                self.high_contrast.get(),
                scale,
                24.0,
                None,
            )
        }
    }

    fn refresh_glass(&self, urgent: bool) {
        if self.capture_glass(true) {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
                for &(child, _) in &self.controls {
                    if child != self.title && child != self.city {
                        let _ = InvalidateRect(Some(child), None, false);
                    }
                }
                if urgent {
                    let _ = UpdateWindow(self.hwnd);
                }
            }
        }
    }

    fn fit_to_display(&self) {
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let mut window = RECT::default();
            if !GetMonitorInfoW(monitor, &mut info).as_bool()
                || GetWindowRect(self.hwnd, &mut window).is_err()
            {
                return;
            }
            let work = info.rcWork;
            let scale = ((work.right - work.left) as f32 / CALENDAR_WIDTH as f32)
                .min((work.bottom - work.top) as f32 / CALENDAR_HEIGHT as f32)
                .min(1.0);
            let units = |value: i32| (value as f32 * scale).round() as i32;
            let width = units(CALENDAR_WIDTH);
            let height = units(CALENDAR_HEIGHT);
            if width <= 0 || height <= 0 {
                return;
            }
            let changed = self.viewport.replace((width, height)) != (width, height);
            let _ = SetWindowPos(
                self.hwnd,
                None,
                window.left.clamp(work.left, work.right - width),
                window.top.clamp(work.top, work.bottom - height),
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if changed {
                let corners = DWMWCP_ROUND;
                if DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&corners as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                    std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
                )
                .is_err()
                {
                    crate::theme::apply_round_region(self.hwnd, 20);
                }
                for &(child, [x, y, w, h]) in &self.controls {
                    let _ = SetWindowPos(
                        child,
                        None,
                        units(x),
                        units(y),
                        units(w),
                        units(h),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    pub fn logical_point(&self, point: POINT) -> POINT {
        let (width, height) = self.viewport.get();
        POINT {
            x: point.x * CALENDAR_WIDTH / width,
            y: point.y * CALENDAR_HEIGHT / height,
        }
    }

    pub fn today(&self) {
        let today = unsafe { GetLocalTime() };
        let date =
            u32::from(today.wYear) * 10000 + u32::from(today.wMonth) * 100 + u32::from(today.wDay);
        self.selected_date.set(date);
        self.month_view
            .set((i32::from(today.wYear), u32::from(today.wMonth)));
        self.selected_row.set(None);
        self.invalidate();
    }

    pub fn date(&self) -> u32 {
        self.selected_date.get()
    }

    /// Shows the month, or the feeds and the city behind it.
    pub fn set_setup(&self, setup: bool) {
        self.setup.set(setup);
        let shown = |wanted: bool| if wanted == setup { SW_SHOW } else { SW_HIDE };
        unsafe {
            for &(child, _) in &self.controls {
                let id = GetDlgCtrlID(child) as usize;
                let of_setup = child == self.city
                    || (FIRST_PROVIDER..FIRST_PROVIDER + PROVIDERS.len()).contains(&id)
                    || ACTIONS
                        .iter()
                        .any(|&(_, action, _, _, of_setup)| of_setup && action == id);
                let _ = ShowWindow(child, shown(of_setup));
            }
        }
        self.invalidate();
    }

    pub fn click(&self, point: POINT) -> Option<usize> {
        let point = self.logical_point(point);
        let (x, mut y) = (point.x, point.y);
        if (0..CHROME_HEIGHT).contains(&y) {
            if (976..=1014).contains(&x) && (12..=48).contains(&y) {
                return Some(MINIMIZE);
            }
            if (1020..=1058).contains(&x) && (12..=48).contains(&y) {
                return Some(CLOSE);
            }
            return None;
        }
        y -= CHROME_HEIGHT;
        if self.setup.get() {
            return None;
        }
        for (bounds, step) in [(MONTH_PREV, -1), (MONTH_NEXT, 1)] {
            if inside(bounds, x, y) {
                self.shift_month(step);
                return Some(0);
            }
        }
        if inside(
            [
                DAY_LEFT,
                DAY_TOP,
                DAY_LEFT + 7 * DAY_WIDTH,
                DAY_TOP + 6 * DAY_HEIGHT,
            ],
            x,
            y,
        ) {
            let column = (x - DAY_LEFT) / DAY_WIDTH;
            let row = (y - DAY_TOP) / DAY_HEIGHT;
            let (year, month) = self.month_view.get();
            let day = row * 7 + column - first_column(year, month) + 1;
            let (year, month, day) = normalize_date(year, month as i32, day);
            self.selected_date
                .set(year as u32 * 10000 + month * 100 + day);
            self.month_view.set((year, month));
            self.selected_row.set(None);
            return Some(0);
        }
        let right = x >= DAY_AGENDA[2] - 40;
        if inside(DAY_AGENDA, x, y) && y >= FIRST_EVENT_Y {
            let row = ((y - FIRST_EVENT_Y) / EVENT_HEIGHT) as usize;
            let index = self.first_row.get() + row;
            if row < VISIBLE_EVENTS && index < self.day_entries.borrow().len() {
                self.selected_row.set(Some(index));
                self.invalidate();
                // Only an entry made here can be taken away here.
                return (right && self.selection().is_some()).then_some(REMOVE);
            }
            return None;
        }
        if inside(TODO_CARD, x, y) && y >= FIRST_TODO_Y {
            let row = ((y - FIRST_TODO_Y) / TODO_HEIGHT) as usize;
            if row < VISIBLE_TODOS && row < self.todos.borrow().len() {
                if right {
                    return Some(TODO_REMOVE + row);
                }
                if x < TODO_CARD[0] + 52 {
                    return Some(TODO_TOGGLE + row);
                }
            }
            return None;
        }
        if inside(TITLE_FIELD, x, y) {
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(self.title));
            }
        }
        None
    }

    fn shift_month(&self, step: i32) {
        let (year, month) = self.month_view.get();
        let (year, month, _) = normalize_date(year, month as i32 + step, 1);
        let old_day = (self.selected_date.get() % 100) as i32;
        let day = old_day.min(days_in_month(year, month));
        self.month_view.set((year, month));
        self.selected_date
            .set(year as u32 * 10000 + month * 100 + day as u32);
        self.selected_row.set(None);
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    pub fn paint(&self) {
        crate::panel::paint_buffered(self.hwnd, &self.paint_buffer, |dc| self.paint_contents(dc));
    }

    fn paint_contents(&self, dc: HDC) {
        unsafe {
            let mut client = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut client);
            let paint = CalendarPaint {
                dc,
                high: self.high_contrast.get(),
            };
            match self.glass.borrow().image() {
                Some(glass) if !paint.high => {
                    let _ = BitBlt(
                        dc,
                        0,
                        0,
                        client.right,
                        client.bottom,
                        Some(glass.dc),
                        0,
                        0,
                        SRCCOPY,
                    );
                }
                _ => crate::theme::backdrop(dc, client, &crate::theme::Palette::new(paint.high)),
            }

            let saved = SaveDC(dc);
            let (width, height) = self.viewport.get();
            let _ = SetMapMode(dc, MM_ANISOTROPIC);
            let _ = SetWindowExtEx(dc, CALENDAR_WIDTH, CALENDAR_HEIGHT, None);
            let _ = SetViewportExtEx(dc, width, height, None);

            paint.card([28, 17, 55, 44], 27, rgb(0, 78, 153), rgb(255, 255, 255));
            paint.calendar_glyph(41, 30);
            paint.heading("Calendar", 66, 17, 16, rgb(31, 38, 50));
            paint.button("", [976, 12, 1012, 48], false);
            paint.button("", [1020, 12, 1056, 48], false);
            paint.line([986, 30], [1002, 30], rgb(57, 68, 82), 1);
            paint.line([1032, 25], [1044, 37], rgb(57, 68, 82), 1);
            paint.line([1044, 25], [1032, 37], rgb(57, 68, 82), 1);
            let _ = SetViewportOrgEx(dc, 0, CHROME_HEIGHT * height / CALENDAR_HEIGHT, None);

            if self.setup.get() {
                self.paint_setup(dc, &paint);
            } else {
                self.paint_month(&paint);
                self.paint_entries(&paint);
                self.paint_todos(&paint);
                self.paint_field(dc, TITLE_FIELD, self.title);
            }
            let _ = RestoreDC(dc, saved);
        }
    }

    fn paint_setup(&self, dc: HDC, paint: &CalendarPaint) {
        let palette = crate::theme::Palette::new(paint.high);
        paint.panel([18, 12, 1060, 162], 36);
        paint.panel([18, 174, 1060, 262], 36);
        paint.label(
            "Calendar feeds",
            [42, 22, 600, 52],
            18,
            600,
            palette.ink,
            DT_LEFT,
        );
        paint.label(
            "Connect opens your provider's page and shows the steps for copying your calendar link.",
            [42, 50, 1036, 78],
            12,
            400,
            palette.muted,
            DT_LEFT,
        );
        paint.label(
            &self.account_status.borrow(),
            [42, 132, 1036, 158],
            12,
            400,
            palette.muted,
            DT_LEFT,
        );
        paint.label(
            "Weather",
            [42, 196, 165, 234],
            18,
            600,
            palette.ink,
            DT_LEFT,
        );
        self.paint_field(dc, CITY_FIELD, self.city);
        let status = read_text(self.notice, 400);
        let city = self.city();
        let status = if status.is_empty() && !city.is_empty() {
            format!("{city} · Weather updates from Open-Meteo")
        } else if status.is_empty() {
            "Set a city to show local weather in the dock.".to_owned()
        } else {
            status
        };
        paint.label(
            &status,
            [570, 196, 1036, 234],
            12,
            400,
            palette.muted,
            DT_LEFT,
        );
    }

    fn paint_field(&self, dc: HDC, [left, top, right, bottom]: Bounds, edit: HWND) {
        crate::theme::field(
            dc,
            RECT {
                left,
                top,
                right,
                bottom,
            },
            edit,
            &crate::theme::Palette::new(self.high_contrast.get()),
            1.0,
        );
    }

    fn paint_month(&self, paint: &CalendarPaint) {
        let palette = crate::theme::Palette::new(paint.high);
        let (year, month) = self.month_view.get();
        paint.panel(MONTH_CARD, 40);
        paint.label(
            &format!("{} {year}", month_name(month)),
            [44, 28, 400, 64],
            22,
            600,
            palette.ink,
            DT_LEFT,
        );
        for (bounds, right) in [(MONTH_PREV, false), (MONTH_NEXT, true)] {
            let color = palette.ink.0;
            paint.chevron(
                (bounds[0] + bounds[2]) / 2,
                (bounds[1] + bounds[3]) / 2,
                right,
                color,
            );
        }
        for (column, name) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .into_iter()
            .enumerate()
        {
            let x = DAY_LEFT + column as i32 * DAY_WIDTH;
            paint.label(
                name,
                [x, NAMES_TOP, x + DAY_WIDTH, DAY_TOP],
                13,
                400,
                palette.muted,
                DT_CENTER,
            );
        }
        let first = first_column(year, month);
        let selected = self.selected_date.get();
        let today = today();
        for index in 0..42 {
            let (cell_year, cell_month, day) =
                normalize_date(year, month as i32, index - first + 1);
            let date = cell_year as u32 * 10000 + cell_month * 100 + day;
            let x = DAY_LEFT + index % 7 * DAY_WIDTH;
            let y = DAY_TOP + index / 7 * DAY_HEIGHT;
            let tile = [x + 8, y + 4, x + DAY_WIDTH - 8, y + DAY_HEIGHT - 4];
            if date == today {
                paint.tile(tile, 24, palette.selected);
            } else if date == selected {
                paint.tile(tile, 24, palette.control);
            }
            let ink = if date == today {
                COLORREF(rgb(255, 255, 255))
            } else if cell_month != month {
                palette.muted
            } else {
                palette.ink
            };
            paint.label(
                &day.to_string(),
                [x, y + 6, x + DAY_WIDTH, y + DAY_HEIGHT - 16],
                15,
                600,
                ink,
                DT_CENTER,
            );
            if self.has_event(date) {
                let mark = if date == today { ink } else { palette.accent };
                paint.dot(x + DAY_WIDTH / 2, y + DAY_HEIGHT - 14, mark.0);
            }
        }
    }

    fn has_event(&self, date: u32) -> bool {
        self.event_dates.borrow().contains(&date)
    }

    fn paint_entries(&self, paint: &CalendarPaint) {
        let palette = crate::theme::Palette::new(paint.high);
        let entries = self.day_entries.borrow();
        let date = self.date();
        let (year, month, day) = (date / 10000, date / 100 % 100, date % 100);
        let name = DAY_NAMES[weekday(year as i32, month, day) as usize];
        paint.label(
            &format!("{name} {day}"),
            [584, 18, 870, 54],
            22,
            600,
            palette.ink,
            DT_LEFT,
        );
        let when = if date == today() {
            "Today".to_owned()
        } else if date == next_day(today()) {
            "Tomorrow".to_owned()
        } else {
            format!("{} {year}", month_name(month))
        };
        let count = match entries.len() {
            0 => "nothing planned".to_owned(),
            1 => "1 thing".to_owned(),
            many => format!("{many} things"),
        };
        paint.label(
            &format!("{when} · {count}"),
            [584, 56, 1040, 80],
            13,
            400,
            palette.muted,
            DT_LEFT,
        );
        paint.panel(DAY_AGENDA, 36);
        if entries.is_empty() {
            paint.label(
                "Nothing planned",
                [DAY_AGENDA[0], 190, DAY_AGENDA[2], 230],
                15,
                400,
                palette.muted,
                DT_CENTER,
            );
            return;
        }
        let first = self.first_row.get();
        let local = self.visible_local.borrow();
        for (row, entry) in entries.iter().skip(first).take(VISIBLE_EVENTS).enumerate() {
            let top = FIRST_EVENT_Y + row as i32 * EVENT_HEIGHT;
            paint.dot(600, top + 21, kind_color(&entry.kind));
            paint.label(
                &entry.title,
                [618, top, 930, top + 42],
                15,
                600,
                palette.ink,
                DT_LEFT,
            );
            paint.label(
                &entry.time,
                [934, top, 1016, top + 42],
                13,
                400,
                palette.muted,
                DT_RIGHT,
            );
            if local.get(first + row).copied().flatten().is_some() {
                paint.cross(1040, top + 21, palette.muted.0);
            }
        }
    }

    fn paint_todos(&self, paint: &CalendarPaint) {
        let palette = crate::theme::Palette::new(paint.high);
        let todos = self.todos.borrow();
        paint.panel(TODO_CARD, 36);
        paint.label(
            "To do",
            [598, 358, 700, 390],
            13,
            600,
            palette.muted,
            DT_LEFT,
        );
        let left = todos.iter().filter(|todo| !todo.1).count();
        paint.label(
            &format!("{left} left"),
            [880, 358, 996, 390],
            13,
            400,
            palette.muted,
            DT_RIGHT,
        );
        if todos.is_empty() {
            paint.label(
                "Nothing to do. Press + to add one.",
                [TODO_CARD[0], 440, TODO_CARD[2], 480],
                14,
                400,
                palette.muted,
                DT_CENTER,
            );
        }
        for (row, (text, done)) in todos.iter().take(VISIBLE_TODOS).enumerate() {
            let top = FIRST_TODO_Y + row as i32 * TODO_HEIGHT;
            let ring = [592, top + 11, 612, top + 31];
            let fill = if *done {
                palette.selected
            } else {
                palette.card
            };
            crate::theme::round(
                paint.dc,
                RECT {
                    left: ring[0],
                    top: ring[1],
                    right: ring[2],
                    bottom: ring[3],
                },
                20,
                fill,
                if *done { fill } else { palette.ink },
                2,
            );
            if *done {
                let white = rgb(255, 255, 255);
                paint.stroke([597, top + 21], [601, top + 25], white, 2);
                paint.stroke([601, top + 25], [608, top + 17], white, 2);
            }
            paint.label(
                text,
                [626, top, 1016, top + 42],
                15,
                600,
                if *done { palette.muted } else { palette.ink },
                DT_LEFT,
            );
            paint.cross(1040, top + 21, palette.muted.0);
        }
    }

    pub fn scroll_entries(&self, delta: i16) {
        if delta == 0 {
            return;
        }
        let last = self
            .day_entries
            .borrow()
            .len()
            .saturating_sub(VISIBLE_EVENTS);
        let step = usize::from(delta.unsigned_abs() / 120).max(1);
        let first = if delta > 0 {
            self.first_row.get().saturating_sub(step)
        } else {
            self.first_row.get().saturating_add(step).min(last)
        };
        if self.first_row.replace(first) != first {
            self.invalidate();
        }
    }

    /// What the quick add line says, such as "Dentist tomorrow 15:00". Without
    /// a day it goes on the chosen one.
    pub fn local_entry(&self) -> Option<Entry> {
        let line = read_text(self.title, 160);
        let (title, date, time) = quick_entry(&line, today(), self.date());
        if title.is_empty() {
            return None;
        }
        set_text(self.title, "");
        self.selected_date.set(date);
        self.month_view
            .set(((date / 10000) as i32, date / 100 % 100));
        Some(Entry {
            date,
            time,
            title,
            kind: KINDS[self.selected_kind.get()].into(),
        })
    }

    pub fn select_provider(&self, provider: usize) {
        self.selected_provider.set(provider);
        set_text(
            self.connect,
            &format!("Connect {} feed", PROVIDERS[provider]),
        );
        for id in FIRST_PROVIDER..FIRST_PROVIDER + PROVIDERS.len() {
            if let Ok(button) = unsafe { GetDlgItem(Some(self.hwnd), id as i32) } {
                unsafe {
                    let _ = InvalidateRect(Some(button), None, false);
                }
            }
        }
        self.invalidate();
    }

    pub fn source(&self) -> usize {
        self.selected_provider.get()
    }
    pub fn account_notice(&self, text: &str) {
        self.account_status.replace(text.to_owned());
        self.invalidate();
    }
    pub fn edit_colors(&self, dc: HDC) -> HBRUSH {
        unsafe {
            let palette = crate::theme::Palette::new(self.high_contrast.get());
            SetTextColor(dc, palette.ink);
            SetBkColor(dc, palette.control);
            if palette.high {
                HBRUSH(GetStockObject(BLACK_BRUSH).0)
            } else if crate::theme::is_dark() {
                self.dark_edit_brush
            } else {
                self.edit_brush
            }
        }
    }

    pub fn choose_kind(&self, show: impl FnOnce(POINT, &[(usize, &str, bool)]) -> usize) {
        let mut anchor = RECT::default();
        if unsafe { GetWindowRect(self.kind, &mut anchor) }.is_err() {
            return;
        }
        let entries = std::array::from_fn::<_, { KINDS.len() }, _>(|index| {
            (index + 1, KINDS[index], self.selected_kind.get() == index)
        });
        let choice = show(
            POINT {
                x: anchor.left,
                y: anchor.bottom,
            },
            &entries,
        );
        if let Some(index) = choice.checked_sub(1).filter(|&index| index < KINDS.len()) {
            self.selected_kind.set(index);
            set_text(self.kind, &format!("Event type: {}", KINDS[index]));
            unsafe {
                let _ = InvalidateRect(Some(self.kind), None, false);
            }
        }
    }

    pub fn draw_kind(&self, item: &DRAWITEMSTRUCT) -> bool {
        let r = item.rcItem;
        let bounds = [r.left, r.top, r.right, r.bottom];
        let dc = item.hDC;
        let paint = CalendarPaint {
            dc,
            high: self.high_contrast.get(),
        };
        if item.CtlID as usize == ENTRY_KIND && item.CtlType == ODT_BUTTON {
            self.paint_behind(item);
            let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
            paint.card(
                bounds,
                24,
                FIELD_FILL,
                if focused {
                    rgb(0, 78, 153)
                } else {
                    rgb(223, 232, 244)
                },
            );
            let label = KINDS[self.selected_kind.get()];
            let y = (r.top + r.bottom) / 2;
            paint.dot(r.left + 13, y, kind_color(label));
            paint.text(
                label,
                [r.left + 24, r.top, r.right - 27, r.bottom],
                13,
                500,
                rgb(31, 44, 62),
                false,
            );
            paint.line(
                [r.right - 20, y - 2],
                [r.right - 16, y + 2],
                rgb(68, 87, 108),
                1,
            );
            paint.line(
                [r.right - 16, y + 2],
                [r.right - 12, y - 2],
                rgb(68, 87, 108),
                1,
            );
            return true;
        }
        if item.CtlType == ODT_BUTTON {
            let id = item.CtlID as usize;
            let provider = id
                .checked_sub(FIRST_PROVIDER)
                .filter(|&index| index < PROVIDERS.len());
            let option = ACTIONS.iter().find(|(_, action, ..)| *action == id);
            let (label, active) = if let Some(index) = provider {
                (
                    PROVIDERS[index].to_owned(),
                    index == self.selected_provider.get(),
                )
            } else if let Some(&(_, _, name, primary, _)) = option {
                let label = if id == CONNECT {
                    format!("Connect {} feed", PROVIDERS[self.source()])
                } else {
                    name.into()
                };
                (label, primary)
            } else {
                return false;
            };
            self.paint_behind(item);
            paint.button(
                &label,
                bounds,
                active || item.itemState.0 & ODS_SELECTED.0 != 0,
            );
            if item.itemState.0 & ODS_FOCUS.0 != 0 {
                // A ring that follows the pill; the system's dotted box does not.
                let color = if active {
                    rgb(255, 255, 255)
                } else {
                    rgb(0, 78, 153)
                };
                unsafe {
                    let pen = CreatePen(PS_SOLID, 1, COLORREF(color));
                    let old_pen = SelectObject(dc, pen.into());
                    let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
                    let round = (r.bottom - r.top - 6).max(2);
                    let _ = RoundRect(
                        dc,
                        r.left + 3,
                        r.top + 3,
                        r.right - 3,
                        r.bottom - 3,
                        round,
                        round,
                    );
                    SelectObject(dc, old_brush);
                    SelectObject(dc, old_pen);
                    let _ = DeleteObject(pen.into());
                }
            }
            return true;
        }
        false
    }

    /// Copies the window's painted surface under an owner-drawn button.
    fn paint_behind(&self, item: &DRAWITEMSTRUCT) {
        let buffer = self.paint_buffer.borrow();
        let Some(buffer) = buffer.as_ref() else {
            return;
        };
        let r = item.rcItem;
        let mut origin = POINT::default();
        unsafe {
            let _ = MapWindowPoints(
                Some(item.hwndItem),
                Some(self.hwnd),
                std::slice::from_mut(&mut origin),
            );
            let _ = BitBlt(
                item.hDC,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(buffer.dc),
                origin.x + r.left,
                origin.y + r.top,
                SRCCOPY,
            );
        }
    }

    pub fn city(&self) -> String {
        read_text(self.city, 80)
    }
    pub fn notice(&self, text: &str) {
        set_text(self.notice, text);
        self.invalidate();
    }
    pub fn selection(&self) -> Option<usize> {
        self.selected_row
            .get()
            .and_then(|row| self.visible_local.borrow().get(row).copied().flatten())
    }

    pub fn redraw(&self, local: &[Entry], remote: &[Vec<Entry>], todos: Vec<(String, bool)>) {
        self.todos.replace(todos);
        let all_dates: HashSet<u32> = local
            .iter()
            .chain(remote.iter().flatten())
            .map(|item| item.date)
            .collect();
        self.event_dates.replace(all_dates);
        let date = self.date();
        let mut entries: Vec<(Option<usize>, &Entry)> = local
            .iter()
            .enumerate()
            .map(|(i, entry)| (Some(i), entry))
            .chain(remote.iter().flatten().map(|entry| (None, entry)))
            .filter(|(_, entry)| entry.date == date)
            .collect();
        entries.sort_by_key(|(_, entry)| (entry.time != "All day", &entry.time, &entry.title));
        self.visible_local
            .replace(entries.iter().map(|(index, _)| *index).collect());
        self.day_entries.replace(
            entries
                .into_iter()
                .map(|(_, entry)| entry.clone())
                .collect(),
        );
        self.first_row.set(0);
        self.selected_row.set(None);
        self.invalidate();
    }
}

impl Drop for Calendar {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.control_font.into());
            let _ = DeleteObject(self.edit_brush.into());
            let _ = DeleteObject(self.dark_edit_brush.into());
        }
    }
}

fn set_text(hwnd: HWND, value: &str) {
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide(value).as_ptr()));
    }
}

fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16)
}

fn inside([left, top, right, bottom]: Bounds, x: i32, y: i32) -> bool {
    (left..right).contains(&x) && (top..bottom).contains(&y)
}

fn kind_color(kind: &str) -> u32 {
    match kind {
        "Renewal" => rgb(139, 65, 197),
        "Payout" => rgb(21, 132, 85),
        "AI limit reset" => rgb(25, 109, 208),
        "Due date" => rgb(196, 104, 15),
        _ => rgb(47, 132, 223),
    }
}

struct CalendarPaint {
    dc: HDC,
    high: bool,
}

impl CalendarPaint {
    fn surface(&self, color: u32) -> u32 {
        if !self.high {
            if crate::theme::is_dark() {
                let palette = crate::theme::Palette::new(false);
                return if color == rgb(0, 78, 153) || color == rgb(230, 242, 255) {
                    palette.selected.0
                } else {
                    palette.card.0
                };
            }
            return color;
        }
        if color == rgb(0, 78, 153) || color == rgb(230, 242, 255) {
            rgb(22, 51, 55)
        } else {
            0
        }
    }

    fn ink(&self, color: u32) -> u32 {
        if self.high || crate::theme::is_dark() {
            rgb(235, 244, 255)
        } else {
            color
        }
    }

    fn card(&self, [left, top, right, bottom]: [i32; 4], radius: i32, fill: u32, stroke: u32) {
        let outline = if self.high && stroke == rgb(0, 78, 153) {
            rgb(143, 247, 231)
        } else if crate::theme::is_dark() && !self.high {
            crate::theme::Palette::new(false).edge.0
        } else {
            self.ink(stroke)
        };
        crate::theme::round(
            self.dc,
            RECT {
                left,
                top,
                right,
                bottom,
            },
            radius,
            COLORREF(self.surface(fill)),
            COLORREF(outline),
            1,
        );
    }

    fn line(&self, from: [i32; 2], to: [i32; 2], color: u32, width: i32) {
        unsafe {
            let pen = CreatePen(PS_SOLID, width, COLORREF(self.ink(color)));
            let old = SelectObject(self.dc, pen.into());
            let _ = MoveToEx(self.dc, from[0], from[1], None);
            let _ = LineTo(self.dc, to[0], to[1]);
            SelectObject(self.dc, old);
            let _ = DeleteObject(pen.into());
        }
    }

    fn chevron(&self, cx: i32, cy: i32, right: bool, color: u32) {
        let dx = if right { 3 } else { -3 };
        self.line([cx - dx, cy - 5], [cx + dx, cy], color, 2);
        self.line([cx + dx, cy], [cx - dx, cy + 5], color, 2);
    }

    fn calendar_glyph(&self, cx: i32, cy: i32) {
        self.card(
            [cx - 7, cy - 7, cx + 7, cy + 7],
            2,
            rgb(0, 78, 153),
            rgb(255, 255, 255),
        );
        self.line([cx - 6, cy - 2], [cx + 6, cy - 2], rgb(255, 255, 255), 1);
        for dx in [-3, 1, 4] {
            for dy in [1, 4] {
                self.card(
                    [cx + dx - 1, cy + dy - 1, cx + dx, cy + dy],
                    0,
                    rgb(255, 255, 255),
                    rgb(255, 255, 255),
                );
            }
        }
    }

    fn text(
        &self,
        value: &str,
        [left, top, right, bottom]: [i32; 4],
        size: i32,
        weight: i32,
        color: u32,
        center: bool,
    ) {
        let mut content = wide(value);
        let length = content.len().saturating_sub(1);
        let mut bounds = RECT {
            left,
            top,
            right,
            bottom,
        };
        unsafe {
            let font = crate::theme::font(-size, weight);
            let old = SelectObject(self.dc, font.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, COLORREF(self.ink(color)));
            let mut flags = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
            if center {
                flags |= DT_CENTER;
            }
            crate::theme::draw_text(self.dc, &mut content[..length], &mut bounds, flags);
            SelectObject(self.dc, old);
            let _ = DeleteObject(font.into());
        }
    }

    fn heading(&self, value: &str, x: i32, y: i32, size: i32, color: u32) {
        self.text(
            value,
            [x, y, x + 560, y + size + 8],
            size,
            600,
            color,
            false,
        );
    }

    fn centered(&self, value: &str, bounds: [i32; 4], size: i32, color: u32, bold: bool) {
        self.text(
            value,
            bounds,
            size,
            if bold { 650 } else { 450 },
            color,
            true,
        );
    }

    fn button(&self, label: &str, [left, top, right, bottom]: [i32; 4], primary: bool) {
        let fill = if primary {
            rgb(0, 78, 153)
        } else {
            rgb(246, 249, 253)
        };
        let edge = if primary {
            rgb(0, 78, 153)
        } else {
            rgb(222, 232, 245)
        };
        let ink = if primary {
            rgb(255, 255, 255)
        } else {
            rgb(58, 75, 98)
        };
        self.card([left, top, right, bottom], bottom - top, fill, edge);
        self.centered(
            label,
            [left + 5, top + 2, right - 5, bottom - 2],
            13,
            ink,
            true,
        );
    }

    /// A card of the month view, in the theme's own colours.
    fn panel(&self, bounds: Bounds, radius: i32) {
        let palette = crate::theme::Palette::new(self.high);
        self.tile_edged(bounds, radius, palette.card, palette.edge);
    }

    fn tile(&self, bounds: Bounds, radius: i32, fill: COLORREF) {
        self.tile_edged(bounds, radius, fill, fill);
    }

    fn tile_edged(
        &self,
        [left, top, right, bottom]: Bounds,
        radius: i32,
        fill: COLORREF,
        edge: COLORREF,
    ) {
        crate::theme::round(
            self.dc,
            RECT {
                left,
                top,
                right,
                bottom,
            },
            radius,
            fill,
            edge,
            1,
        );
    }

    fn label(
        &self,
        value: &str,
        [left, top, right, bottom]: Bounds,
        size: i32,
        weight: i32,
        color: COLORREF,
        align: DRAW_TEXT_FORMAT,
    ) {
        let mut content = wide(value);
        let length = content.len().saturating_sub(1);
        let mut bounds = RECT {
            left,
            top,
            right,
            bottom,
        };
        unsafe {
            let font = crate::theme::font(-size, weight);
            let old = SelectObject(self.dc, font.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, color);
            crate::theme::draw_text(
                self.dc,
                &mut content[..length],
                &mut bounds,
                align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            let _ = DeleteObject(font.into());
        }
    }

    /// A line in exactly this colour.
    fn stroke(&self, from: [i32; 2], to: [i32; 2], color: u32, width: i32) {
        unsafe {
            let pen = CreatePen(PS_SOLID, width, COLORREF(color));
            let old = SelectObject(self.dc, pen.into());
            let _ = MoveToEx(self.dc, from[0], from[1], None);
            let _ = LineTo(self.dc, to[0], to[1]);
            SelectObject(self.dc, old);
            let _ = DeleteObject(pen.into());
        }
    }

    fn cross(&self, x: i32, y: i32, color: u32) {
        self.stroke([x - 5, y - 5], [x + 6, y + 6], color, 2);
        self.stroke([x + 5, y - 5], [x - 6, y + 6], color, 2);
    }

    fn dot(&self, x: i32, y: i32, color: u32) {
        unsafe {
            let brush =
                CreateSolidBrush(COLORREF(if self.high { rgb(143, 247, 231) } else { color }));
            let old = SelectObject(self.dc, brush.into());
            let _ = Ellipse(self.dc, x - 3, y - 3, x + 3, y + 3);
            SelectObject(self.dc, old);
            let _ = DeleteObject(brush.into());
        }
    }
}

const DAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

fn today() -> u32 {
    let now = unsafe { GetLocalTime() };
    u32::from(now.wYear) * 10000 + u32::from(now.wMonth) * 100 + u32::from(now.wDay)
}

/// The date `days` after this one.
fn later(date: u32, days: i32) -> u32 {
    let (year, month, day) = normalize_date(
        (date / 10000) as i32,
        (date / 100 % 100) as i32,
        (date % 100) as i32 + days,
    );
    year as u32 * 10000 + month * 100 + day
}

fn next_day(date: u32) -> u32 {
    later(date, 1)
}

/// Which of the seven columns, Monday first, holds the first of the month.
fn first_column(year: i32, month: u32) -> i32 {
    (weekday(year, month, 1) as i32 + 6) % 7
}

/// Takes the day and the time out of a line such as "Dentist tomorrow 15:00",
/// leaving the title. A weekday means the next one, today included.
fn quick_entry(line: &str, today: u32, chosen: u32) -> (String, u32, String) {
    let mut date = chosen;
    let mut time = "All day".to_owned();
    let mut title = Vec::new();
    for word in line.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        let clock = word.split_once(':').and_then(|(hour, minute)| {
            let (h, m) = (hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?);
            (h < 24 && m < 60 && minute.len() == 2).then(|| format!("{h:02}:{m:02}"))
        });
        if let Some(clock) = clock {
            time = clock;
        } else if lower == "today" {
            date = today;
        } else if lower == "tomorrow" {
            date = next_day(today);
        } else if let Some(wanted) = DAY_NAMES
            .iter()
            .position(|name| name.eq_ignore_ascii_case(word))
        {
            let now = weekday((today / 10000) as i32, today / 100 % 100, today % 100);
            date = later(today, (wanted as i32 - now as i32).rem_euclid(7));
        } else {
            title.push(word);
        }
    }
    (title.join(" "), date, time)
}

fn days_in_month(year: i32, month: u32) -> i32 {
    match month {
        2 if year % 400 == 0 || (year % 4 == 0 && year % 100 != 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn normalize_date(mut year: i32, mut month: i32, mut day: i32) -> (i32, u32, u32) {
    while month < 1 {
        month += 12;
        year -= 1;
    }
    while month > 12 {
        month -= 12;
        year += 1;
    }
    while day < 1 {
        month -= 1;
        if month < 1 {
            month = 12;
            year -= 1;
        }
        day += days_in_month(year, month as u32);
    }
    while day > days_in_month(year, month as u32) {
        day -= days_in_month(year, month as u32);
        month += 1;
        if month > 12 {
            month = 1;
            year += 1;
        }
    }
    (year, month as u32, day as u32)
}

fn weekday(year: i32, month: u32, day: u32) -> u32 {
    let offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let month = month.clamp(1, 12);
    let mut year = year;
    if month < 3 {
        year -= 1;
    }
    (year + year / 4 - year / 100 + year / 400 + offsets[(month - 1) as usize] + day as i32)
        .rem_euclid(7) as u32
}

fn month_name(month: u32) -> &'static str {
    [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ]
    .get(month.saturating_sub(1) as usize)
    .copied()
    .unwrap_or("Month")
}

fn read_text(hwnd: HWND, limit: usize) -> String {
    let mut value = vec![0; limit + 1];
    let len = unsafe { GetWindowTextW(hwnd, &mut value) }.max(0) as usize;
    String::from_utf16_lossy(&value[..len]).trim().to_owned()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_quick_line_gives_a_title_a_day_and_a_time() {
        let read = |line| quick_entry(line, 20261228, 20261205);
        assert_eq!(
            read("Dentist tomorrow 15:00"),
            ("Dentist".into(), 20261229, "15:00".into())
        );
        assert_eq!(read("Swim"), ("Swim".into(), 20261205, "All day".into()));
        assert_eq!(
            read("Call the bank friday 9:05"),
            ("Call the bank".into(), 20270101, "09:05".into())
        );
        assert_eq!(read("Room 3:7").0, "Room 3:7");
        assert_eq!(first_column(2026, 12), 1);
    }

    #[test]
    fn reads_folded_all_day_and_timed_entries() {
        let rows = parse_calendar(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261205\r\nSUMMARY:Plan \\, testi\r\n ng\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261205T083000Z\r\nSUMMARY:Timed\r\nEND:VEVENT\r\nEND:VCALENDAR",
            "Google",
            Date::new(2026, 12, 5).unwrap(),
        ).unwrap();
        assert_eq!(
            (rows[0].date, rows[0].title.as_str(), rows[0].time.as_str()),
            (20261205, "Plan , testing", "All day")
        );
        assert_eq!(rows[1].title, "Timed");
        assert_eq!(rows[1].time.len(), 5);
    }
    #[test]
    fn expands_recurring_days_and_applies_exclusions_and_moved_instances() {
        let text = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:standup\nDTSTART:20261207T100000\n",
            "SUMMARY:Standup\nRRULE:FREQ=WEEKLY;COUNT=4\nEXDATE:20261214T100000\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:standup\nRECURRENCE-ID:20261221T100000\n",
            "DTSTART:20261222T110000\nEND:VEVENT\nEND:VCALENDAR"
        );
        let mut rows = parse_calendar(text, "Other", Date::new(2026, 12, 7).unwrap()).unwrap();
        rows.sort_by_key(|entry| entry.date);
        let dates: Vec<_> = rows
            .iter()
            .map(|entry| (entry.date, entry.time.as_str(), entry.title.as_str()))
            .collect();
        assert_eq!(
            dates,
            [
                (20261207, "10:00", "Standup"),
                (20261222, "11:00", "Standup"),
                (20261228, "10:00", "Standup")
            ]
        );
    }

    #[test]
    fn expands_daily_rules_with_interval_count_until_and_exdate() {
        let counted = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART:20260301T090000\n",
            "SUMMARY:Check-in\n",
            "RRULE:FREQ=DAILY;INTERVAL=2;COUNT=4\n",
            "EXDATE:20260303T090000\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(counted, "Google", Date::new(2026, 3, 1).unwrap()).unwrap();
        let actual: Vec<_> = rows
            .iter()
            .map(|entry| (entry.date, entry.time.as_str()))
            .collect();
        assert_eq!(
            actual,
            [
                (20260301, "09:00"),
                (20260305, "09:00"),
                (20260307, "09:00"),
            ]
        );

        let all_day = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20260301\n",
            "SUMMARY:Sprint\n",
            "RRULE:FREQ=DAILY;UNTIL=20260304\n",
            "EXDATE;VALUE=DATE:20260302\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(all_day, "Google", Date::new(2026, 3, 1).unwrap()).unwrap();
        let actual: Vec<_> = rows
            .iter()
            .map(|entry| (entry.date, entry.time.as_str()))
            .collect();
        assert_eq!(
            actual,
            [
                (20260301, "All day"),
                (20260303, "All day"),
                (20260304, "All day"),
            ]
        );
    }

    #[test]
    fn expands_weekly_rules_with_interval_byday_until_and_exdate() {
        let text = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART:20260105T083000\n",
            "SUMMARY:Sync\n",
            "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE,FR;COUNT=5\n",
            "EXDATE:20260109T083000\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(text, "Outlook", Date::new(2026, 1, 5).unwrap()).unwrap();
        let actual: Vec<_> = rows
            .iter()
            .map(|entry| (entry.date, entry.time.as_str()))
            .collect();
        assert_eq!(
            actual,
            [
                (20260105, "08:30"),
                (20260107, "08:30"),
                (20260119, "08:30"),
                (20260121, "08:30"),
            ]
        );

        let all_day = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20260105\n",
            "SUMMARY:Office day\n",
            "RRULE:FREQ=WEEKLY;BYDAY=MO,FR;UNTIL=20260116\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(all_day, "Outlook", Date::new(2026, 1, 5).unwrap()).unwrap();
        let dates: Vec<_> = rows.iter().map(|entry| entry.date).collect();
        assert_eq!(dates, [20260105, 20260109, 20260112, 20260116]);
        assert!(rows.iter().all(|entry| entry.time == "All day"));
    }

    #[test]
    fn expands_monthly_rules_for_month_ends_leap_february_and_byday() {
        let day_31 = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20260131\n",
            "SUMMARY:Month end 31\n",
            "RRULE:FREQ=MONTHLY;COUNT=4\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(day_31, "iCloud", Date::new(2026, 1, 31).unwrap()).unwrap();
        let dates: Vec<_> = rows.iter().map(|entry| entry.date).collect();
        assert_eq!(dates, [20260131, 20260331, 20260531, 20260731]);
        assert!(rows.iter().all(|entry| entry.time == "All day"));

        let last_day_non_leap = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20260131\n",
            "SUMMARY:Billing\n",
            "RRULE:FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=4\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows =
            parse_calendar(last_day_non_leap, "iCloud", Date::new(2026, 1, 31).unwrap()).unwrap();
        let dates: Vec<_> = rows.iter().map(|entry| entry.date).collect();
        assert_eq!(dates, [20260131, 20260228, 20260331, 20260430]);

        let last_day_leap = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20240131\n",
            "SUMMARY:Leap billing\n",
            "RRULE:FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=3\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows =
            parse_calendar(last_day_leap, "iCloud", Date::new(2024, 1, 31).unwrap()).unwrap();
        let dates: Vec<_> = rows.iter().map(|entry| entry.date).collect();
        assert_eq!(dates, [20240131, 20240229, 20240331]);

        let last_friday = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART:20260130T150000\n",
            "SUMMARY:Retro\n",
            "RRULE:FREQ=MONTHLY;BYDAY=-1FR;COUNT=3\n",
            "EXDATE:20260227T150000\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(last_friday, "Google", Date::new(2026, 1, 30).unwrap()).unwrap();
        let actual: Vec<_> = rows
            .iter()
            .map(|entry| (entry.date, entry.time.as_str()))
            .collect();
        assert_eq!(actual, [(20260130, "15:00"), (20260327, "15:00")]);
    }

    #[test]
    fn expands_yearly_rules_for_leap_days_interval_until_and_byday() {
        let leap_day = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20240229\n",
            "SUMMARY:Leap day\n",
            "RRULE:FREQ=YEARLY;COUNT=2\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let first_window =
            parse_calendar(leap_day, "Other", Date::new(2024, 2, 29).unwrap()).unwrap();
        assert_eq!(
            first_window.iter().map(|e| e.date).collect::<Vec<_>>(),
            [20240229]
        );
        let next_window =
            parse_calendar(leap_day, "Other", Date::new(2026, 12, 1).unwrap()).unwrap();
        assert_eq!(
            next_window.iter().map(|e| e.date).collect::<Vec<_>>(),
            [20280229]
        );
        assert_eq!(next_window[0].time, "All day");

        let interval_until = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20250615\n",
            "SUMMARY:Biennial\n",
            "RRULE:FREQ=YEARLY;INTERVAL=2;UNTIL=20270615\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows =
            parse_calendar(interval_until, "Other", Date::new(2026, 6, 15).unwrap()).unwrap();
        assert_eq!(
            rows.iter().map(|e| e.date).collect::<Vec<_>>(),
            [20250615, 20270615]
        );

        let until_cutoff = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20250615\n",
            "SUMMARY:Biennial\n",
            "RRULE:FREQ=YEARLY;INTERVAL=2;UNTIL=20270614\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(until_cutoff, "Other", Date::new(2026, 6, 15).unwrap()).unwrap();
        assert_eq!(rows.iter().map(|e| e.date).collect::<Vec<_>>(), [20250615]);

        let byday = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
            "DTSTART;VALUE=DATE:20261126\n",
            "SUMMARY:Holiday\n",
            "RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;COUNT=2\n",
            "END:VEVENT\nEND:VCALENDAR"
        );
        let rows = parse_calendar(byday, "Other", Date::new(2026, 11, 26).unwrap()).unwrap();
        assert_eq!(
            rows.iter().map(|e| e.date).collect::<Vec<_>>(),
            [20261126, 20271125]
        );
        assert!(rows.iter().all(|entry| entry.time == "All day"));
    }

    #[test]
    fn days_in_month_and_normalize_date_handle_rollover_underflow_and_leap_years() {
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2026, 4), 30);
        assert_eq!(days_in_month(2026, 12), 31);

        // December to January rollover (by month and by day).
        assert_eq!(normalize_date(2026, 13, 15), (2027, 1, 15));
        assert_eq!(normalize_date(2026, 12, 32), (2027, 1, 1));
        assert_eq!(normalize_date(2026, 12, 65), (2027, 2, 3));

        // Month and day underflow across year and leap/non-leap February boundaries.
        assert_eq!(normalize_date(2026, 0, 15), (2025, 12, 15));
        assert_eq!(normalize_date(2026, -11, 5), (2025, 1, 5));
        assert_eq!(normalize_date(2026, 1, 0), (2025, 12, 31));
        assert_eq!(normalize_date(2024, 3, 0), (2024, 2, 29));
        assert_eq!(normalize_date(2026, 3, 0), (2026, 2, 28));

        assert_eq!(weekday(2026, 12, 18), 5);
    }

    #[test]
    fn adding_removing_and_sorting_events_on_a_day() {
        let feed = concat!(
            "BEGIN:VCALENDAR\n",
            "BEGIN:VEVENT\nDTSTART:20261218T143000\nSUMMARY:Design review\nEND:VEVENT\n",
            "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261218\nSUMMARY:Release freeze\nEND:VEVENT\n",
            "BEGIN:VEVENT\nDTSTART:20261218T090000\nSUMMARY:Standup\nEND:VEVENT\n",
            "BEGIN:VEVENT\nDTSTART:20261218T090000\nSUMMARY:Cancelled sync\nSTATUS:CANCELLED\nEND:VEVENT\n",
            "BEGIN:VEVENT\nDTSTART:20261219T100000\nSUMMARY:Next day\nEND:VEVENT\n",
            "END:VCALENDAR"
        );
        let mut entries = parse_calendar(feed, "Google", Date::new(2026, 12, 18).unwrap()).unwrap();
        // Add a local entry on the same day at 09:00 that sorts alphabetically before "Standup".
        entries.push(Entry {
            date: 20261218,
            time: "09:00".into(),
            title: "Breakfast".into(),
            kind: "Event".into(),
        });

        let mut day: Vec<_> = entries
            .iter()
            .filter(|entry| entry.date == 20261218)
            .cloned()
            .collect();
        day.sort_by(|a, b| {
            (a.time != "All day", &a.time, &a.title).cmp(&(b.time != "All day", &b.time, &b.title))
        });
        let ordered: Vec<_> = day
            .iter()
            .map(|entry| (entry.time.as_str(), entry.title.as_str()))
            .collect();
        assert_eq!(
            ordered,
            [
                ("All day", "Release freeze"),
                ("09:00", "Breakfast"),
                ("09:00", "Standup"),
                ("14:30", "Design review"),
            ]
        );

        // Removing an event drops only that entry.
        day.retain(|entry| entry.title != "Breakfast");
        assert_eq!(day.len(), 3);
        assert!(day.iter().all(|entry| entry.title != "Breakfast"));
    }

    #[test]
    fn malformed_event_times_are_rejected_without_dropping_valid_events() {
        let only_bad = concat!(
            "BEGIN:VCALENDAR\n",
            "BEGIN:VEVENT\nDTSTART:20261218T259900\nSUMMARY:Invalid hour\nEND:VEVENT\n",
            "BEGIN:VEVENT\nDTSTART:not-a-timestamp\nSUMMARY:Garbage\nEND:VEVENT\n",
            "END:VCALENDAR"
        );
        let err = parse_calendar(only_bad, "Other", Date::new(2026, 12, 18).unwrap())
            .err()
            .unwrap();
        assert_eq!(
            err,
            "The feed contains calendar events GlassDrift could not read."
        );

        let mixed = concat!(
            "BEGIN:VCALENDAR\n",
            "BEGIN:VEVENT\nDTSTART:20261218T126000\nSUMMARY:Bad minute\nEND:VEVENT\n",
            "BEGIN:VEVENT\nDTSTART:20261218T093000\nSUMMARY:Valid\nEND:VEVENT\n",
            "END:VCALENDAR"
        );
        let rows = parse_calendar(mixed, "Other", Date::new(2026, 12, 18).unwrap()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Valid");
        assert_eq!(rows[0].time, "09:30");
    }

    #[test]
    fn feed_entries_from_past_dates_preserve_single_events_and_window_recurrences() {
        let feed = concat!(
            "BEGIN:VCALENDAR\n",
            "BEGIN:VEVENT\nDTSTART:20200510T081500\nSUMMARY:Past one-off\nEND:VEVENT\n",
            "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20200615\nSUMMARY:Annual past\n",
            "RRULE:FREQ=YEARLY\nEND:VEVENT\n",
            "END:VCALENDAR"
        );
        let rows = parse_calendar(feed, "iCloud", Date::new(2026, 12, 18).unwrap()).unwrap();

        let one_off: Vec<_> = rows
            .iter()
            .filter(|entry| entry.title == "Past one-off")
            .collect();
        assert_eq!(one_off.len(), 1);
        assert_eq!(one_off[0].date, 20200510);
        assert_eq!(one_off[0].time, "08:15");

        let annual: Vec<_> = rows
            .iter()
            .filter(|entry| entry.title == "Annual past")
            .map(|entry| entry.date)
            .collect();
        // Recurrence window for 2026-12-18 is [2025-12-17, 2028-12-18).
        assert_eq!(annual, [20260615, 20270615, 20280615]);
    }

    #[test]
    #[ignore = "renders the README calendar from synthetic data; run with --test-threads=1"]
    fn render_readme_calendar() {
        crate::theme::register_fonts();
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        crate::theme::set_accent("#f472b6");
        crate::theme::configure(
            crate::settings::Appearance::Dark,
            crate::settings::GlassFinish::Liquid,
        );
        unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        let instance = unsafe {
            windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                .unwrap()
                .into()
        };
        let calendar = Calendar::new(instance, Some(proc)).unwrap();
        calendar.selected_date.set(20261229);
        calendar.month_view.set((2026, 12));
        let entry = |date, time: &str, title: &str, kind: &str| Entry {
            date,
            time: time.into(),
            title: title.into(),
            kind: kind.into(),
        };
        calendar.redraw(
            &[
                entry(20261229, "08:00", "Swim", "Event"),
                entry(20261229, "12:15", "glassdrift sync", "Event"),
                entry(20261229, "21:00", "Domain renewal", "Renewal"),
                entry(20261209, "09:00", "Review", "Event"),
                entry(20261216, "09:00", "Payout", "Payout"),
                entry(20261231, "All day", "Release", "Due date"),
            ],
            &[],
            vec![
                ("Order coffee".into(), false),
                ("Fix the bike".into(), false),
                ("Ship the glass".into(), true),
            ],
        );
        let size = [CALENDAR_WIDTH, CALENDAR_HEIGHT];
        let canvas = [size[0] + 80, size[1] + 60];
        let mut behind = crate::dock::Dib::new(size[0], size[1]).unwrap();
        crate::glass::stage::glass(&mut behind, [40, 30], canvas, 24.0);
        calendar.glass.borrow_mut().show_image(behind);
        let mut buffer = crate::dock::Dib::new(size[0], size[1]).unwrap();
        calendar.paint_contents(buffer.dc);
        let paint = CalendarPaint {
            dc: buffer.dc,
            high: false,
        };
        let down = |[left, top, right, bottom]: Bounds| {
            [left, top + CHROME_HEIGHT, right, bottom + CHROME_HEIGHT]
        };
        for (bounds, _, label, primary, setup) in ACTIONS {
            if !setup {
                paint.button(label, down(bounds), primary);
            }
        }
        paint.button("Event", down(KIND_FIELD), false);
        paint.label(
            "Dentist tomorrow 15:00",
            down([48, TITLE_FIELD[1], TITLE_FIELD[2], TITLE_FIELD[3]]),
            14,
            400,
            crate::theme::Palette::new(false).muted,
            DT_LEFT,
        );
        crate::glass::stage::save(
            &folder.join("readme-calendar.png"),
            buffer.pixels(),
            size,
            [40, 30],
            canvas,
            24.0,
        );
    }
}
