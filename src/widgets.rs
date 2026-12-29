use crate::agenda::Entry;
use crate::apps::{self, App, Target};
use crate::resource_data::Reading;
use crate::social::{self, Lookup, Provider};
use crate::status::{Battery, Weather};
use crate::widget_data::{
    self, DataResult, LocalContext, LocalProbe, clocks::DateTimeParts, productivity, system,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
    SystemTimeToTzSpecificLocalTimeEx,
};

fn week_days(today: SYSTEMTIME) -> [u8; 7] {
    fn month_days(year: u16, month: u16) -> u16 {
        match month {
            2 => {
                28 + u16::from(
                    year.is_multiple_of(4)
                        && (!year.is_multiple_of(100) || year.is_multiple_of(400)),
                )
            }
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
    let previous_month_days = if today.wMonth == 1 {
        31
    } else {
        month_days(today.wYear, today.wMonth - 1)
    };
    let current_month_days = month_days(today.wYear, today.wMonth) as i16;
    std::array::from_fn(|index| {
        let day = today.wDay as i16 + index as i16 - today.wDayOfWeek as i16;
        if day <= 0 {
            (previous_month_days as i16 + day) as u8
        } else if day > current_month_days {
            (day - current_month_days) as u8
        } else {
            day as u8
        }
    })
}

pub const DEFAULT_WORLD_CLOCKS: [(&str, &str); 3] = [
    ("KTM", "Nepal Standard Time"),
    ("LON", "GMT Standard Time"),
    ("TYO", "Tokyo Standard Time"),
];

pub fn default_world_labels() -> [String; 3] {
    [
        DEFAULT_WORLD_CLOCKS[0].0.into(),
        DEFAULT_WORLD_CLOCKS[1].0.into(),
        DEFAULT_WORLD_CLOCKS[2].0.into(),
    ]
}

fn resolve_timezone(key_name: &str) -> Option<DYNAMIC_TIME_ZONE_INFORMATION> {
    for index in 0.. {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        if unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } != 0 {
            break;
        }
        let key = zone
            .TimeZoneKeyName
            .split(|&unit| unit == 0)
            .next()
            .unwrap_or_default();
        if key_name.encode_utf16().eq(key.iter().copied()) {
            return Some(zone);
        }
    }
    None
}

fn world_times() -> [Option<(u8, u8)>; 3] {
    static ZONES: std::sync::OnceLock<[Option<DYNAMIC_TIME_ZONE_INFORMATION>; 3]> =
        std::sync::OnceLock::new();
    let zones = ZONES.get_or_init(|| {
        [
            resolve_timezone(DEFAULT_WORLD_CLOCKS[0].1),
            resolve_timezone(DEFAULT_WORLD_CLOCKS[1].1),
            resolve_timezone(DEFAULT_WORLD_CLOCKS[2].1),
        ]
    });
    let utc = unsafe { GetSystemTime() };
    zones.each_ref().map(|zone| {
        let mut local = SYSTEMTIME::default();
        unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(zone.as_ref()?), &utc, &mut local) }
            .ok()?;
        Some((local.wHour as u8, local.wMinute as u8))
    })
}

