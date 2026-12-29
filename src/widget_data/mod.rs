pub mod ai;
pub mod analytics;
pub mod apps_files;
pub mod clocks;
pub mod developer;
pub mod finance;
pub mod media;
pub mod online;
pub mod productivity;
pub mod sample;
pub mod social;
pub mod stocks;
pub mod system;
pub mod weather;

use crate::{
    agenda::Entry,
    ai_usage::Metric,
    apps::App,
    media::Snapshot,
    resource_data::Reading,
    status::{Battery, Weather},
    widgets::Widget,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

/// Shared data shape for every widget category: up to three metric rows
/// (`label`, `value`, `detail`, optional `percent`) plus an optional chart series.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetData {
    pub rows: Vec<Metric>,
    pub series: Option<Vec<f64>>,
}

impl WidgetData {
    pub fn rows(rows: Vec<Metric>) -> Self {
        Self {
            rows: rows.into_iter().take(3).collect(),
            series: None,
        }
    }

    pub fn with_series(rows: Vec<Metric>, series: Vec<f64>) -> Self {
        Self {
            rows: rows.into_iter().take(3).collect(),
            series: (!series.is_empty()).then_some(series),
        }
    }

    pub fn connect(label: &str, detail: &str) -> Self {
        Self::rows(vec![Metric::new(label, "Connect".into(), detail)])
    }

    pub fn no_data(label: &str, detail: &str) -> Self {
        Self::rows(vec![Metric::new(label, "No data".into(), detail)])
    }
}

pub type DataResult = Result<WidgetData, String>;

/// Reads a validated credential (`GLASSDRIFT_<SERVICE>_...`) from the
/// environment or DPAPI-encrypted `credentials.json`.
pub fn env_credential(variables: &[&str]) -> Result<String, String> {
    crate::credentials::get(variables).ok_or_else(|| crate::credentials::CONNECT_MESSAGE.into())
}

/// Checks `%LOCALAPPDATA%\GlassDrift\ai-usage.json` for a widget override.
pub fn local_override(widget: Widget) -> Option<WidgetData> {
    crate::ai_usage::load_local_override(widget).map(WidgetData::rows)
}

/// Parses a JSON HTTP response with consistent, secret-free error messages.
pub fn parse_json_response(status: u32, bytes: &[u8]) -> Result<Value, String> {
    crate::ai_usage::parse_api_response(status, bytes)
}

/// Formats a signed percentage change (e.g., `+3.4%`, `-1.2%`).
pub fn format_signed_percent(value: f64) -> String {
    if !value.is_finite() {
        return "—".into();
    }
    if value >= 0.0 {
        format!("+{value:.1}%")
    } else {
        format!("{value:.1}%")
    }
}

/// Formats a currency amount cleanly (e.g., `$1,234.56` or `$12.4K`).
pub fn format_currency(amount: f64, symbol: &str) -> String {
    if !amount.is_finite() {
        return "—".into();
    }
    let sign = if amount < 0.0 { "-" } else { "" };
    let abs = amount.abs();
    if abs >= 1_000_000.0 {
        format!("{sign}{symbol}{:.2}M", abs / 1_000_000.0)
    } else if abs >= 10_000.0 {
        format!("{sign}{symbol}{:.1}K", abs / 1_000.0)
    } else {
        let whole = abs.floor() as u64;
        let cents = ((abs - whole as f64) * 100.0).round() as u64;
        let (whole, cents) = if cents >= 100 {
            (whole + 1, 0)
        } else {
            (whole, cents)
        };
        format!("{sign}{symbol}{}.{cents:02}", with_commas(whole))
    }
}

