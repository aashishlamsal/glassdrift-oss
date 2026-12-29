//! Made-up readings every widget starts with, replaced as soon as the system or
//! a connected account has something real.

use crate::{
    ai_usage::Metric,
    social::CALENDAR_WEEKS,
    widgets::{Widget, WidgetView},
};

fn row(label: &str, value: &str, detail: &str) -> Metric {
    Metric::new(label, value.into(), detail)
}

/// Whether there is nothing real to show.
fn empty(view: &WidgetView) -> bool {
    match &view.usage {
        None => true,
        // AI tools have no account to connect here, so "not set up" arrives as
        // an error. Elsewhere a failure from a set-up account stays on show.
        Some(Err(error)) => {
            crate::ai_usage::appearance(view.kind).is_some() || error.contains("Connect")
        }
        Some(Ok(rows)) => rows
            .first()
            .is_none_or(|first| matches!(first.value.as_str(), "No data" | "Connect" | "")),
    }
}

fn rows(view: &mut WidgetView, rows: Vec<Metric>) {
    view.usage = Some(Ok(rows));
    view.is_sample = true;
}

fn wave(points: usize, rise: f64) -> Vec<f64> {
    (0..points)
        .map(|i| {
            let t = i as f64 / (points - 1) as f64;
            100.0 + rise * t + 2.6 * (t * 11.0).cos() + 1.8 * (t * 29.0).sin()
        })
        .collect()
}

fn profile(view: &mut WidgetView, value: &str, detail: &str) {
    if matches!(view.value.as_str(), "" | "Connect account") {
        view.value = value.into();
        view.detail = detail.into();
        view.is_sample = true;
    }
}

fn revenue(view: &mut WidgetView, total: &str, rise: f64) {
    if empty(view) {
        rows(
            view,
            vec![row("Net revenue", total, "net revenue - 30 days")],
        );
        view.series = Some(wave(24, rise));
    }
}

fn revenue_chart(view: &mut WidgetView, total: &str, change: &str) {
    if empty(view) {
        rows(view, vec![row("Net revenue", total, change)]);
        view.series = Some(wave(24, 10.0));
    }
}

fn processes(view: &mut WidgetView, values: [&str; 3]) {
    if empty(view) {
        let names = ["glassdrift", "Web browser", "Code editor"];
        rows(
            view,
            names
                .into_iter()
                .zip(values)
                .map(|(name, value)| row(name, value, ""))
                .collect(),
        );
    }
}

/// Sample limits: label, reading, when it resets and how full its bar is.
fn limits(view: &mut WidgetView, sample: &[(&str, &str, &str, Option<u8>)]) {
    if empty(view) {
        let sample = sample
            .iter()
            .map(|&(label, value, detail, percent)| match percent {
                Some(percent) => Metric::with_percent(label, value.into(), detail, percent),
                None => row(label, value, detail),
            })
            .collect();
        rows(view, sample);
    }
}

/// A metric with its change and a trend line.
fn trend(view: &mut WidgetView, value: &str, change: &str, detail: &str, rise: f64) {
    if empty(view) {
        rows(
            view,
            vec![row("Total", value, detail), row("Change", change, "")],
        );
        view.series = Some(wave(24, rise));
    }
}

fn calendar() -> std::sync::Arc<crate::social::Calendar> {
    std::sync::Arc::new(std::array::from_fn(|week| {
        std::array::from_fn(|day| {
            (week < CALENDAR_WEEKS)
                .then(|| (((week * 37 + day * 53) ^ (week * day * 11)) / 3 % 5) as u8)
        })
    }))
}