/// Computes local times and display labels for up to 3 custom world clocks,
/// falling back to the default KTM / LON / TYO list for unspecified slots.
pub fn world_times_for(
    custom: &[crate::settings::WorldClock],
) -> ([String; 3], [Option<(u8, u8)>; 3]) {
    if custom.is_empty() {
        return (default_world_labels(), world_times());
    }
    let mut labels = default_world_labels();
    let utc = unsafe { GetSystemTime() };
    let mut times = [None; 3];
    for (i, slot) in times.iter_mut().enumerate() {
        let (label, tz_key) = custom
            .get(i)
            .map(|c| (c.label.as_str(), c.timezone.as_str()))
            .unwrap_or(DEFAULT_WORLD_CLOCKS[i]);
        labels[i] = label.trim().to_string();
        if let Some(zone) = resolve_timezone(tz_key.trim()) {
            let mut local = SYSTEMTIME::default();
            if unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&zone), &utc, &mut local) }.is_ok() {
                *slot = Some((local.wHour as u8, local.wMinute as u8));
            }
        }
    }
    (labels, times)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Widget {
    Clock,
    FlipClock,
    WorldClocks,
    WorldTime,
    AnalogClock,
    SegmentClock,
    ClockAndWeather,
    WeekStrip,
    Today,
    Date,
    DayNumber,
    Upcoming,
    DayTimeline,
    Pomodoro,
    Timer,
    Todos,
    Notes,
    Calendar,
    WhatsApp,
    Currency,
    DockWeather,
    WeatherDetails,
    TodayForecast,
    WeatherStatus,
    HourlyWeather,
    SunriseSunset,
    SystemMonitor,
    TopCpu,
    TopRam,
    Language,
    Temperature,
    Cpu,
    Ram,
    Network,
    Battery,
    BatteryRing,
    BatteryCore,
    BatteryDots,
    BatteryGauge,
    QuickToggles,
    Brightness,
    ThemeToggle,
    DoNotDisturb,
    Notifications,
    ShowDesktop,
    Keyboard,
    MonthProgress,
    DayProgress,
    YearProgress,
    NowPlaying,
    AudioOutput,
    Microphone,
    NowPlayingCompact,
    NowPlayingMini,
    NowPlayingBar,
    Stopwatch,
    Tray,
    AiLimits,
    ChatGptUsage,
    CodexUsage,
    ClaudeUsage,
    GeminiUsage,
    CursorUsage,
    GrokUsage,
    DeepSeekBalance,
    OpenCodePlanUsage,
    GlmUsage,
    OpenCodeUsage,
    ClaudePlanUsage,
    ScreenTime,
    NetRevenue,
    Polar,
    PolarChart,
    Stripe,
    StripeChart,
    DodoPayments,
    DodoChart,
    Shopify,
    ShopifyChart,
    LemonSqueezy,
    LemonSqueezyChart,
    Paddle,
    PaddleChart,
    Gumroad,
    GumroadChart,
    GitHubActivity,
    GitHubContributions,
    GitHubNotifications,
    GitHubOverview,
    WallpaperGallery,
    Gmail,
    LeetCodeStats,
    Visitors,
    SearchConsole,
    DataFastChart,
    Plausible,
    Dub,
    Resend,
    Linear,
    Supabase,
    XFollowers,
    TikTok,
    Instagram,
    Facebook,
    YouTube,
    Apps,
    RecentlyOpened,
    RecycleBin,
    Search,
    Commands,
    Storage,
    ScreenshotCapture,
    StockChart,
    StockWatchlist,
    Crypto,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetSize {
    Compact,
    Medium,
    Wide,
}

impl WidgetSize {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Medium, Self::Wide];

    pub fn menu_label(self) -> &'static str {
        match self {
            Self::Compact => "Size: Compact",
            Self::Medium => "Size: Medium",
            Self::Wide => "Size: Wide",
        }
    }

    pub fn slot_width(self) -> f32 {
        match self {
            Self::Compact => 58.0,
            Self::Medium => 164.0,
            Self::Wide => 232.0,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visualizer {
    #[default]
    Bars,
    Stacks,
    Spikes,
    Wave,
    Dots,
    Level,
    Off,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualizerAppearance {
    pub thickness: VisualizerSize,
    pub height: VisualizerSize,
    pub color: VisualizerColor,
    pub outline: bool,
    pub pets: [bool; 3],
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisualizerSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisualizerColor {
    #[default]
    Automatic,
    Blue,
    Violet,
    Green,
    Pink,
    Rainbow,
}

#[derive(Clone, PartialEq)]
pub struct WidgetView {
    pub kind: Widget,
    pub value: String,
    pub active: bool,
    pub visualizer: Visualizer,
    pub visualizer_appearance: VisualizerAppearance,
    pub detail: String,
    pub calendar: Option<std::sync::Arc<social::Calendar>>,
    pub social_summary: [Option<u64>; 3],
    pub media_controls: bool,
    pub media_animation: bool,
    pub media_phase: u16,
    pub media_artist: String,
    pub usage: Option<crate::ai_usage::Report>,
    /// Optional chart series for widgets that report one (finance, stocks, ...).
    pub series: Option<Vec<f64>>,
    pub audio: crate::audio_visualizer::Frame,
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub weekday: u16,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub week_days: [u8; 7],
    pub world_times: [Option<(u8, u8)>; 3],
    pub world_labels: [String; 3],
    pub is_sample: bool,
    pub resources: crate::local_metrics::ResourceUsage,
    pub battery: Battery,
    pub toggles: crate::widget_data::system::QuickTogglesState,
    pub temperature_c: Option<f64>,
    pub brightness: Option<u8>,
    pub light_theme: Option<bool>,
    pub do_not_disturb: Option<bool>,
    pub audio_output_name: String,
    pub audio_output_vol: Option<u8>,
    pub audio_output_muted: bool,
    pub mic_muted: bool,
    pub network_down: Vec<f64>,
    pub network_up: Vec<f64>,
    pub recycle_items: Option<u64>,
    pub lang_code: String,
    pub weather_display: String,
    pub weather_place: String,
    pub weather_condition: String,
    pub pomodoro_focus: bool,
    pub pomodoro_round: u32,
    pub pomodoro_remaining: u32,
    pub pomodoro_total: u32,
    pub pomodoro_running: bool,
    pub timer_remaining: u32,
    pub timer_total: u32,
    pub timer_running: bool,
    pub todos_open: usize,
    pub todos_total: usize,
    pub todos_next: String,
    pub note_title: String,
    pub note_body: String,
    pub screen_hours: [u16; 24],
}

impl Widget {
    pub const ALL: [Self; 115] = [
        Self::AiLimits,
        Self::ScreenTime,
        Self::NetRevenue,
        Self::Polar,
        Self::PolarChart,
        Self::Stripe,
        Self::StripeChart,
        Self::DodoPayments,
        Self::DodoChart,
        Self::Shopify,
        Self::ShopifyChart,
        Self::LemonSqueezy,
        Self::LemonSqueezyChart,
        Self::Paddle,
        Self::PaddleChart,
        Self::Gumroad,
        Self::GumroadChart,
        Self::ChatGptUsage,
        Self::CodexUsage,
        Self::NowPlaying,
        Self::AudioOutput,
        Self::Microphone,
        Self::NowPlayingCompact,
        Self::NowPlayingMini,
        Self::NowPlayingBar,
        Self::GitHubActivity,
        Self::GitHubContributions,
        Self::GitHubNotifications,
        Self::GitHubOverview,
        Self::WallpaperGallery,
        Self::Gmail,
        Self::LeetCodeStats,
        Self::Visitors,
        Self::SearchConsole,
        Self::DataFastChart,
        Self::Plausible,
        Self::Dub,
        Self::Resend,
        Self::Linear,
        Self::Supabase,
        Self::SystemMonitor,
        Self::TopCpu,
        Self::TopRam,
        Self::Language,
        Self::Temperature,
        Self::Cpu,
        Self::Ram,
        Self::Network,
        Self::Battery,
        Self::BatteryRing,
        Self::BatteryCore,
        Self::BatteryDots,
        Self::BatteryGauge,
        Self::QuickToggles,
        Self::Brightness,
        Self::ThemeToggle,
        Self::DoNotDisturb,
        Self::Notifications,
        Self::ShowDesktop,
        Self::Keyboard,
        Self::MonthProgress,
        Self::DayProgress,
        Self::YearProgress,
        Self::XFollowers,
        Self::TikTok,
        Self::Instagram,
        Self::Facebook,
        Self::YouTube,
        Self::Apps,
        Self::RecentlyOpened,
        Self::RecycleBin,
        Self::Search,
        Self::Commands,
        Self::Storage,
        Self::ScreenshotCapture,
        Self::StockChart,
        Self::StockWatchlist,
        Self::Crypto,
        Self::ClaudeUsage,
        Self::GeminiUsage,
        Self::ClaudePlanUsage,
        Self::Clock,
        Self::FlipClock,
        Self::WorldClocks,
        Self::WorldTime,
        Self::AnalogClock,
        Self::SegmentClock,
        Self::ClockAndWeather,
        Self::WeekStrip,
        Self::Today,
        Self::Date,
        Self::DayNumber,
        Self::Upcoming,
        Self::DayTimeline,
        Self::Pomodoro,
        Self::Timer,
        Self::Todos,
        Self::Notes,
        Self::Calendar,
        Self::WhatsApp,
        Self::Currency,
        Self::DockWeather,
        Self::WeatherDetails,
        Self::TodayForecast,
        Self::WeatherStatus,
        Self::HourlyWeather,
        Self::SunriseSunset,
        Self::Stopwatch,
        Self::Tray,
        Self::CursorUsage,
        Self::GrokUsage,
        Self::DeepSeekBalance,
        Self::OpenCodePlanUsage,
        Self::GlmUsage,
        Self::OpenCodeUsage,
    ];

    pub fn uri(self) -> &'static str {
        match self {
            Self::Clock => "glassdrift:widget:clock",
            Self::FlipClock => "glassdrift:widget:flip-clock",
            Self::WorldClocks => "glassdrift:widget:world-clocks",
            Self::WorldTime => "glassdrift:widget:world-time",
            Self::AnalogClock => "glassdrift:widget:analog-clock",
            Self::SegmentClock => "glassdrift:widget:segment-clock",
            Self::ClockAndWeather => "glassdrift:widget:clock-and-weather",
            Self::WeekStrip => "glassdrift:widget:week-strip",
            Self::Today => "glassdrift:widget:today",
            Self::Date => "glassdrift:widget:date",
            Self::DayNumber => "glassdrift:widget:day-number",
            Self::Upcoming => "glassdrift:widget:upcoming",
            Self::DayTimeline => "glassdrift:widget:day-timeline",
            Self::Pomodoro => "glassdrift:widget:pomodoro",
            Self::Timer => "glassdrift:widget:timer",
            Self::Todos => "glassdrift:widget:todos",
            Self::Notes => "glassdrift:widget:notes",
            Self::Calendar => "glassdrift:widget:calendar",
            Self::WhatsApp => "glassdrift:widget:whatsapp",
            Self::Currency => "glassdrift:widget:currency",
            Self::DockWeather => "glassdrift:widget:dock-weather",
            Self::WeatherDetails => "glassdrift:widget:weather-details",
            Self::TodayForecast => "glassdrift:widget:today-forecast",
            Self::WeatherStatus => "glassdrift:widget:weather-status",
            Self::HourlyWeather => "glassdrift:widget:hourly-weather",
            Self::SunriseSunset => "glassdrift:widget:sunrise-sunset",
            Self::SystemMonitor => "glassdrift:widget:system-monitor",
            Self::TopCpu => "glassdrift:widget:top-cpu",
            Self::TopRam => "glassdrift:widget:top-ram",
            Self::Language => "glassdrift:widget:language",
            Self::Temperature => "glassdrift:widget:temperature",
            Self::Cpu => "glassdrift:widget:cpu",
            Self::Ram => "glassdrift:widget:ram",
            Self::Network => "glassdrift:widget:network",
            Self::Battery => "glassdrift:widget:battery",
            Self::BatteryRing => "glassdrift:widget:battery-ring",
            Self::BatteryCore => "glassdrift:widget:battery-core",
            Self::BatteryDots => "glassdrift:widget:battery-dots",
            Self::BatteryGauge => "glassdrift:widget:battery-gauge",
            Self::QuickToggles => "glassdrift:widget:quick-toggles",
            Self::Brightness => "glassdrift:widget:brightness",
            Self::ThemeToggle => "glassdrift:widget:theme-toggle",
            Self::DoNotDisturb => "glassdrift:widget:do-not-disturb",
            Self::Notifications => "glassdrift:widget:notifications",
            Self::ShowDesktop => "glassdrift:widget:show-desktop",
            Self::Keyboard => "glassdrift:widget:keyboard",
            Self::MonthProgress => "glassdrift:widget:month-progress",
            Self::DayProgress => "glassdrift:widget:day-progress",
            Self::YearProgress => "glassdrift:widget:year-progress",
            Self::NowPlaying => "glassdrift:widget:now-playing",
            Self::AudioOutput => "glassdrift:widget:audio-output",
            Self::Microphone => "glassdrift:widget:microphone",
            Self::NowPlayingCompact => "glassdrift:widget:now-playing-compact",
            Self::NowPlayingMini => "glassdrift:widget:now-playing-mini",
            Self::NowPlayingBar => "glassdrift:widget:now-playing-bar",
            Self::Stopwatch => "glassdrift:widget:stopwatch",
            Self::Tray => "glassdrift:widget:tray",
            Self::AiLimits => "glassdrift:widget:ai-limits",
            Self::ChatGptUsage => "glassdrift:widget:chatgpt-usage",
            Self::CodexUsage => "glassdrift:widget:codex-usage",
            Self::ClaudeUsage => "glassdrift:widget:claude-usage",
            Self::GeminiUsage => "glassdrift:widget:gemini-usage",
            Self::CursorUsage => "glassdrift:widget:cursor-usage",
            Self::GrokUsage => "glassdrift:widget:grok-usage",
            Self::DeepSeekBalance => "glassdrift:widget:deepseek-balance",
            Self::OpenCodePlanUsage => "glassdrift:widget:opencode-plan-usage",
            Self::GlmUsage => "glassdrift:widget:glm-usage",
            Self::OpenCodeUsage => "glassdrift:widget:opencode-usage",
            Self::ClaudePlanUsage => "glassdrift:widget:claude-plan-usage",
            Self::ScreenTime => "glassdrift:widget:screen-time",
            Self::NetRevenue => "glassdrift:widget:net-revenue",
            Self::Polar => "glassdrift:widget:polar",
            Self::PolarChart => "glassdrift:widget:polar-chart",
            Self::Stripe => "glassdrift:widget:stripe",
            Self::StripeChart => "glassdrift:widget:stripe-chart",
            Self::DodoPayments => "glassdrift:widget:dodo-payments",
            Self::DodoChart => "glassdrift:widget:dodo-chart",
            Self::Shopify => "glassdrift:widget:shopify",
            Self::ShopifyChart => "glassdrift:widget:shopify-chart",
            Self::LemonSqueezy => "glassdrift:widget:lemon-squeezy",
            Self::LemonSqueezyChart => "glassdrift:widget:lemon-squeezy-chart",
            Self::Paddle => "glassdrift:widget:paddle",
            Self::PaddleChart => "glassdrift:widget:paddle-chart",
            Self::Gumroad => "glassdrift:widget:gumroad",
            Self::GumroadChart => "glassdrift:widget:gumroad-chart",
            Self::GitHubActivity => "glassdrift:widget:github-activity",
            Self::GitHubContributions => "glassdrift:widget:github-contributions",
            Self::GitHubNotifications => "glassdrift:widget:github-notifications",
            Self::GitHubOverview => "glassdrift:widget:github-overview",
            Self::WallpaperGallery => "glassdrift:widget:wallpaper-gallery",
            Self::Gmail => "glassdrift:widget:gmail",
            Self::LeetCodeStats => "glassdrift:widget:leetcode-stats",
            Self::Visitors => "glassdrift:widget:visitors",
            Self::SearchConsole => "glassdrift:widget:search-console",
            Self::DataFastChart => "glassdrift:widget:datafast-chart",
            Self::Plausible => "glassdrift:widget:plausible",
            Self::Dub => "glassdrift:widget:dub",
            Self::Resend => "glassdrift:widget:resend",
            Self::Linear => "glassdrift:widget:linear",
            Self::Supabase => "glassdrift:widget:supabase",
            Self::XFollowers => "glassdrift:widget:x-followers",
            Self::TikTok => "glassdrift:widget:tiktok",
            Self::Instagram => "glassdrift:widget:instagram",
            Self::Facebook => "glassdrift:widget:facebook",
            Self::YouTube => "glassdrift:widget:youtube",
            Self::Apps => "glassdrift:widget:apps",
            Self::RecentlyOpened => "glassdrift:widget:recently-opened",
            Self::RecycleBin => "glassdrift:widget:recycle-bin",
            Self::Search => "glassdrift:widget:search",
            Self::Commands => "glassdrift:widget:commands",
            Self::Storage => "glassdrift:widget:storage",
            Self::ScreenshotCapture => "glassdrift:widget:screenshot-capture",
            Self::StockChart => "glassdrift:widget:stock-chart",
            Self::StockWatchlist => "glassdrift:widget:stock-watchlist",
            Self::Crypto => "glassdrift:widget:crypto",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Clock => "Clock",
            Self::FlipClock => "Flip Clock",
            Self::WorldClocks => "World Clocks",
            Self::WorldTime => "World Time",
            Self::AnalogClock => "Analog Minimal",
            Self::SegmentClock => "Segment Clock",
            Self::ClockAndWeather => "Clock & Weather",
            Self::WeekStrip => "7 Days",
            Self::Today => "Today",
            Self::Date => "Date",
            Self::DayNumber => "Day Number",
            Self::Upcoming => "Upcoming",
            Self::DayTimeline => "Day Timeline",
            Self::Pomodoro => "Pomodoro",
            Self::Timer => "Timer",
            Self::Todos => "Todos",
            Self::Notes => "Notes",
            Self::Calendar => "Calendar",
            Self::WhatsApp => "WhatsApp",
            Self::Currency => "Currency",
            Self::DockWeather => "Weather",
            Self::WeatherDetails => "Weather Details",
            Self::TodayForecast => "Today & Forecast",
            Self::WeatherStatus => "Weather Status",
            Self::HourlyWeather => "Hourly",
            Self::SunriseSunset => "Sunrise & Sunset",
            Self::SystemMonitor => "System Monitor",
            Self::TopCpu => "Top CPU",
            Self::TopRam => "Top RAM",
            Self::Language => "Language",
            Self::Temperature => "Temperature",
            Self::Cpu => "CPU",
            Self::Ram => "RAM",
            Self::Network => "Network",
            Self::Battery => "Battery",
            Self::BatteryRing => "Battery Ring",
            Self::BatteryCore => "Battery Core",
            Self::BatteryDots => "Battery Dots",
            Self::BatteryGauge => "Battery Gauge",
            Self::QuickToggles => "Quick Toggles",
            Self::Brightness => "Brightness",
            Self::ThemeToggle => "Theme Toggle",
            Self::DoNotDisturb => "Do Not Disturb",
            Self::Notifications => "Notifications",
            Self::ShowDesktop => "Show Desktop",
            Self::Keyboard => "Keyboard",
            Self::MonthProgress => "Month Progress",
            Self::DayProgress => "Day Progress",
            Self::YearProgress => "Year Progress",
            Self::NowPlaying => "Now Playing",
            Self::AudioOutput => "Audio Output",
            Self::Microphone => "Microphone",
            Self::NowPlayingCompact => "Now Playing (compact)",
            Self::NowPlayingMini => "Now Playing Mini",
            Self::NowPlayingBar => "Now Playing Bar",
            Self::Stopwatch => "Stopwatch",
            Self::Tray => "Tray",
            Self::AiLimits => "AI Limits",
            Self::ChatGptUsage => "ChatGPT Usage",
            Self::CodexUsage => "Codex Limits",
            Self::ClaudeUsage => "Claude Usage",
            Self::GeminiUsage => "Gemini Usage",
            Self::CursorUsage => "Cursor Usage Preview",
            Self::GrokUsage => "Grok Usage",
            Self::DeepSeekBalance => "DeepSeek Balance",
            Self::OpenCodePlanUsage => "OpenCode Plan Usage",
            Self::GlmUsage => "GLM Usage",
            Self::OpenCodeUsage => "OpenCode Usage",
            Self::ClaudePlanUsage => "Claude Plan Usage",
            Self::ScreenTime => "Screen Time",
            Self::NetRevenue => "Total Revenue",
            Self::Polar => "Polar",
            Self::PolarChart => "Polar Chart",
            Self::Stripe => "Stripe",
            Self::StripeChart => "Stripe Chart",
            Self::DodoPayments => "Dodo Payments",
            Self::DodoChart => "Dodo Chart",
            Self::Shopify => "Shopify",
            Self::ShopifyChart => "Shopify Chart",
            Self::LemonSqueezy => "Lemon Squeezy",
            Self::LemonSqueezyChart => "Lemon Squeezy Chart",
            Self::Paddle => "Paddle",
            Self::PaddleChart => "Paddle Chart",
            Self::Gumroad => "Gumroad",
            Self::GumroadChart => "Gumroad Chart",
            Self::GitHubActivity => "GitHub",
            Self::GitHubContributions => "GitHub Activity",
            Self::GitHubNotifications => "GitHub Notifications",
            Self::GitHubOverview => "GitHub Overview",
            Self::WallpaperGallery => "Wallpaper Gallery",
            Self::Gmail => "Gmail",
            Self::LeetCodeStats => "LeetCode Stats",
            Self::Visitors => "Visitors",
            Self::SearchConsole => "Search Console",
            Self::DataFastChart => "DataFast Chart",
            Self::Plausible => "Plausible",
            Self::Dub => "Dub",
            Self::Resend => "Resend",
            Self::Linear => "Linear",
            Self::Supabase => "Supabase",
            Self::XFollowers => "X Profile",
            Self::TikTok => "TikTok",
            Self::Instagram => "Instagram",
            Self::Facebook => "Facebook",
            Self::YouTube => "YouTube",
            Self::Apps => "Apps",
            Self::RecentlyOpened => "Recently Opened",
            Self::RecycleBin => "Recycle Bin",
            Self::Search => "Search",
            Self::Commands => "Commands",
            Self::Storage => "Storage",
            Self::ScreenshotCapture => "Screenshot Capture",
            Self::StockChart => "Stock Chart",
            Self::StockWatchlist => "Stock Watchlist",
            Self::Crypto => "Crypto",
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            Self::Clock
            | Self::FlipClock
            | Self::WorldClocks
            | Self::WorldTime
            | Self::AnalogClock
            | Self::SegmentClock
            | Self::ClockAndWeather
            | Self::WeekStrip
            | Self::Today
            | Self::Date
            | Self::DayNumber => "Clocks",
            Self::Upcoming
            | Self::DayTimeline
            | Self::ScreenTime
            | Self::Pomodoro
            | Self::Timer
            | Self::Stopwatch
            | Self::Todos
            | Self::Notes
            | Self::Calendar
            | Self::WhatsApp
            | Self::Currency => "Productivity",
            Self::DockWeather
            | Self::WeatherDetails
            | Self::TodayForecast
            | Self::WeatherStatus
            | Self::HourlyWeather
            | Self::SunriseSunset => "Weather",
            Self::SystemMonitor
            | Self::Tray
            | Self::TopCpu
            | Self::TopRam
            | Self::Language
            | Self::Temperature
            | Self::Cpu
            | Self::Ram
            | Self::Network
            | Self::Battery
            | Self::BatteryRing
            | Self::BatteryCore
            | Self::BatteryDots
            | Self::BatteryGauge
            | Self::QuickToggles
            | Self::Brightness
            | Self::ThemeToggle
            | Self::DoNotDisturb
            | Self::Notifications
            | Self::ShowDesktop
            | Self::Keyboard
            | Self::MonthProgress
            | Self::DayProgress
            | Self::YearProgress => "System",
            Self::NowPlaying
            | Self::AudioOutput
            | Self::Microphone
            | Self::NowPlayingCompact
            | Self::NowPlayingMini
            | Self::NowPlayingBar => "Media & Audio",
            Self::NetRevenue
            | Self::Polar
            | Self::PolarChart
            | Self::Stripe
            | Self::StripeChart
            | Self::DodoPayments
            | Self::DodoChart
            | Self::Shopify
            | Self::ShopifyChart
            | Self::LemonSqueezy
            | Self::LemonSqueezyChart
            | Self::Paddle
            | Self::PaddleChart
            | Self::Gumroad
            | Self::GumroadChart => "Finance",
            Self::GitHubActivity
            | Self::GitHubContributions
            | Self::GitHubNotifications
            | Self::GitHubOverview
            | Self::WallpaperGallery
            | Self::Gmail
            | Self::LeetCodeStats => "Online & Mail",
            Self::Visitors
            | Self::SearchConsole
            | Self::DataFastChart
            | Self::Plausible
            | Self::Dub => "Analytics",
            Self::XFollowers | Self::TikTok | Self::Instagram | Self::Facebook | Self::YouTube => {
                "Social"
            }
            Self::Apps
            | Self::RecentlyOpened
            | Self::RecycleBin
            | Self::Search
            | Self::Commands
            | Self::Storage
            | Self::ScreenshotCapture => "Apps & Files",
            Self::StockChart | Self::StockWatchlist | Self::Crypto => "Stocks",
            Self::Resend | Self::Linear | Self::Supabase => "Developer",
            Self::AiLimits
            | Self::ChatGptUsage
            | Self::CodexUsage
            | Self::ClaudeUsage
            | Self::GeminiUsage
            | Self::CursorUsage
            | Self::GrokUsage
            | Self::DeepSeekBalance
            | Self::OpenCodePlanUsage
            | Self::GlmUsage
            | Self::OpenCodeUsage
            | Self::ClaudePlanUsage => "AI",
        }
    }

    /// Widgets whose dedicated tile drawing (and click behaviour) predates the
    /// shared data pipeline; they keep it instead of the generic rows tile.
    pub fn keeps_special_tile(self) -> bool {
        self.social_provider().is_some()
            || matches!(
                self,
                Self::Clock
                    | Self::FlipClock
                    | Self::AnalogClock
                    | Self::WorldClocks
                    | Self::WeekStrip
                    | Self::Today
                    | Self::DayNumber
                    | Self::Upcoming
                    | Self::DockWeather
                    | Self::NowPlaying
                    | Self::SystemMonitor
                    | Self::Tray
                    | Self::Stopwatch
                    | Self::ScreenTime
            )
    }

    pub fn social_provider(self) -> Option<Provider> {
        match self {
            Self::GitHubActivity => Some(Provider::GitHub),
            Self::GitHubContributions => Some(Provider::GitHubContributions),
            Self::GitHubNotifications => Some(Provider::GitHubNotifications),
            Self::GitHubOverview => Some(Provider::GitHubOverview),
            Self::XFollowers => Some(Provider::X),
            Self::Instagram => Some(Provider::Instagram),
            Self::Facebook => Some(Provider::Facebook),
            Self::YouTube => Some(Provider::YouTube),
            _ => None,
        }
    }

    pub fn default_size(self) -> WidgetSize {
        match self {
            Self::GitHubContributions
            | Self::DayTimeline
            | Self::PolarChart
            | Self::StripeChart
            | Self::DodoChart
            | Self::ShopifyChart
            | Self::LemonSqueezyChart
            | Self::PaddleChart
            | Self::GumroadChart
            | Self::NowPlayingBar
            | Self::DataFastChart
            | Self::TodayForecast
            | Self::HourlyWeather
            | Self::StockChart
            | Self::Crypto
            | Self::QuickToggles
            | Self::Temperature
            | Self::Network
            | Self::Calendar
            | Self::WeatherDetails
            | Self::WeatherStatus
            | Self::SunriseSunset
            | Self::WorldClocks
            | Self::WeekStrip
            | Self::Today
            | Self::SegmentClock
            | Self::LeetCodeStats
            | Self::AiLimits
            | Self::ClaudePlanUsage
            | Self::GlmUsage
            | Self::OpenCodePlanUsage => WidgetSize::Wide,
            Self::Tray
            | Self::Language
            | Self::Cpu
            | Self::Ram
            | Self::Battery
            | Self::BatteryRing
            | Self::BatteryCore
            | Self::BatteryDots
            | Self::BatteryGauge
            | Self::ThemeToggle
            | Self::DoNotDisturb
            | Self::Notifications
            | Self::ShowDesktop
            | Self::Keyboard
            | Self::NowPlayingMini
            | Self::WallpaperGallery
            | Self::RecycleBin
            | Self::DayNumber
            | Self::AnalogClock
            | Self::ClockAndWeather => WidgetSize::Compact,
            _ => WidgetSize::Medium,
        }
    }

    pub fn item(self) -> App {
        apps::action(self.name(), self.uri())
    }

    pub fn of(item: &App) -> Option<Self> {
        let Target::Action(uri) = &item.target else {
            return None;
        };
        Self::ALL.into_iter().find(|widget| widget.uri() == uri)
    }
}

/// Brand mark and dark badge fill (high contrast for white ink) for widgets
/// rendered through the shared tile layouts.
pub fn brand(widget: Widget) -> Option<(crate::widget_icons::Icon, [u8; 3])> {
    use crate::widget_icons::Icon;

    if let Some(ai) = crate::ai_usage::appearance(widget) {
        return Some(ai);
    }
    if let Some(provider) = widget.social_provider() {
        return Some(provider.appearance());
    }
    Some(match widget {
        Widget::NetRevenue => (Icon::Dollar, [22, 128, 72]),
        Widget::Stripe | Widget::StripeChart => (Icon::Stripe, [79, 70, 209]),
        Widget::Polar | Widget::PolarChart => (Icon::Snowflake, [28, 92, 184]),
        Widget::DodoPayments | Widget::DodoChart => (Icon::DodoPayments, [28, 122, 82]),
        Widget::Shopify | Widget::ShopifyChart => (Icon::Shopify, [64, 122, 38]),
        Widget::LemonSqueezy | Widget::LemonSqueezyChart => (Icon::LemonSqueezy, [104, 52, 204]),
        Widget::Paddle | Widget::PaddleChart => (Icon::Paddle, [32, 48, 64]),
        Widget::Gumroad | Widget::GumroadChart => (Icon::Gumroad, [186, 48, 120]),

        Widget::Visitors => (Icon::Chart, [188, 94, 24]),
        Widget::SearchConsole => (Icon::GoogleSearchConsole, [38, 102, 188]),
        Widget::DataFastChart => (Icon::Zap, [196, 86, 20]),
        Widget::Plausible => (Icon::Plausible, [76, 78, 204]),
        Widget::Dub => (Icon::Link, [32, 36, 46]),

        Widget::Resend => (Icon::Resend, [24, 26, 32]),
        Widget::Linear => (Icon::Linear, [74, 86, 186]),
        Widget::Supabase => (Icon::Supabase, [24, 128, 84]),

        Widget::WallpaperGallery => (Icon::Image, [58, 102, 168]),
        Widget::Gmail => (Icon::Gmail, [186, 44, 38]),
        Widget::LeetCodeStats => (Icon::LeetCode, [184, 114, 16]),
        Widget::TikTok => (Icon::TikTok, [24, 28, 36]),

        Widget::Calendar => (Icon::Calendar, [38, 104, 196]),
        Widget::WhatsApp => (Icon::WhatsApp, [24, 134, 68]),
        Widget::Currency => (Icon::Coins, [24, 124, 92]),
        Widget::DayTimeline => (Icon::CalendarClock, [48, 102, 174]),
        Widget::Pomodoro => (Icon::Timer, [186, 56, 52]),
        Widget::Timer => (Icon::Hourglass, [178, 104, 28]),
        Widget::Todos => (Icon::ListChecks, [28, 132, 82]),
        Widget::Notes => (Icon::StickyNote, [168, 116, 22]),

        Widget::StockChart => (Icon::TrendingUp, [24, 128, 78]),
        Widget::StockWatchlist => (Icon::ChartCandlestick, [26, 112, 124]),
        Widget::Crypto => (Icon::Bitcoin, [188, 110, 18]),

        Widget::DockWeather | Widget::TodayForecast | Widget::ClockAndWeather => {
            (Icon::CloudSun, [38, 112, 182])
        }
        Widget::WeatherDetails => (Icon::Wind, [36, 114, 146]),
        Widget::WeatherStatus => (Icon::CloudRain, [48, 88, 156]),
        Widget::HourlyWeather => (Icon::Thermometer, [174, 96, 38]),
        Widget::SunriseSunset => (Icon::Sunrise, [186, 98, 24]),

        Widget::Apps => (Icon::AppWindow, [46, 104, 178]),
        Widget::RecentlyOpened => (Icon::FolderClock, [76, 86, 168]),
        Widget::RecycleBin => (Icon::Trash, [138, 56, 62]),
        Widget::Search => (Icon::Search, [48, 108, 184]),
        Widget::Commands => (Icon::Terminal, [38, 44, 56]),
        Widget::Storage => (Icon::HardDrive, [62, 92, 138]),
        Widget::ScreenshotCapture => (Icon::Camera, [104, 66, 168]),

        Widget::TopCpu => (Icon::Activity, [178, 68, 44]),
        Widget::TopRam => (Icon::Layers, [24, 118, 128]),
        Widget::Cpu => (Icon::Cpu, [42, 98, 184]),
        Widget::Ram => (Icon::MemoryStick, [28, 124, 96]),
        Widget::Network => (Icon::Wifi, [44, 112, 178]),
        Widget::Battery => (Icon::Battery, [26, 132, 74]),
        Widget::BatteryRing => (Icon::BatteryCharging, [24, 128, 92]),
        Widget::BatteryCore => (Icon::BatteryMedium, [42, 124, 64]),
        Widget::BatteryDots => (Icon::BatteryFull, [24, 118, 108]),
        Widget::BatteryGauge => (Icon::Gauge, [58, 118, 52]),
        Widget::QuickToggles => (Icon::SlidersHorizontal, [74, 84, 176]),
        Widget::Language => (Icon::Languages, [56, 98, 168]),
        Widget::Keyboard => (Icon::Keyboard, [56, 66, 86]),
        Widget::Temperature => (Icon::Thermometer, [184, 62, 42]),
        Widget::Brightness => (Icon::Sun, [178, 112, 22]),
        Widget::ThemeToggle => (Icon::MoonStar, [76, 62, 152]),
        Widget::DoNotDisturb => (Icon::BellOff, [112, 54, 134]),
        Widget::Notifications => (Icon::Bell, [184, 98, 28]),
        Widget::ShowDesktop => (Icon::Monitor, [52, 86, 136]),
        Widget::DayProgress => (Icon::Hourglass, [42, 110, 172]),
        Widget::MonthProgress => (Icon::Calendar, [76, 86, 178]),
        Widget::YearProgress => (Icon::CalendarRange, [32, 112, 148]),

        Widget::AudioOutput => (Icon::Volume2, [42, 104, 178]),
        Widget::Microphone => (Icon::Mic, [172, 52, 78]),
        Widget::NowPlayingCompact => (Icon::Headphones, [128, 62, 158]),
        Widget::NowPlayingMini => (Icon::Disc3, [146, 54, 132]),
        Widget::NowPlayingBar => (Icon::Media, [96, 66, 168]),

        Widget::WorldTime => (Icon::Globe, [36, 108, 164]),
        Widget::Date => (Icon::Calendar, [58, 92, 174]),
        Widget::SegmentClock => (Icon::Clock, [46, 56, 78]),
        _ => return None,
    })
}

/// Owned copy of everything `LocalContext` borrows, kept up to date from the
/// UI thread without calling slow APIs (see `Ui::refresh_local_inputs`).
pub struct LocalInputs {
    pub probe: LocalProbe,
    pub battery: Battery,
    pub weather: Option<Weather>,
    pub reading: Arc<Reading>,
    pub media: Option<crate::media::Snapshot>,
    pub keyboard: system::KeyboardLocks,
    pub installed_apps: Vec<App>,
    pub pinned_apps: Vec<App>,
    pub recent_apps: Vec<App>,
    pub recent_docs: Vec<App>,
    pub commands: Vec<App>,
    pub calendar: Vec<Entry>,
    pub shortcut_label: String,
    pub pomodoro: productivity::PomodoroState,
    pub timer: productivity::CountdownTimer,
    pub todos: productivity::TodoList,
    pub notes: productivity::NotesState,
    /// Wall-clock mark up to which Pomodoro/Timer have been advanced.
    timer_mark: Option<Instant>,
}

impl Default for LocalInputs {
    fn default() -> Self {
        Self {
            probe: LocalProbe::default(),
            battery: Battery {
                level: None,
                charging: false,
                plugged: true,
            },
            weather: None,
            reading: Arc::new(Reading::default()),
            media: None,
            keyboard: system::KeyboardLocks {
                caps: false,
                num: false,
                scroll: false,
                lang_id: None,
            },
            installed_apps: Vec::new(),
            pinned_apps: Vec::new(),
            recent_apps: Vec::new(),
            recent_docs: Vec::new(),
            commands: Vec::new(),
            calendar: Vec::new(),
            shortcut_label: String::new(),
            pomodoro: productivity::PomodoroState::default(),
            timer: productivity::CountdownTimer::default(),
            todos: productivity::TodoList::default(),
            notes: productivity::NotesState::default(),
            timer_mark: None,
        }
    }
}

impl LocalInputs {
    pub fn context(&self, now: DateTimeParts, utc: DateTimeParts) -> LocalContext<'_> {
        LocalContext {
            now,
            utc,
            battery: self.battery,
            weather: self.weather.as_ref(),
            reading: &self.reading,
            media: self.media.as_ref(),
            audio_output: self.probe.audio_output.as_ref(),
            microphone: self.probe.microphone.as_ref(),
            recycle_bin: self.probe.recycle_bin,
            temperature_c: self.probe.temperature_c,
            brightness_percent: self.probe.brightness_percent,
            light_theme: self.probe.light_theme,
            do_not_disturb: self.probe.do_not_disturb,
            keyboard_locks: self.keyboard,
            installed_apps: &self.installed_apps,
            pinned_apps: &self.pinned_apps,
            recent_apps: &self.recent_apps,
            recent_docs: &self.recent_docs,
            commands: &self.commands,
            shortcut_label: &self.shortcut_label,
            calendar_entries: &self.calendar,
            pomodoro: &self.pomodoro,
            timer: &self.timer,
            todos: &self.todos,
            notes: &self.notes,
        }
    }

    /// Advances the running Pomodoro/Timer by the whole seconds elapsed since
    /// the last call. A state only advances while its widget is pinned.
    /// Returns true when a displayed value changed.
    pub fn tick_timers(&mut self, now: Instant, pomodoro_pinned: bool, timer_pinned: bool) -> bool {
        if !pomodoro_pinned && !timer_pinned {
            self.timer_mark = None;
            return false;
        }
        let mark = *self.timer_mark.get_or_insert(now);
        let whole = now.saturating_duration_since(mark).as_secs();
        if whole == 0 {
            return false;
        }
        self.timer_mark = Some(mark + Duration::from_secs(whole));
        let whole = u32::try_from(whole).unwrap_or(u32::MAX);
        let mut changed = false;
        if pomodoro_pinned && self.pomodoro.running {
            self.pomodoro.tick(whole);
            changed = true;
        }
        if timer_pinned && self.timer.running {
            self.timer.tick(whole);
            changed = true;
        }
        changed
    }

    pub fn timers_running(&self, pomodoro_pinned: bool, timer_pinned: bool) -> bool {
        (pomodoro_pinned && self.pomodoro.running) || (timer_pinned && self.timer.running)
    }
}

#[derive(Default)]
pub struct Widgets {
    started: Option<Instant>,
    elapsed: Duration,
    pub metrics: crate::local_metrics::Metrics,
    pub social: BTreeMap<Provider, Lookup>,
    /// Latest background result per remote widget (see `widget_data::uses_remote`).
    pub data: BTreeMap<Widget, DataResult>,
    pub local: LocalInputs,
    screen_hours: [u16; 24],
}

impl Widgets {
    pub fn toggle_pomodoro(&mut self, now: Instant) {
        self.local.pomodoro.toggle();
        if self.local.pomodoro.running {
            self.local.timer_mark = Some(now);
        }
    }

    pub fn reset_pomodoro(&mut self) {
        self.local.pomodoro.reset();
    }

    pub fn toggle_timer(&mut self, now: Instant) {
        self.local.timer.toggle();
        if self.local.timer.running {
            self.local.timer_mark = Some(now);
        }
    }

    pub fn reset_timer(&mut self) {
        self.local.timer.reset();
    }

    /// Current data for a widget: the latest remote result, or the locally
    /// computed rows. `None` while a remote widget has not loaded yet and for
    /// widgets that keep their own dedicated tile.
    pub fn data_for(&self, widget: Widget) -> Option<DataResult> {
        if let Some(result) = self.data.get(&widget) {
            return Some(result.clone());
        }
        if widget.keeps_special_tile() {
            return None;
        }
        let now = DateTimeParts::from_systemtime(unsafe { GetLocalTime() });
        let utc = DateTimeParts::from_systemtime(unsafe { GetSystemTime() });
        widget_data::compute_local(widget, &self.local.context(now, utc)).map(Ok)
    }

    /// Rows for a widget as a report, for the details dialog.
    pub fn report(&self, widget: Widget) -> Option<crate::ai_usage::Report> {
        self.data_for(widget)
            .map(|result| result.map(|data| data.rows))
    }

    pub fn tick_metrics(&mut self, screen: &mut crate::local_metrics::ScreenTime, track: bool) {
        self.metrics.tick(screen, track);
        self.screen_hours = screen.today();
    }

    pub fn toggle_stopwatch(&mut self) {
        if let Some(started) = self.started.take() {
            self.elapsed += started.elapsed();
        } else {
            self.started = Some(Instant::now());
        }
    }

    pub fn reset_stopwatch(&mut self) {
        self.started = None;
        self.elapsed = Duration::ZERO;
    }

    pub fn running(&self) -> bool {
        self.started.is_some()
    }

    /// What a widget shows: the real reading, or a sample until there is one.
    pub fn view(
        &self,
        widget: Widget,
        visualizer: Visualizer,
        visualizer_appearance: VisualizerAppearance,
    ) -> WidgetView {
        let mut view = self.reading(widget, visualizer, visualizer_appearance);
        crate::widget_data::sample::fill(&mut view);
        view
    }

    /// Only what the system and connected accounts actually report.
    fn reading(
        &self,
        widget: Widget,
        visualizer: Visualizer,
        visualizer_appearance: VisualizerAppearance,
    ) -> WidgetView {
        let time = unsafe { GetLocalTime() };
        let mut active = false;
        let mut detail = String::new();
        let mut media_artist = String::new();
        let mut calendar = None;
        let mut social_summary = [None; 3];
        let (usage, series) = match self.data_for(widget) {
            Some(Ok(data)) => (Some(Ok(data.rows)), data.series),
            Some(Err(error)) => (Some(Err(error)), None),
            None => (None, None),
        };
        let value = match widget {
            Widget::ScreenTime => {
                let minutes = self
                    .screen_hours
                    .iter()
                    .map(|&seconds| u32::from(seconds))
                    .sum::<u32>()
                    / 60;
                if minutes < 60 {
                    format!("{minutes}m")
                } else {
                    format!("{}h {:02}m", minutes / 60, minutes % 60)
                }
            }
            Widget::Clock
            | Widget::FlipClock
            | Widget::AnalogClock
            | Widget::Today
            | Widget::SegmentClock
            | Widget::ClockAndWeather => {
                format!("{:02}:{:02}", time.wHour, time.wMinute)
            }
            Widget::WeekStrip | Widget::DayNumber => time.wDay.to_string(),
            Widget::NowPlaying
            | Widget::NowPlayingCompact
            | Widget::NowPlayingMini
            | Widget::NowPlayingBar => {
                crate::media::snapshot().map_or_else(String::new, |snapshot| {
                    active = snapshot.playing;
                    media_artist = snapshot.artist.trim().to_owned();
                    let title = snapshot.title.trim();
                    if !title.is_empty() {
                        title.into()
                    } else if !media_artist.is_empty() {
                        media_artist.clone()
                    } else {
                        "Unknown track".into()
                    }
                })
            }
            Widget::Stopwatch => {
                let seconds = (self.elapsed
                    + self.started.map_or(Duration::ZERO, |at| at.elapsed()))
                .as_secs();
                active = self.running();
                if seconds < 3600 {
                    format!("{:02}:{:02}", seconds / 60, seconds % 60)
                } else {
                    format!(
                        "{}:{:02}:{:02}",
                        seconds / 3600,
                        (seconds / 60) % 60,
                        seconds % 60
                    )
                }
            }
            _ => widget
                .social_provider()
                .map_or_else(String::new, |provider| {
                    let Some(lookup) = self.social.get(&provider) else {
                        detail = "Click dock widget to connect".into();
                        return "Connect account".into();
                    };
                    match &lookup.result {
                        Some(Ok(profile)) => {
                            calendar = profile.calendar.clone();
                            social_summary = profile.summary;
                            detail = if lookup.manual {
                                format!("{} · manual · {}", profile.label, lookup.handle)
                            } else {
                                format!("{} · {}", profile.label, lookup.handle)
                            };
                            if let Some((value, label)) = profile.detail {
                                detail = format!("{} · {} {}", detail, social::count(value), label);
                            }
                            if calendar.is_some() {
                                profile.count.to_string()
                            } else {
                                social::count(profile.count)
                            }
                        }
                        Some(Err(_)) => {
                            detail = "Click for details".into();
                            "Unavailable".into()
                        }
                        None => {
                            detail = lookup.handle.clone();
                            "Loading…".into()
                        }
                    }
                }),
        };
        let (network_down, network_up) = if widget == Widget::Network {
            let down: Vec<f64> = self
                .local
                .reading
                .history
                .iter()
                .filter_map(|s| s.download.filter(|v| v.is_finite()).map(f64::from))
                .collect();
            let up: Vec<f64> = self
                .local
                .reading
                .history
                .iter()
                .filter_map(|s| s.upload.filter(|v| v.is_finite()).map(f64::from))
                .collect();
            (down, up)
        } else {
            (Vec::new(), Vec::new())
        };
        let audio_out = self.local.probe.audio_output.as_ref();
        let mic = self.local.probe.microphone.as_ref();
        let lang_code = if widget == Widget::Language {
            self.local
                .keyboard
                .lang_id
                .map(|id| {
                    crate::widget_data::system::language_from_lang_id(id)
                        .0
                        .to_owned()
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        let needs_weather_fields = matches!(
            widget,
            Widget::DockWeather
                | Widget::WeatherDetails
                | Widget::TodayForecast
                | Widget::WeatherStatus
                | Widget::WeekStrip
                | Widget::Today
                | Widget::ClockAndWeather
        );
        let (weather_display, weather_place, weather_condition) = if needs_weather_fields {
            self.local
                .weather
                .as_ref()
                .map(|w| (w.display.clone(), w.place.clone(), w.condition.to_owned()))
                .unwrap_or_default()
        } else {
            Default::default()
        };
        let pomodoro_total = match self.local.pomodoro.phase {
            crate::widget_data::productivity::PomodoroPhase::Work => self.local.pomodoro.work_secs,
            crate::widget_data::productivity::PomodoroPhase::Break => {
                self.local.pomodoro.break_secs
            }
        };
        let todos_open = if widget == Widget::Todos {
            self.local.todos.items.iter().filter(|t| !t.done).count()
        } else {
            0
        };
        let todos_next = if widget == Widget::Todos {
            self.local
                .todos
                .items
                .iter()
                .find(|t| !t.done)
                .map(|t| t.text.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let (note_title, note_body) = if widget == Widget::Notes {
            self.local
                .notes
                .entries
                .first()
                .map(|text| {
                    let mut lines = text.lines();
                    let first = lines.next().unwrap_or("").trim().to_owned();
                    let rest = lines.collect::<Vec<_>>().join(" ").trim().to_owned();
                    (first, rest)
                })
                .unwrap_or_default()
        } else {
            Default::default()
        };
        let needs_media_phase =
            (widget == Widget::NowPlaying && active && visualizer_appearance.pets.contains(&true))
                || (matches!(widget, Widget::NowPlayingMini | Widget::NowPlayingBar) && active)
                || (matches!(widget, Widget::Battery | Widget::BatteryRing)
                    && self.local.battery.charging);

        WidgetView {
            kind: widget,
            value,
            active,
            detail,
            calendar,
            social_summary,
            media_controls: true,
            media_animation: false,
            media_phase: if needs_media_phase {
                (time.wSecond % 6) * 1000 + time.wMilliseconds
            } else {
                0
            },
            media_artist,
            usage,
            series,
            visualizer,
            visualizer_appearance,
            audio: if widget == Widget::NowPlaying
                && active
                && (visualizer != Visualizer::Off || visualizer_appearance.pets.contains(&true))
            {
                crate::audio_visualizer::frame()
            } else {
                crate::audio_visualizer::Frame::SILENCE
            },
            year: time.wYear,
            month: time.wMonth,
            day: time.wDay,
            weekday: time.wDayOfWeek,
            hour: time.wHour as u8,
            minute: time.wMinute as u8,
            second: if widget == Widget::Clock {
                time.wSecond as u8
            } else {
                0
            },
            week_days: if widget == Widget::WeekStrip {
                week_days(time)
            } else {
                [0; 7]
            },
            world_times: if widget == Widget::WorldClocks {
                world_times()
            } else {
                [None; 3]
            },
            world_labels: default_world_labels(),
            is_sample: false,
            resources: self.metrics.resources,
            battery: self.local.battery,
            toggles: self.local.probe.quick_toggles,
            temperature_c: self.local.probe.temperature_c,
            brightness: self.local.probe.brightness_percent,
            light_theme: self.local.probe.light_theme,
            do_not_disturb: self.local.probe.do_not_disturb,
            audio_output_name: if widget == Widget::AudioOutput {
                audio_out.map(|a| a.name.clone()).unwrap_or_default()
            } else {
                String::new()
            },
            audio_output_vol: audio_out.map(|a| a.volume_percent),
            audio_output_muted: audio_out.is_some_and(|a| a.muted),
            mic_muted: mic.is_some_and(|m| m.muted),
            network_down,
            network_up,
            recycle_items: self.local.probe.recycle_bin.map(|r| r.items),
            lang_code,
            weather_display,
            weather_place,
            weather_condition,
            pomodoro_focus: self.local.pomodoro.phase
                == crate::widget_data::productivity::PomodoroPhase::Work,
            pomodoro_round: (self.local.pomodoro.completed % 4) + 1,
            pomodoro_remaining: self.local.pomodoro.remaining_secs,
            pomodoro_total,
            pomodoro_running: self.local.pomodoro.running,
            timer_remaining: self.local.timer.remaining_secs,
            timer_total: self.local.timer.duration_secs,
            timer_running: self.local.timer.running,
            todos_open,
            todos_total: self.local.todos.items.len(),
            todos_next,
            note_title,
            note_body,
            screen_hours: self.screen_hours,
        }
    }

    pub fn time_to_minute_ms() -> u32 {
        let time = unsafe { GetLocalTime() };
        60_010u32
            .saturating_sub(u32::from(time.wSecond) * 1000)
            .saturating_sub(u32::from(time.wMilliseconds))
            .max(10)
    }
}

#[cfg(test)]
mod calendar_widget_tests {
    use super::*;

    #[test]
    fn week_strip_crosses_leap_day_and_month_boundary() {
        let march = SYSTEMTIME {
            wYear: 2024,
            wMonth: 3,
            wDay: 1,
            wDayOfWeek: 5,
            ..Default::default()
        };
        assert_eq!(week_days(march), [25, 26, 27, 28, 29, 1, 2]);
    }

    #[test]
    fn windows_resolves_each_world_clock() {
        assert!(
            world_times()
                .iter()
                .all(|time| { time.is_some_and(|(hour, minute)| hour < 24 && minute < 60) })
        );
    }

    #[test]
    fn stopwatch_keeps_hours_in_its_display() {
        let widgets = Widgets {
            elapsed: Duration::from_secs(6_031),
            ..Default::default()
        };
        let view = widgets.view(
            Widget::Stopwatch,
            Visualizer::Off,
            VisualizerAppearance::default(),
        );
        assert_eq!(view.value, "1:40:31");
    }

    fn plain_view(widgets: &Widgets, widget: Widget) -> WidgetView {
        widgets.reading(widget, Visualizer::Off, VisualizerAppearance::default())
    }

    #[test]
    fn samples_stand_in_until_there_is_something_real() {
        use crate::ai_usage::Metric;
        use crate::widget_data::WidgetData;

        let mut widgets = Widgets::default();
        let shown = |widgets: &Widgets| {
            let view = widgets.view(Widget::Stripe, Visualizer::Off, Default::default());
            view.usage.unwrap()
        };
        assert_eq!(shown(&widgets).unwrap()[0].value, "$4,120");
        widgets.data.insert(
            Widget::Stripe,
            Ok(WidgetData::rows(vec![Metric::new(
                "Revenue",
                "$1.00".into(),
                "Today",
            )])),
        );
        assert_eq!(shown(&widgets).unwrap()[0].value, "$1.00");
        // A failure from a connected account is not papered over.
        widgets
            .data
            .insert(Widget::Stripe, Err("Stripe said no.".into()));
        assert_eq!(shown(&widgets), Err("Stripe said no.".into()));
    }

    #[test]
    fn remote_results_feed_usage_and_series_and_errors_pass_through() {
        use crate::ai_usage::Metric;
        use crate::widget_data::WidgetData;

        let mut widgets = Widgets::default();
        assert!(plain_view(&widgets, Widget::Stripe).usage.is_none());

        widgets.data.insert(
            Widget::StripeChart,
            Ok(WidgetData::with_series(
                vec![Metric::new("Revenue", "$1.00".into(), "Today")],
                vec![1.0, 2.0, 3.0],
            )),
        );
        widgets.data.insert(
            Widget::Stripe,
            Err(crate::credentials::CONNECT_MESSAGE.into()),
        );
        let chart = plain_view(&widgets, Widget::StripeChart);
        assert_eq!(chart.usage.unwrap().unwrap()[0].value, "$1.00");
        assert_eq!(chart.series, Some(vec![1.0, 2.0, 3.0]));
        let failed = plain_view(&widgets, Widget::Stripe);
        assert_eq!(
            failed.usage,
            Some(Err(crate::credentials::CONNECT_MESSAGE.into()))
        );
        assert!(failed.series.is_none());
    }

    #[test]
    fn local_widgets_get_rows_but_special_tiles_keep_their_drawing() {
        let mut widgets = Widgets::default();
        widgets.local.todos.add("Ship it");
        let todos = plain_view(&widgets, Widget::Todos);
        assert_eq!(todos.usage.unwrap().unwrap()[0].value, "0/1");

        // Previously generic widgets now report honest rows.
        assert!(plain_view(&widgets, Widget::Cpu).usage.is_some());
        assert!(plain_view(&widgets, Widget::Temperature).usage.is_some());
        assert!(plain_view(&widgets, Widget::DayProgress).usage.is_some());

        // Dedicated tiles are untouched.
        for widget in [Widget::Clock, Widget::Stopwatch, Widget::NowPlaying] {
            assert!(plain_view(&widgets, widget).usage.is_none(), "{widget:?}");
        }
        // Remote widgets without a result stay "loading" (None), never fake rows.
        assert!(plain_view(&widgets, Widget::Stripe).usage.is_none());
    }

    #[test]
    fn pomodoro_and_timer_tick_once_per_second_only_while_pinned() {
        let start = Instant::now();
        let mut widgets = Widgets::default();
        widgets.local.pomodoro = productivity::PomodoroState::new(120, 60);
        widgets.local.timer = productivity::CountdownTimer::new(100);
        widgets.toggle_pomodoro(start);
        widgets.toggle_timer(start);
        assert!(widgets.local.timers_running(true, true));
        assert!(!widgets.local.timers_running(false, false));

        // Sub-second elapsed time does not tick.
        assert!(
            !widgets
                .local
                .tick_timers(start + Duration::from_millis(900), true, true)
        );
        assert_eq!(widgets.local.pomodoro.remaining_secs, 120);

        // 2.5 s elapsed: two whole seconds applied, half a second carried.
        assert!(
            widgets
                .local
                .tick_timers(start + Duration::from_millis(2_500), true, true)
        );
        assert_eq!(widgets.local.pomodoro.remaining_secs, 118);
        assert_eq!(widgets.local.timer.remaining_secs, 98);
        assert!(
            widgets
                .local
                .tick_timers(start + Duration::from_millis(3_100), true, true)
        );
        assert_eq!(widgets.local.pomodoro.remaining_secs, 117);

        // Only the pinned one advances.
        assert!(
            widgets
                .local
                .tick_timers(start + Duration::from_secs(5), false, true)
        );
        assert_eq!(widgets.local.pomodoro.remaining_secs, 117);
        assert_eq!(widgets.local.timer.remaining_secs, 95);

        // Nothing pinned: no ticking, and the mark resets instead of banking time.
        assert!(
            !widgets
                .local
                .tick_timers(start + Duration::from_secs(60), false, false)
        );
        assert!(
            !widgets
                .local
                .tick_timers(start + Duration::from_secs(61), true, true)
        );
        assert_eq!(widgets.local.timer.remaining_secs, 95);

        // The countdown stops at zero and the view shows it as done.
        widgets
            .local
            .tick_timers(start + Duration::from_secs(400), true, true);
        assert!(!widgets.local.timer.running);
        let view = plain_view(&widgets, Widget::Timer);
        assert_eq!(view.usage.unwrap().unwrap()[0].detail, "Done");

        widgets.reset_pomodoro();
        widgets.reset_timer();
        assert!(!widgets.local.pomodoro.running);
        assert_eq!(widgets.local.timer.remaining_secs, 100);
    }

    #[test]
    fn todos_and_notes_mirror_into_rows_and_clear_completed() {
        let mut widgets = Widgets::default();
        assert_eq!(
            plain_view(&widgets, Widget::Todos).usage.unwrap().unwrap()[0].value,
            "No data"
        );
        widgets.local.todos.add("One");
        widgets.local.todos.add("Two");
        widgets.local.todos.complete_next();
        assert_eq!(widgets.local.todos.clear_completed(), 1);
        let rows = plain_view(&widgets, Widget::Todos).usage.unwrap().unwrap();
        assert_eq!(rows[0].value, "0/1");
        assert_eq!(rows[1].value, "Two");

        assert!(widgets.local.notes.add("Remember the milk"));
        assert!(widgets.local.notes.update(0, "Replaced"));
        let rows = plain_view(&widgets, Widget::Notes).usage.unwrap().unwrap();
        assert_eq!(rows[0].value, "Replaced");
    }

    #[test]
    fn widget_catalogue_is_complete_unique_and_round_trips() {
        use std::collections::{BTreeSet, HashSet};

        const LIBRARY_CATEGORIES: [&str; 13] = [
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

        // Exhaustive list of every Widget variant so adding a variant without
        // updating Widget::ALL causes a compile or count failure.
        let mut covered = BTreeSet::new();
        for widget in Widget::ALL {
            let ordinal = match widget {
                Widget::Clock => 0,
                Widget::FlipClock => 1,
                Widget::WorldClocks => 2,
                Widget::AnalogClock => 3,
                Widget::WeekStrip => 4,
                Widget::Today => 5,
                Widget::DayNumber => 6,
                Widget::Upcoming => 7,
                Widget::DockWeather => 8,
                Widget::SystemMonitor => 9,
                Widget::NowPlaying => 10,
                Widget::Stopwatch => 11,
                Widget::Tray => 12,
                Widget::AiLimits => 13,
                Widget::ChatGptUsage => 14,
                Widget::CodexUsage => 15,
                Widget::ClaudeUsage => 16,
                Widget::GeminiUsage => 17,
                Widget::CursorUsage => 18,
                Widget::GrokUsage => 19,
                Widget::DeepSeekBalance => 20,
                Widget::OpenCodePlanUsage => 21,
                Widget::GlmUsage => 22,
                Widget::OpenCodeUsage => 23,
                Widget::ClaudePlanUsage => 24,
                Widget::ScreenTime => 25,
                Widget::NetRevenue => 26,
                Widget::GitHubActivity => 27,
                Widget::GitHubContributions => 28,
                Widget::GitHubNotifications => 29,
                Widget::GitHubOverview => 30,
                Widget::Visitors => 31,
                Widget::XFollowers => 32,
                Widget::Instagram => 33,
                Widget::Facebook => 34,
                Widget::YouTube => 35,
                Widget::DayTimeline => 36,
                Widget::Pomodoro => 37,
                Widget::Timer => 38,
                Widget::Todos => 39,
                Widget::Notes => 40,
                Widget::Calendar => 41,
                Widget::WhatsApp => 42,
                Widget::Currency => 43,
                Widget::Polar => 44,
                Widget::PolarChart => 45,
                Widget::Stripe => 46,
                Widget::StripeChart => 47,
                Widget::DodoPayments => 48,
                Widget::DodoChart => 49,
                Widget::Shopify => 50,
                Widget::ShopifyChart => 51,
                Widget::LemonSqueezy => 52,
                Widget::LemonSqueezyChart => 53,
                Widget::Paddle => 54,
                Widget::PaddleChart => 55,
                Widget::Gumroad => 56,
                Widget::GumroadChart => 57,
                Widget::TopCpu => 58,
                Widget::TopRam => 59,
                Widget::Language => 60,
                Widget::Temperature => 61,
                Widget::Cpu => 62,
                Widget::Ram => 63,
                Widget::Network => 64,
                Widget::Battery => 65,
                Widget::BatteryRing => 66,
                Widget::BatteryCore => 67,
                Widget::BatteryDots => 68,
                Widget::BatteryGauge => 69,
                Widget::QuickToggles => 70,
                Widget::Brightness => 71,
                Widget::ThemeToggle => 72,
                Widget::DoNotDisturb => 73,
                Widget::Notifications => 74,
                Widget::ShowDesktop => 75,
                Widget::Keyboard => 76,
                Widget::MonthProgress => 77,
                Widget::DayProgress => 78,
                Widget::YearProgress => 79,
                Widget::AudioOutput => 80,
                Widget::Microphone => 81,
                Widget::NowPlayingCompact => 82,
                Widget::NowPlayingMini => 83,
                Widget::NowPlayingBar => 84,
                Widget::SearchConsole => 85,
                Widget::DataFastChart => 86,
                Widget::Plausible => 87,
                Widget::Dub => 88,
                Widget::Resend => 89,
                Widget::Linear => 90,
                Widget::Supabase => 91,
                Widget::WallpaperGallery => 92,
                Widget::Gmail => 93,
                Widget::LeetCodeStats => 94,
                Widget::TikTok => 95,
                Widget::Apps => 96,
                Widget::RecentlyOpened => 97,
                Widget::RecycleBin => 98,
                Widget::Search => 99,
                Widget::Commands => 100,
                Widget::Storage => 101,
                Widget::ScreenshotCapture => 102,
                Widget::WeatherDetails => 103,
                Widget::TodayForecast => 104,
                Widget::WeatherStatus => 105,
                Widget::HourlyWeather => 106,
                Widget::SunriseSunset => 107,
                Widget::StockChart => 108,
                Widget::StockWatchlist => 109,
                Widget::Crypto => 110,
                Widget::WorldTime => 111,
                Widget::Date => 112,
                Widget::SegmentClock => 113,
                Widget::ClockAndWeather => 114,
            };
            assert!(
                covered.insert(ordinal),
                "duplicate widget in Widget::ALL: {}",
                widget.uri()
            );
        }
        assert_eq!(covered.len(), Widget::ALL.len());

        let mut names = HashSet::new();
        let mut uris = HashSet::new();
        let mut used_categories = HashSet::new();

        for widget in Widget::ALL {
            let name = widget.name();
            let category = widget.category();
            let uri = widget.uri();

            assert!(!name.trim().is_empty(), "empty widget name for {uri}");
            assert!(
                !category.trim().is_empty(),
                "empty widget category for {uri}"
            );
            assert!(
                uri.starts_with("glassdrift:widget:") && uri.len() > "glassdrift:widget:".len(),
                "unexpected widget URI format: {uri}"
            );
            assert!(names.insert(name), "duplicate widget name: {name}");
            assert!(uris.insert(uri), "duplicate widget URI: {uri}");
            assert!(
                LIBRARY_CATEGORIES.contains(&category),
                "widget {name} uses unknown category {category}"
            );
            used_categories.insert(category);

            let item = widget.item();
            assert!(
                Widget::of(&item) == Some(widget),
                "widget.item() did not round-trip for {uri}"
            );
            let from_uri = apps::action("Arbitrary Label", uri);
            assert!(
                Widget::of(&from_uri) == Some(widget),
                "URI did not round-trip through Widget::of for {uri}"
            );
        }

        assert!(!used_categories.is_empty());

        assert!(Widget::of(&apps::action("Unknown", "glassdrift:widget:does-not-exist")).is_none());
    }

    #[test]
    fn widget_catalogue_matches_109_requested_plus_6_extras_across_13_categories() {
        use std::collections::BTreeMap;

        const REQUESTED: [(&str, &[&str]); 13] = [
            (
                "AI",
                &[
                    "AI Limits",
                    "Claude Usage",
                    "Claude Plan Usage",
                    "ChatGPT Usage",
                    "Gemini Usage",
                    "Grok Usage",
                    "DeepSeek Balance",
                    "GLM Usage",
                    "OpenCode Usage",
                    "OpenCode Plan Usage",
                    "Cursor Usage Preview",
                ],
            ),
            (
                "Productivity",
                &[
                    "Day Timeline",
                    "Screen Time",
                    "Pomodoro",
                    "Timer",
                    "Stopwatch",
                    "Todos",
                    "Notes",
                    "Calendar",
                    "WhatsApp",
                    "Currency",
                ],
            ),
            (
                "Finance",
                &[
                    "Total Revenue",
                    "Polar",
                    "Polar Chart",
                    "Stripe",
                    "Stripe Chart",
                    "Dodo Payments",
                    "Dodo Chart",
                    "Shopify",
                    "Shopify Chart",
                    "Lemon Squeezy",
                    "Lemon Squeezy Chart",
                    "Paddle",
                    "Paddle Chart",
                    "Gumroad",
                    "Gumroad Chart",
                ],
            ),
            (
                "System",
                &[
                    "Top CPU",
                    "Top RAM",
                    "Tray",
                    "Language",
                    "Temperature",
                    "CPU",
                    "RAM",
                    "Network",
                    "Battery",
                    "Battery Ring",
                    "Battery Core",
                    "Battery Dots",
                    "Battery Gauge",
                    "Quick Toggles",
                    "Brightness",
                    "Theme Toggle",
                    "Do Not Disturb",
                    "Notifications",
                    "Show Desktop",
                    "Keyboard",
                    "Month Progress",
                    "Day Progress",
                    "Year Progress",
                ],
            ),
            (
                "Media & Audio",
                &[
                    "Now Playing",
                    "Audio Output",
                    "Microphone",
                    "Now Playing (compact)",
                    "Now Playing Mini",
                    "Now Playing Bar",
                ],
            ),
            (
                "Analytics",
                &["Search Console", "DataFast Chart", "Plausible", "Dub"],
            ),
            ("Developer", &["Resend", "Linear", "Supabase"]),
            (
                "Online & Mail",
                &[
                    "Wallpaper Gallery",
                    "Gmail",
                    "GitHub Activity",
                    "GitHub",
                    "GitHub Overview",
                    "LeetCode Stats",
                ],
            ),
            ("Social", &["X Profile", "TikTok", "YouTube", "Instagram"]),
            (
                "Apps & Files",
                &[
                    "Apps",
                    "Recently Opened",
                    "Recycle Bin",
                    "Search",
                    "Commands",
                    "Storage",
                    "Screenshot Capture",
                ],
            ),
            (
                "Weather",
                &[
                    "Weather",
                    "Weather Details",
                    "Today & Forecast",
                    "Weather Status",
                    "Hourly",
                    "Sunrise & Sunset",
                ],
            ),
            ("Stocks", &["Stock Chart", "Stock Watchlist", "Crypto"]),
            (
                "Clocks",
                &[
                    "Clock",
                    "Flip Clock",
                    "World Clocks",
                    "7 Days",
                    "World Time",
                    "Today",
                    "Date",
                    "Day Number",
                    "Analog Minimal",
                    "Segment Clock",
                    "Clock & Weather",
                ],
            ),
        ];

        const EXTRAS: [(&str, &str); 6] = [
            ("AI", "Codex Limits"),
            ("Productivity", "Upcoming"),
            ("System", "System Monitor"),
            ("Online & Mail", "GitHub Notifications"),
            ("Analytics", "Visitors"),
            ("Social", "Facebook"),
        ];

        let mut actual_by_name: BTreeMap<&str, &str> = BTreeMap::new();
        for widget in Widget::ALL {
            let prev = actual_by_name.insert(widget.name(), widget.category());
            assert!(prev.is_none(), "duplicate widget name: {}", widget.name());
        }

        let mut requested_total = 0usize;
        for (category, names) in REQUESTED {
            requested_total += names.len();
            for &name in names {
                assert_eq!(
                    actual_by_name.get(name).copied(),
                    Some(category),
                    "requested widget '{name}' missing or wrong category (expected '{category}')"
                );
            }
        }
        assert_eq!(requested_total, 109);

        for (category, name) in EXTRAS {
            assert_eq!(
                actual_by_name.get(name).copied(),
                Some(category),
                "extra widget '{name}' missing or wrong category (expected '{category}')"
            );
        }

        assert_eq!(Widget::ALL.len(), 109 + EXTRAS.len());
        assert_eq!(Widget::ALL.len(), 115);
    }

    #[test]
    fn every_remote_and_shared_tile_widget_has_a_brand_icon() {
        for widget in Widget::ALL {
            if !widget.keeps_special_tile() || widget_data::uses_remote(widget) {
                let entry = brand(widget);
                assert!(
                    entry.is_some(),
                    "widget {} ({}) is missing a widgets::brand() entry and would fall back to generic chart",
                    widget.name(),
                    widget.uri()
                );
                if widget != Widget::Visitors {
                    assert_ne!(
                        entry.unwrap().0,
                        crate::widget_icons::Icon::Chart,
                        "widget {} ({}) should not use generic Icon::Chart",
                        widget.name(),
                        widget.uri()
                    );
                }
            }
        }
    }
}