pub fn with_commas(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Cloned settings inputs needed by background remote/file widget fetchers.
#[derive(Clone, Debug)]
pub struct RemoteContext {
    pub weather_city: String,
    pub stock_symbols: Vec<String>,
    pub crypto_symbols: Vec<String>,
    pub currency_base: String,
    pub currency_targets: Vec<String>,
    pub tiktok_handle: Option<String>,
    pub tiktok_manual_count: Option<u64>,
    pub ai_limits_providers: Vec<crate::ai_usage::AiProvider>,
}

impl Default for RemoteContext {
    fn default() -> Self {
        Self {
            weather_city: String::new(),
            stock_symbols: Vec::new(),
            crypto_symbols: Vec::new(),
            currency_base: "USD".into(),
            currency_targets: vec!["EUR".into(), "GBP".into(), "JPY".into()],
            tiktok_handle: None,
            tiktok_manual_count: None,
            ai_limits_providers: crate::ai_usage::AiProvider::DEFAULT.to_vec(),
        }
    }
}

/// Periodically sampled local OS/hardware state collected off the UI thread.
#[derive(Clone, Debug, Default)]
pub struct LocalProbe {
    pub temperature_c: Option<f64>,
    pub brightness_percent: Option<u8>,
    pub light_theme: Option<bool>,
    pub do_not_disturb: Option<bool>,
    pub quick_toggles: system::QuickTogglesState,
    pub audio_output: Option<media::AudioEndpoint>,
    pub microphone: Option<media::AudioEndpoint>,
    pub recycle_bin: Option<apps_files::RecycleBinStatus>,
}

pub fn sample_local_probe(
    previous: &LocalProbe,
    need_audio: bool,
    need_recycle_bin: bool,
    need_temperature: bool,
) -> LocalProbe {
    LocalProbe {
        temperature_c: if need_temperature {
            system::read_temperature_celsius()
        } else {
            previous.temperature_c
        },
        brightness_percent: system::read_brightness_percent(),
        light_theme: system::read_light_theme(),
        do_not_disturb: system::read_do_not_disturb(),
        quick_toggles: system::read_quick_toggles(),
        audio_output: if need_audio {
            media::read_audio_output()
        } else {
            previous.audio_output.clone()
        },
        microphone: if need_audio {
            media::read_microphone()
        } else {
            previous.microphone.clone()
        },
        recycle_bin: if need_recycle_bin {
            apps_files::read_recycle_bin()
        } else {
            previous.recycle_bin
        },
    }
}

/// Borrowed snapshot of in-memory local state used to compute local widget tiles at draw time.
pub struct LocalContext<'a> {
    pub now: clocks::DateTimeParts,
    pub utc: clocks::DateTimeParts,
    pub battery: Battery,
    pub weather: Option<&'a Weather>,
    pub reading: &'a Reading,
    pub media: Option<&'a Snapshot>,
    pub audio_output: Option<&'a media::AudioEndpoint>,
    pub microphone: Option<&'a media::AudioEndpoint>,
    pub recycle_bin: Option<apps_files::RecycleBinStatus>,
    pub temperature_c: Option<f64>,
    pub brightness_percent: Option<u8>,
    pub light_theme: Option<bool>,
    pub do_not_disturb: Option<bool>,
    pub keyboard_locks: system::KeyboardLocks,
    pub installed_apps: &'a [App],
    pub pinned_apps: &'a [App],
    pub recent_apps: &'a [App],
    pub recent_docs: &'a [App],
    pub commands: &'a [App],
    pub shortcut_label: &'a str,
    pub calendar_entries: &'a [Entry],
    pub pomodoro: &'a productivity::PomodoroState,
    pub timer: &'a productivity::CountdownTimer,
    pub todos: &'a productivity::TodoList,
    pub notes: &'a productivity::NotesState,
}

impl<'a> LocalContext<'a> {
    pub fn today_ymd(&self) -> u32 {
        (self.now.year.max(0) as u32) * 10_000
            + u32::from(self.now.month) * 100
            + u32::from(self.now.day)
    }
}