pub fn fill(view: &mut WidgetView) {
    use Widget::*;
    let weather = matches!(
        view.kind,
        DockWeather
            | WeatherDetails
            | TodayForecast
            | WeatherStatus
            | HourlyWeather
            | SunriseSunset
            | WeekStrip
            | Today
            | ClockAndWeather
    );
    let no_weather = weather && view.weather_display.is_empty();
    if no_weather {
        view.weather_display = "24\u{b0}".into();
        view.weather_place = "glassdrift city".into();
        view.is_sample = true;
    }
    let no_cpu = view.resources.cpu.is_none();
    let no_gpu = view.resources.gpu.is_none();
    let no_mem = view.resources.memory.is_none();
    let no_bat = view.battery.level.is_none();
    let no_bright = view.brightness.is_none();
    view.resources.cpu.get_or_insert(18);
    view.resources.gpu.get_or_insert(34);
    view.resources.memory.get_or_insert(57);
    view.battery.level.get_or_insert(83);
    view.brightness.get_or_insert(75);
    if (no_cpu && matches!(view.kind, Cpu | SystemMonitor))
        || (no_gpu && view.kind == SystemMonitor)
        || (no_mem && matches!(view.kind, Ram | SystemMonitor))
        || (no_bat
            && matches!(
                view.kind,
                Battery | BatteryRing | BatteryCore | BatteryDots | BatteryGauge
            ))
        || (no_bright && view.kind == Brightness)
    {
        view.is_sample = true;
    }
    match view.kind {
        DockWeather if no_weather => {
            view.weather_condition = String::new();
            view.detail = "H 27\u{b0}  L 18\u{b0}".into();
        }
        WeatherDetails if no_weather => {
            view.weather_condition = "Mostly sunny".into();
            rows(
                view,
                vec![
                    row("Wind", "9 km/h", ""),
                    row("Rain", "2 mm", ""),
                    row("H/L", "27\u{b0} / 18\u{b0}", ""),
                ],
            );
        }
        TodayForecast if no_weather => rows(
            view,
            vec![
                row("Today", "26\u{b0} / 17\u{b0}", "Clear"),
                row("Tomorrow", "23\u{b0} / 16\u{b0}", "Clear"),
                row("Day 3", "25\u{b0} / 19\u{b0}", "Clear"),
            ],
        ),
        WeatherStatus if no_weather => {
            view.weather_condition = "Partly cloudy".into();
            view.weather_display = "21\u{b0}".into();
        }
        HourlyWeather if empty(view) => {
            view.series = Some(vec![24.0, 25.0, 26.0, 27.0, 26.0, 24.0]);
            view.is_sample = true;
        }
        SunriseSunset if empty(view) => rows(
            view,
            vec![row("Sunrise", "6:42 AM", ""), row("Sunset", "5:28 PM", "")],
        ),
        StockChart if empty(view) => {
            rows(view, vec![row("GLAS", "148.20", "+2.06%")]);
            view.series = Some(wave(28, 9.0));
        }
        StockWatchlist if empty(view) => rows(
            view,
            vec![
                row("GLAS", "148.20", "+2.06%"),
                row("DRFT", "64.75", "-0.83%"),
                row("DOCK", "212.40", "+1.17%"),
            ],
        ),
        Crypto if empty(view) => {
            rows(view, vec![row("BTC/USD", "64,318.00", "+1.73%")]);
            view.series = Some(wave(28, 5.0));
        }
        XFollowers => profile(view, "4.6K", "@glassdrift"),
        TikTok => profile(view, "5.3K", "@glassdrift"),
        YouTube => profile(view, "7.8K", "@glassdrift"),
        Instagram => profile(view, "9.4K", "@glassdrift"),
        Facebook => profile(view, "1.9K", "@glassdrift"),
        GitHubActivity | GitHubNotifications => profile(view, "5", "Unread - glassdrift"),
        GitHubOverview if view.social_summary.iter().all(Option::is_none) => {
            view.social_summary = [Some(5), Some(2), Some(137)];
            view.is_sample = true;
        }
        GitHubContributions if view.calendar.is_none() => {
            view.calendar = Some(calendar());
            view.social_summary = [Some(4), Some(29), Some(12)];
            view.is_sample = true;
        }
        Gmail if empty(view) => rows(view, vec![row("Gmail", "8", "glassdrift \u{b7} +3 today")]),
        LeetCodeStats if empty(view) => {
            rows(view, vec![row("Solved", "263", ""), row("Streak", "9", "")]);
            view.series = Some((0..42).map(|i| f64::from((i * 3 + i / 5) % 5)).collect());
        }
        Resend => trend(view, "736", "\u{25b2} 8%", "emails \u{b7} 7 days", 7.0),
        Linear => trend(view, "4", "", "assigned \u{b7} 1 in progress", 0.0),
        Supabase => trend(
            view,
            "27.3K",
            "\u{25b2} 11%",
            "API requests \u{b7} 24 hours",
            9.0,
        ),
        Plausible => trend(
            view,
            "5,472",
            "\u{25b2} 13%",
            "visitors \u{b7} 7 days",
            14.0,
        ),
        Dub => trend(view, "2,185", "\u{25b2} 6%", "clicks \u{b7} 7 days", 12.0),
        SearchConsole => trend(view, "517", "\u{25b2} 14%", "clicks", 8.0),
        Visitors | DataFastChart => trend(view, "2,768", "\u{25b2} 21%", "Visitors", 10.0),
        NowPlaying | NowPlayingCompact | NowPlayingMini | NowPlayingBar
            if view.value.is_empty() =>
        {
            view.value = "Liquid Light".into();
            view.media_artist = "glassdrift".into();
            view.is_sample = true;
        }
        AudioOutput if view.audio_output_name.is_empty() => {
            view.audio_output_name = "Speakers".into();
            view.audio_output_vol = Some(47);
            view.is_sample = true;
        }
        Storage if empty(view) => rows(
            view,
            vec![Metric::with_percent("Drive", "86 GB".into(), "free", 66)],
        ),
        NetRevenue if empty(view) => rows(
            view,
            vec![Metric::with_percent(
                "Total",
                "$6,240".into(),
                "of $10,000",
                62,
            )],
        ),
        Polar => revenue(view, "$980", 8.0),
        Stripe => revenue(view, "$4,120", 12.0),
        DodoPayments => revenue(view, "$2,455", 9.0),
        Shopify => revenue(view, "$9,865", 14.0),
        LemonSqueezy => revenue(view, "$1,730", 7.0),
        Paddle => revenue(view, "$5,940", 11.0),
        Gumroad => revenue(view, "$765", 6.0),
        PolarChart => revenue_chart(view, "$420", "+9%"),
        StripeChart => revenue_chart(view, "$1,875", "+14%"),
        DodoChart => revenue_chart(view, "$690", "+11%"),
        ShopifyChart => revenue_chart(view, "$3,045", "+22%"),
        LemonSqueezyChart => revenue_chart(view, "$538", "+7%"),
        PaddleChart => revenue_chart(view, "$1,460", "+17%"),
        GumroadChart => revenue_chart(view, "$295", "+25%"),
        AiLimits => limits(
            view,
            &[
                ("Claude", "52%", "3h 05m", Some(52)),
                ("Codex", "27%", "1h 40m", Some(27)),
                ("Gemini", "38%", "9h 20m", Some(38)),
            ],
        ),
        ClaudeUsage => limits(view, &[("Session", "16%", "2h 35m", Some(16))]),
        ClaudePlanUsage => limits(
            view,
            &[
                ("Session", "16%", "2h 35m", Some(16)),
                ("Weekly", "33%", "Mon 4", Some(33)),
                ("Top model", "12.4M", "most used", None),
            ],
        ),
        ChatGptUsage | CodexUsage => limits(
            view,
            &[
                ("Session", "27%", "4h 12m", Some(27)),
                ("Weekly", "44%", "Sat 2", Some(44)),
            ],
        ),
        GeminiUsage => limits(
            view,
            &[
                ("Pro", "29%", "9h 20m", Some(29)),
                ("Flash", "13%", "9h 20m", Some(13)),
            ],
        ),
        GrokUsage => limits(view, &[("Credits", "57%", "Sun 3", Some(57))]),
        DeepSeekBalance => limits(
            view,
            &[
                ("Balance", "$26.10", "", None),
                ("Today", "$0.58", "", None),
                ("7 days", "$3.47", "", None),
            ],
        ),
        GlmUsage => limits(
            view,
            &[
                ("Session", "52%", "3h 45m", Some(52)),
                ("Weekly", "24%", "Tue 5", Some(24)),
                ("MCP", "15%", "Wed 6", Some(15)),
            ],
        ),
        OpenCodeUsage => limits(view, &[("Session", "96.7K", "last 5h", None)]),
        OpenCodePlanUsage => limits(
            view,
            &[
                ("Session", "18.2K", "last 5h", None),
                ("Weekly", "131.5K", "last 7d", None),
                ("glassdrift-1", "131.5K", "most used", None),
            ],
        ),
        CursorUsage => limits(
            view,
            &[
                ("Auto", "46%", "Thu 7", Some(46)),
                ("API", "24%", "Thu 7", Some(24)),
            ],
        ),
        TopCpu => processes(view, ["11%", "4.8%", "2.3%"]),
        TopRam => processes(view, ["1.8 GB", "640 MB", "275 MB"]),
        Temperature if view.temperature_c.is_none() => {
            view.temperature_c = Some(49.0);
            view.is_sample = true;
        }
        Language if view.lang_code.is_empty() => {
            view.lang_code = "ENG".into();
            view.is_sample = true;
        }
        Todos if view.todos_total == 0 => {
            view.todos_total = 2;
            view.todos_open = 1;
            view.todos_next = "Polish the glass theme".into();
            view.is_sample = true;
        }
        Notes if view.note_title.is_empty() => {
            view.note_title = "glassdrift ideas".into();
            view.note_body = "Frosted dock, softer shadows, new tiles".into();
            view.is_sample = true;
        }
        Upcoming if view.value.is_empty() => {
            view.value = "glassdrift sync".into();
            view.detail = "3:30 PM \u{b7} in 40 min".into();
            view.is_sample = true;
        }
        ScreenTime | DayTimeline if view.screen_hours.iter().all(|&s| s == 0) => {
            view.value = "2h 16m".into();
            view.screen_hours[8] = 900;
            view.screen_hours[11] = 2700;
            view.screen_hours[13] = 1500;
            view.screen_hours[16] = 2400;
            view.screen_hours[17] = 660;
            view.is_sample = true;
        }
        Calendar if empty(view) => rows(
            view,
            vec![row("Event", "glassdrift sync", "3:30 PM \u{b7} in 40 min")],
        ),
        WhatsApp if empty(view) => rows(view, vec![row("WhatsApp", "2", "glassdrift")]),
        Currency if empty(view) => rows(view, vec![row("USD/EUR", "92.40", "100")]),
        RecycleBin if view.recycle_items.is_none() => {
            view.recycle_items = Some(1);
            view.is_sample = true;
        }
        _ => {}
    }
}