impl Default for LocalContext<'static> {
    fn default() -> Self {
        static READING: OnceLock<Reading> = OnceLock::new();
        static POMODORO: OnceLock<productivity::PomodoroState> = OnceLock::new();
        static TIMER: OnceLock<productivity::CountdownTimer> = OnceLock::new();
        static TODOS: OnceLock<productivity::TodoList> = OnceLock::new();
        static NOTES: OnceLock<productivity::NotesState> = OnceLock::new();

        let default_dt = clocks::DateTimeParts {
            year: 2026,
            month: 12,
            day: 18,
            weekday: 5,
            hour: 12,
            minute: 0,
            second: 0,
        };
        Self {
            now: default_dt,
            utc: default_dt,
            battery: Battery {
                level: None,
                charging: false,
                plugged: true,
            },
            weather: None,
            reading: READING.get_or_init(Reading::default),
            media: None,
            audio_output: None,
            microphone: None,
            recycle_bin: None,
            temperature_c: None,
            brightness_percent: None,
            light_theme: None,
            do_not_disturb: None,
            keyboard_locks: system::KeyboardLocks {
                caps: false,
                num: false,
                scroll: false,
                lang_id: None,
            },
            installed_apps: &[],
            pinned_apps: &[],
            recent_apps: &[],
            recent_docs: &[],
            commands: &[],
            shortcut_label: "Ctrl+Alt+Space",
            calendar_entries: &[],
            pomodoro: POMODORO.get_or_init(productivity::PomodoroState::default),
            timer: TIMER.get_or_init(productivity::CountdownTimer::default),
            todos: TODOS.get_or_init(productivity::TodoList::default),
            notes: NOTES.get_or_init(productivity::NotesState::default),
        }
    }
}

/// Upstream family a remote widget belongs to. One source of truth for
/// `uses_remote`, fetch dispatch, batching and refresh intervals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteGroup {
    Ai,
    Finance,
    Analytics,
    Developer,
    Gallery,
    Gmail,
    LeetCode,
    TikTok,
    WhatsApp,
    Currency,
    Weather,
    StockChart,
    StockWatchlist,
    Crypto,
}

pub fn remote_group(widget: Widget) -> Option<RemoteGroup> {
    Some(match widget {
        Widget::AiLimits
        | Widget::ChatGptUsage
        | Widget::CodexUsage
        | Widget::ClaudeUsage
        | Widget::ClaudePlanUsage
        | Widget::GeminiUsage
        | Widget::CursorUsage
        | Widget::GrokUsage
        | Widget::DeepSeekBalance
        | Widget::OpenCodePlanUsage
        | Widget::GlmUsage
        | Widget::OpenCodeUsage => RemoteGroup::Ai,

        Widget::NetRevenue
        | Widget::Polar
        | Widget::PolarChart
        | Widget::Stripe
        | Widget::StripeChart
        | Widget::DodoPayments
        | Widget::DodoChart
        | Widget::Shopify
        | Widget::ShopifyChart
        | Widget::LemonSqueezy
        | Widget::LemonSqueezyChart
        | Widget::Paddle
        | Widget::PaddleChart
        | Widget::Gumroad
        | Widget::GumroadChart => RemoteGroup::Finance,

        Widget::Visitors
        | Widget::SearchConsole
        | Widget::DataFastChart
        | Widget::Plausible
        | Widget::Dub => RemoteGroup::Analytics,

        Widget::Resend | Widget::Linear | Widget::Supabase => RemoteGroup::Developer,

        Widget::WallpaperGallery => RemoteGroup::Gallery,
        Widget::Gmail => RemoteGroup::Gmail,
        Widget::LeetCodeStats => RemoteGroup::LeetCode,
        Widget::TikTok => RemoteGroup::TikTok,
        Widget::WhatsApp => RemoteGroup::WhatsApp,
        Widget::Currency => RemoteGroup::Currency,

        Widget::WeatherDetails
        | Widget::TodayForecast
        | Widget::WeatherStatus
        | Widget::HourlyWeather
        | Widget::SunriseSunset => RemoteGroup::Weather,

        Widget::StockChart => RemoteGroup::StockChart,
        Widget::StockWatchlist => RemoteGroup::StockWatchlist,
        Widget::Crypto => RemoteGroup::Crypto,

        _ => return None,
    })
}

/// True when the widget's data comes from `fetch_remote` / `fetch_remote_batch`
/// (network or local-feed files) rather than from `compute_local`.
pub fn uses_remote(widget: Widget) -> bool {
    remote_group(widget).is_some()
}

/// True for the weather-forecast widgets that share one Open-Meteo request.
pub fn is_weather_extra(widget: Widget) -> bool {
    remote_group(widget) == Some(RemoteGroup::Weather)
}

/// Minimum time between background refreshes of a remote widget.
pub fn remote_interval(widget: Widget) -> Duration {
    Duration::from_secs(match remote_group(widget) {
        None => 120,
        Some(group) => match group {
            RemoteGroup::Ai | RemoteGroup::Gmail | RemoteGroup::WhatsApp | RemoteGroup::TikTok => {
                120
            }
            RemoteGroup::Finance
            | RemoteGroup::Analytics
            | RemoteGroup::Developer
            | RemoteGroup::StockChart
            | RemoteGroup::StockWatchlist
            | RemoteGroup::Crypto => 300,
            RemoteGroup::LeetCode => 600,
            RemoteGroup::Weather => 900,
            RemoteGroup::Gallery | RemoteGroup::Currency => 1800,
        },
    })
}

/// Retry delay for a widget whose last fetch failed, so a transient network
/// error does not hide data for a whole long interval.
const FAILURE_RETRY: Duration = Duration::from_secs(120);

/// Decides whether a remote widget should be fetched now. `since_last` is the
/// time since its previous attempt (`None` when it was never fetched).
pub fn refresh_due(
    widget: Widget,
    since_last: Option<Duration>,
    last_failed: bool,
    force: bool,
) -> bool {
    let Some(elapsed) = since_last else {
        return true;
    };
    if force {
        return true;
    }
    let mut interval = remote_interval(widget);
    if last_failed {
        interval = interval.min(FAILURE_RETRY);
    }
    elapsed >= interval
}

/// Minimum time between background samples of the slow local probe.
pub const PROBE_INTERVAL: Duration = Duration::from_secs(5);

pub fn probe_due(since_last: Option<Duration>) -> bool {
    since_last.is_none_or(|elapsed| elapsed >= PROBE_INTERVAL)
}

/// Widgets whose data comes from `sample_local_probe`.
pub fn needs_probe(widget: Widget) -> bool {
    matches!(
        widget,
        Widget::Temperature
            | Widget::Brightness
            | Widget::ThemeToggle
            | Widget::DoNotDisturb
            | Widget::QuickToggles
            | Widget::Notifications
            | Widget::AudioOutput
            | Widget::Microphone
            | Widget::RecycleBin
    )
}

/// Widgets whose data comes from the `resource_data::Sampler` reading.
pub fn needs_sampler(widget: Widget) -> bool {
    matches!(
        widget,
        Widget::Cpu
            | Widget::Ram
            | Widget::Network
            | Widget::TopCpu
            | Widget::TopRam
            | Widget::Storage
    )
}

/// Fetches data for a single remote or file-backed widget off the UI thread.
pub fn fetch_remote(widget: Widget, ctx: &RemoteContext) -> DataResult {
    let Some(group) = remote_group(widget) else {
        return Err(format!(
            "{} does not use remote widget data.",
            widget.name()
        ));
    };
    match group {
        RemoteGroup::Ai => ai::fetch_with_providers(widget, &ctx.ai_limits_providers),
        RemoteGroup::Finance => finance::fetch_provider(widget),
        RemoteGroup::Analytics => analytics::fetch_provider(widget),
        RemoteGroup::Developer => developer::fetch_provider(widget),
        RemoteGroup::Gallery => online::fetch_wallpaper_gallery(),
        RemoteGroup::Gmail => Ok(online::gmail_data()),
        RemoteGroup::LeetCode => online::fetch_leetcode(),
        RemoteGroup::TikTok => Ok(social::tiktok_data(
            ctx.tiktok_handle.as_deref(),
            ctx.tiktok_manual_count,
        )),
        RemoteGroup::WhatsApp => Ok(productivity::whatsapp(
            crate::ai_usage::load_local_feed().as_ref(),
        )),
        RemoteGroup::Currency => {
            let targets: Vec<&str> = ctx.currency_targets.iter().map(String::as_str).collect();
            productivity::fetch_currency(&ctx.currency_base, &targets)
        }
        RemoteGroup::Weather => weather::fetch_weather_widget(widget, &ctx.weather_city),
        RemoteGroup::StockChart => stocks::fetch_stock_chart(&ctx.stock_symbols),
        RemoteGroup::StockWatchlist => stocks::fetch_stock_watchlist(&ctx.stock_symbols),
        RemoteGroup::Crypto => stocks::fetch_crypto(&ctx.crypto_symbols),
    }
}

/// Fetches a batch of remote widgets, deduplicating shared upstream requests
/// (such as Open-Meteo forecasts, Finance provider/chart pairs, and AI session scans).
pub fn fetch_remote_batch(widgets: &[Widget], ctx: &RemoteContext) -> BTreeMap<Widget, DataResult> {
    let mut out = BTreeMap::new();
    let mut ai_batch = Vec::new();
    let mut finance_batch = Vec::new();
    let mut weather_batch = Vec::new();

    for &widget in widgets {
        match remote_group(widget) {
            Some(RemoteGroup::Ai) => ai_batch.push(widget),
            Some(RemoteGroup::Finance) => finance_batch.push(widget),
            Some(RemoteGroup::Weather) => weather_batch.push(widget),
            _ => {
                out.insert(widget, fetch_remote(widget, ctx));
            }
        }
    }

    if ai_batch.len() == 1 {
        let w = ai_batch[0];
        out.insert(w, ai::fetch_with_providers(w, &ctx.ai_limits_providers));
    } else if !ai_batch.is_empty() {
        for (widget, report) in
            crate::ai_usage::fetch_with_providers(&ai_batch, &ctx.ai_limits_providers)
        {
            let result = match report {
                Ok(rows) if !rows.is_empty() => Ok(WidgetData::rows(rows)),
                Err(message) => Err(message),
                _ => Ok(WidgetData::connect(
                    widget.name(),
                    "Connect provider or configure local feed",
                )),
            };
            out.insert(widget, result);
        }
    }

    if !finance_batch.is_empty() {
        finance::fetch_batch(&finance_batch, &mut out);
    }

    if !weather_batch.is_empty() {
        let mut pending = Vec::new();
        for widget in weather_batch {
            if let Some(data) = local_override(widget) {
                out.insert(widget, Ok(data));
            } else if ctx.weather_city.trim().is_empty() {
                out.insert(
                    widget,
                    Ok(WidgetData::connect(
                        widget.name(),
                        "Set weather city in Calendar",
                    )),
                );
            } else {
                pending.push(widget);
            }
        }
        if !pending.is_empty() {
            match weather::fetch_forecast(&ctx.weather_city) {
                Ok(forecast) => {
                    for widget in pending {
                        out.insert(widget, Ok(forecast.to_widget_data(widget)));
                    }
                }
                Err(err) => {
                    for widget in pending {
                        out.insert(widget, Err(err.clone()));
                    }
                }
            }
        }
    }

    out
}

/// Computes local widget data directly from in-memory snapshots at draw time.
pub fn compute_local(widget: Widget, ctx: &LocalContext) -> Option<WidgetData> {
    Some(match widget {
        // Clocks (11)
        Widget::Clock => clocks::digital_clock_data("Clock", ctx.now),
        Widget::FlipClock => clocks::digital_clock_data("Flip Clock", ctx.now),
        Widget::AnalogClock => clocks::digital_clock_data("Analog Minimal", ctx.now),
        Widget::SegmentClock => clocks::segment_clock_data(ctx.now),
        Widget::WorldClocks => {
            clocks::world_clocks_data(ctx.utc, &[("KTM", 345), ("LON", 0), ("TYO", 540)])
        }
        Widget::WorldTime => clocks::world_time_data(ctx.utc, "UTC", 0),
        Widget::WeekStrip => clocks::seven_days_data(ctx.now),
        Widget::Today => clocks::today_data(ctx.now),
        Widget::Date => clocks::date_data(ctx.now),
        Widget::DayNumber => clocks::day_number_data(ctx.now),
        Widget::ClockAndWeather => clocks::clock_and_weather_data(ctx.now, ctx.weather),

        // Productivity local (6)
        Widget::DayTimeline => productivity::day_timeline(
            ctx.calendar_entries,
            ctx.today_ymd(),
            ctx.now.hour,
            ctx.now.minute,
        ),
        Widget::Calendar => productivity::calendar_summary(ctx.calendar_entries, ctx.today_ymd()),
        Widget::Pomodoro => ctx.pomodoro.to_widget_data(),
        Widget::Timer => ctx.timer.to_widget_data(),
        Widget::Todos => ctx.todos.to_widget_data(),
        Widget::Notes => ctx.notes.to_widget_data(),

        // System local (22)
        Widget::TopCpu => system::top_cpu_data(&ctx.reading.cpu_processes),
        Widget::TopRam => system::top_ram_data(&ctx.reading.ram_processes),
        Widget::Cpu => system::cpu_data(ctx.reading),
        Widget::Ram => system::ram_data(ctx.reading),
        Widget::Network => system::network_data(ctx.reading),
        Widget::Battery
        | Widget::BatteryRing
        | Widget::BatteryCore
        | Widget::BatteryDots
        | Widget::BatteryGauge => system::battery_data(ctx.battery),
        Widget::Language => system::language_data(ctx.keyboard_locks.lang_id),
        Widget::Keyboard => system::keyboard_data(ctx.keyboard_locks),
        Widget::Temperature => system::temperature_data(ctx.temperature_c),
        Widget::Brightness => system::brightness_data(ctx.brightness_percent),
        Widget::ThemeToggle => system::theme_toggle_data(ctx.light_theme),
        Widget::DoNotDisturb => system::do_not_disturb_data(ctx.do_not_disturb),
        Widget::QuickToggles => system::quick_toggles_data(ctx.light_theme, ctx.do_not_disturb),
        Widget::Notifications => system::notifications_data(ctx.do_not_disturb),
        Widget::ShowDesktop => system::show_desktop_data(),
        Widget::DayProgress => system::day_progress(ctx.now.hour, ctx.now.minute, ctx.now.second),
        Widget::MonthProgress => system::month_progress(ctx.now.year, ctx.now.month, ctx.now.day),
        Widget::YearProgress => system::year_progress(ctx.now.year, ctx.now.month, ctx.now.day),

        // Media & Audio local (5)
        Widget::AudioOutput => {
            media::audio_endpoint_data(Widget::AudioOutput, "Audio Output", ctx.audio_output)
        }
        Widget::Microphone => {
            media::audio_endpoint_data(Widget::Microphone, "Microphone", ctx.microphone)
        }
        Widget::NowPlayingCompact | Widget::NowPlayingMini | Widget::NowPlayingBar => {
            media::now_playing_data(ctx.media)
        }

        // Apps & Files local (7)
        Widget::Apps => apps_files::apps_summary(ctx.installed_apps, ctx.pinned_apps),
        Widget::RecentlyOpened => {
            apps_files::recently_opened_data(ctx.recent_apps, ctx.recent_docs)
        }
        Widget::RecycleBin => apps_files::recycle_bin_data(ctx.recycle_bin),
        Widget::Search => apps_files::search_data(ctx.shortcut_label, ctx.installed_apps.len()),
        Widget::Commands => apps_files::commands_data(ctx.commands),
        Widget::Storage => apps_files::storage_data(&ctx.reading.drives),
        Widget::ScreenshotCapture => apps_files::screenshot_capture_data(),

        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_data_caps_rows_at_three_and_formats_currency() {
        let data = WidgetData::rows(vec![
            Metric::new("A", "1".into(), ""),
            Metric::new("B", "2".into(), ""),
            Metric::new("C", "3".into(), ""),
            Metric::new("D", "4".into(), ""),
        ]);
        assert_eq!(data.rows.len(), 3);
        assert_eq!(format_currency(0.0, "$"), "$0.00");
        assert_eq!(format_currency(1234.5, "$"), "$1,234.50");
        assert_eq!(format_currency(12_500.0, "$"), "$12.5K");
        assert_eq!(format_currency(2_500_000.0, "$"), "$2.50M");
        assert_eq!(format_currency(-42.25, "$"), "-$42.25");
        assert_eq!(format_signed_percent(2.35), "+2.4%");
        assert_eq!(format_signed_percent(-0.5), "-0.5%");
    }

    /// Widgets that keep a dedicated tile and click behaviour from before the
    /// shared data pipeline (listed explicitly on purpose). None of them is remote.
    const SPECIAL_TILE_WIDGETS: [Widget; 22] = [
        Widget::Clock,
        Widget::FlipClock,
        Widget::AnalogClock,
        Widget::WorldClocks,
        Widget::WeekStrip,
        Widget::Today,
        Widget::DayNumber,
        Widget::Upcoming,
        Widget::DockWeather,
        Widget::NowPlaying,
        Widget::SystemMonitor,
        Widget::Tray,
        Widget::Stopwatch,
        Widget::ScreenTime,
        Widget::GitHubActivity,
        Widget::GitHubContributions,
        Widget::GitHubNotifications,
        Widget::GitHubOverview,
        Widget::XFollowers,
        Widget::Instagram,
        Widget::Facebook,
        Widget::YouTube,
    ];

    #[test]
    fn every_widget_is_remote_local_or_an_explicit_special_tile() {
        let ctx = LocalContext::default();
        for widget in Widget::ALL {
            let remote = uses_remote(widget);
            let local = compute_local(widget, &ctx).is_some();
            let special = SPECIAL_TILE_WIDGETS.contains(&widget);
            assert_eq!(
                special,
                widget.keeps_special_tile(),
                "{widget:?}: special tile list out of sync with Widget::keeps_special_tile"
            );
            assert!(!(remote && local), "{widget:?} is both remote and local");
            assert!(
                !(remote && special),
                "{widget:?} is remote but keeps a special tile"
            );
            if special {
                continue;
            }
            assert!(
                remote ^ local,
                "{widget:?} must be exactly one of remote ({remote}) or local ({local})"
            );
        }
    }

    #[test]
    fn remote_groups_match_fetch_dispatch_without_network() {
        // Non-remote widgets are rejected before any network access happens.
        let ctx = RemoteContext::default();
        for widget in Widget::ALL {
            if !uses_remote(widget) {
                let error = fetch_remote(widget, &ctx).unwrap_err();
                assert!(error.contains("does not use remote widget data"));
            }
        }
        assert!(uses_remote(Widget::Visitors));
        assert!(uses_remote(Widget::NetRevenue));
        assert!(uses_remote(Widget::WallpaperGallery));
        assert!(!uses_remote(Widget::Cpu));
        assert!(is_weather_extra(Widget::SunriseSunset));
        assert!(!is_weather_extra(Widget::DockWeather));
    }

    #[test]
    fn refresh_intervals_follow_widget_group_and_failures_retry_sooner() {
        let secs = Duration::from_secs;
        assert_eq!(remote_interval(Widget::ClaudeUsage), secs(120));
        assert_eq!(remote_interval(Widget::Stripe), secs(300));
        assert_eq!(remote_interval(Widget::Plausible), secs(300));
        assert_eq!(remote_interval(Widget::Linear), secs(300));
        assert_eq!(remote_interval(Widget::HourlyWeather), secs(900));
        assert_eq!(remote_interval(Widget::WallpaperGallery), secs(1800));

        // Never fetched, or forced: always due.
        assert!(refresh_due(Widget::Stripe, None, false, false));
        assert!(refresh_due(Widget::Stripe, Some(secs(1)), false, true));
        // Within the interval: not due; at the interval: due.
        assert!(!refresh_due(Widget::Stripe, Some(secs(299)), false, false));
        assert!(refresh_due(Widget::Stripe, Some(secs(300)), false, false));
        assert!(!refresh_due(
            Widget::AiLimits,
            Some(secs(119)),
            false,
            false
        ));
        assert!(refresh_due(Widget::AiLimits, Some(secs(120)), false, false));
        assert!(!refresh_due(
            Widget::WallpaperGallery,
            Some(secs(1799)),
            false,
            false
        ));
        // A failed long-interval widget retries after 2 minutes.
        assert!(!refresh_due(
            Widget::WallpaperGallery,
            Some(secs(119)),
            true,
            false
        ));
        assert!(refresh_due(
            Widget::WallpaperGallery,
            Some(secs(120)),
            true,
            false
        ));
        // Failure never lengthens a short interval.
        assert!(!refresh_due(Widget::AiLimits, Some(secs(60)), true, false));
    }

    #[test]
    fn probe_runs_at_most_every_five_seconds_and_only_for_probe_widgets() {
        assert!(probe_due(None));
        assert!(!probe_due(Some(Duration::from_millis(4_999))));
        assert!(probe_due(Some(Duration::from_secs(5))));
        for widget in Widget::ALL {
            assert!(
                !(needs_probe(widget) && needs_sampler(widget)),
                "{widget:?} should need at most one local source"
            );
            if needs_probe(widget) || needs_sampler(widget) {
                assert!(compute_local(widget, &LocalContext::default()).is_some());
            }
        }
        assert!(needs_probe(Widget::RecycleBin));
        assert!(needs_sampler(Widget::Storage));
        assert!(!needs_probe(Widget::Cpu));
    }
}
