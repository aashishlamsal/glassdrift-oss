//! Custom tile renderers for Apps & Files (7), Weather (6), Stocks (3),
//! and Clocks (11) widgets, matching the reference visual catalog.

use super::{
    Color, Content, DARK, DAYS, DEEP_GREEN, GREEN, MONTHS_SHORT, ORANGE, PURPLE, RED, SKY, WHITE,
    accent,
};
use crate::{
    widget_icons::Icon,
    widgets::{Widget, WidgetView},
};

const FULL_DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const FULL_MONTHS: [&str; 12] = [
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
];
const BITCOIN_ORANGE: Color = [247, 147, 26];
const SUN_GOLD: Color = [250, 204, 21];

/// Renders any Apps & Files, Weather, Stocks, or Clocks widget.
pub(super) fn render(
    tile: &mut Content<'_>,
    view: &WidgetView,
    rect: [i32; 4],
    compact: bool,
) -> bool {
    use Widget::*;
    match view.kind {
        // --- Apps & Files (7) ---
        Apps => draw_apps(tile, rect, compact),
        RecentlyOpened => draw_recently_opened(tile, rect, compact),
        RecycleBin => draw_recycle_bin(tile, view, rect),
        Search => draw_search_bar(tile, rect, compact),
        Commands => draw_commands_bar(tile, rect, compact),
        Storage => draw_storage(tile, view, rect, compact),
        ScreenshotCapture => draw_screenshot_capture(tile, rect, compact),

        // --- Weather (6) ---
        DockWeather => draw_weather_now(tile, view, rect, compact),
        WeatherDetails => draw_weather_details(tile, view, rect, compact),
        TodayForecast => draw_today_forecast(tile, view, rect, compact),
        WeatherStatus => draw_weather_status(tile, view, rect, compact),
        HourlyWeather => draw_hourly_weather(tile, view, rect, compact),
        SunriseSunset => draw_sunrise_sunset(tile, view, rect, compact),

        // --- Stocks (3) ---
        StockChart => draw_stock_chart(tile, view, rect, compact),
        StockWatchlist => draw_stock_watchlist(tile, view, rect, compact),
        Crypto => draw_crypto(tile, view, rect, compact),

        // --- Clocks (11 + legacy Upcoming) ---
        Clock => draw_digital_clock(tile, view, rect, compact),
        FlipClock => draw_flip_clock(tile, view, rect, compact),
        WorldClocks => draw_world_clocks(tile, view, rect, compact),
        WeekStrip => draw_week_strip(tile, view, rect, compact),
        WorldTime => draw_world_time(tile, view, rect, compact),
        Today => draw_today_tile(tile, view, rect, compact),
        Date => draw_date_tile(tile, view, rect, compact),
        DayNumber => draw_day_number(tile, view, rect),
        AnalogClock => draw_analog_minimal(tile, view, rect),
        SegmentClock => draw_segment_clock(tile, view, rect, compact),
        ClockAndWeather => draw_clock_and_weather(tile, view, rect),
        Upcoming => draw_upcoming(tile, view, rect, compact),
        _ => return false,
    }
    true
}

fn first_row(view: &WidgetView) -> Option<&crate::ai_usage::Metric> {
    view.usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .and_then(|rows| rows.first())
}

fn format_12h(hour24: u8, minute: u8) -> (u8, &'static str, String) {
    let pm = hour24 >= 12;
    let h12 = match hour24 % 12 {
        0 => 12,
        n => n,
    };
    (
        h12,
        if pm { "PM" } else { "AM" },
        format!("{h12}:{minute:02}"),
    )
}

fn is_night(hour: u8) -> bool {
    !(6..18).contains(&hour)
}

fn draw_sky_icon(tile: &mut Content<'_>, rect: [i32; 4], night: bool) {
    let icon = if night {
        Icon::MoonFilled
    } else {
        Icon::SunFilled
    };
    tile.draw.icon(icon, rect, SUN_GOLD);
}

// ======================= Apps & Files (7) =======================

fn draw_apps(tile: &mut Content<'_>, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let cy = (t + b) / 2;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.badge(Icon::Grid, cx - 15, sq[1] + 18, 30, [34, 38, 46]);
        return;
    }
    let items: [(Icon, Color, bool); 4] = [
        (Icon::Grid, [34, 38, 46], false),
        (Icon::Globe, [234, 88, 12], true),
        (Icon::AppWindow, [24, 28, 36], false),
        (Icon::Terminal, [44, 48, 56], true),
    ];
    let size = 34;
    let gap = ((r - l - 28 - size * 4) / 3).clamp(6, 20);
    let total_w = size * 4 + gap * 3;
    let mut x = (l + r - total_w) / 2;
    for (icon, bg, active) in items {
        tile.badge(icon, x, cy - size / 2 - 2, size, bg);
        if active {
            let dx = x + size / 2;
            tile.draw.fill(
                [dx - 2, cy + size / 2 + 3, dx + 2, cy + size / 2 + 7],
                2,
                accent(),
            );
        }
        x += size + gap;
    }
}

fn draw_recently_opened(tile: &mut Content<'_>, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let cy = (t + b) / 2;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.draw.icon(
            Icon::FolderClock,
            [cx - 14, sq[1] + 18, cx + 14, sq[1] + 46],
            tile.ink,
        );
        return;
    }
    tile.draw.icon(
        Icon::FolderClock,
        [l + 16, cy - 10, l + 36, cy + 10],
        tile.muted,
    );
    let items: [(Icon, Color); 4] = [
        (Icon::AppWindow, [37, 99, 235]),
        (Icon::AppWindow, [59, 130, 246]),
        (Icon::Image, [245, 158, 11]),
        (Icon::Terminal, [38, 42, 50]),
    ];
    let size = 30;
    let start_x = l + 48;
    let gap = ((r - start_x - 14 - size * 4) / 3).clamp(4, 16);
    for (i, (icon, bg)) in items.into_iter().enumerate() {
        let x = start_x + i as i32 * (size + gap);
        tile.badge(icon, x, cy - size / 2, size, bg);
    }
}

fn draw_recycle_bin(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4]) {
    let sq = tile.squircle_box(rect);
    let cx = (sq[0] + sq[2]) / 2;
    let cy = (sq[1] + sq[3]) / 2;
    let items = view.recycle_items.unwrap_or(0);
    let has_items = items > 0;
    let disc = if has_items {
        if tile.dark_mode {
            [94, 38, 48]
        } else {
            [244, 205, 211]
        }
    } else if tile.dark_mode {
        [48, 60, 76]
    } else {
        [224, 228, 234]
    };
    let r = 21;
    tile.draw.fill([cx - r, cy - r, cx + r, cy + r], r, disc);
    tile.draw.icon(
        Icon::Trash,
        [cx - 10, cy - 10, cx + 10, cy + 10],
        if has_items { RED } else { tile.ink },
    );
    if has_items {
        let bx = cx + 14;
        let by = cy + 14;
        tile.draw
            .fill([bx - 8, by - 8, bx + 8, by + 8], 8, [220, 38, 38]);
        let badge_txt = if items > 99 {
            "99".to_owned()
        } else {
            items.to_string()
        };
        tile.draw
            .caption(&badge_txt, [bx - 8, by - 7, bx + 8, by + 7], 9, WHITE, true);
    }
}

fn draw_search_bar(tile: &mut Content<'_>, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let cy = (t + b) / 2;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.draw
            .icon(Icon::Search, [cx - 12, cy - 12, cx + 12, cy + 12], tile.ink);
        return;
    }
    tile.draw
        .icon(Icon::Search, [l + 18, cy - 9, l + 36, cy + 9], tile.muted);
    tile.draw.left_caption(
        "Search or open",
        [l + 44, cy - 11, r - 14, cy + 11],
        13,
        tile.muted,
        false,
    );
}

fn draw_commands_bar(tile: &mut Content<'_>, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let cy = (t + b) / 2;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.draw
            .icon(Icon::Terminal, [cx - 12, cy - 12, cx + 12, cy + 12], GREEN);
        return;
    }
    tile.draw
        .left_caption(">", [l + 18, cy - 11, l + 34, cy + 11], 14, GREEN, true);
    tile.draw.left_caption(
        "command",
        [l + 36, cy - 11, r - 14, cy + 11],
        13,
        tile.muted,
        false,
    );
}

fn draw_storage(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let row = first_row(view);
    let (free_txt, pct) = match row {
        Some(m) if m.value != "No data" => (m.value.as_str(), m.percent.unwrap_or(0)),
        _ => ("—", 0),
    };
    let bar_col = if pct >= 85 {
        RED
    } else if pct >= 70 {
        ORANGE
    } else {
        accent()
    };
    if compact {
        let sq = tile.squircle_box(rect);
        tile.text(
            free_txt,
            [sq[0] + 4, sq[1] + 14, sq[2] - 4, sq[1] + 36],
            if free_txt.len() > 5 { 11 } else { 14 },
        );
        tile.detail("free", [sq[0] + 4, sq[1] + 35, sq[2] - 4, sq[1] + 50], 10);
        tile.bar(sq[0] + 10, sq[3] - 13, sq[2] - sq[0] - 20, 6, pct, bar_col);
        return;
    }
    let end = tile.run(free_txt, [l + 18, t + 34], 21, tile.ink, true);
    tile.run("free", [end + 6, t + 34], 13, tile.muted, false);
    tile.bar(l + 18, b - 20, (r - l - 36).max(40), 7, pct, bar_col);
}

fn draw_screenshot_capture(tile: &mut Content<'_>, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let cy = (t + b) / 2;
    let buttons: [(Icon, Color, Color); 3] = [
        (Icon::Monitor, [207, 226, 252], accent()),
        (Icon::Crop, [204, 242, 216], DEEP_GREEN),
        (Icon::AppWindow, [221, 210, 252], PURPLE),
    ];
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.draw
            .fill([cx - 20, cy - 20, cx + 20, cy + 20], 20, [204, 242, 216]);
        tile.draw
            .icon(Icon::Crop, [cx - 10, cy - 10, cx + 10, cy + 10], DEEP_GREEN);
        return;
    }
    let rad = 21;
    let gap = 14;
    let total_w = rad * 6 + gap * 2;
    let mut cx = (l + r - total_w) / 2 + rad;
    for (icon, bg, ink) in buttons {
        let disc = if tile.dark_mode {
            crate::glass::mix([30, 38, 50], ink, 0.30)
        } else {
            bg
        };
        tile.draw
            .fill([cx - rad, cy - rad, cx + rad, cy + rad], rad, disc);
        tile.draw
            .icon(icon, [cx - 10, cy - 10, cx + 10, cy + 10], ink);
        cx += rad * 2 + gap;
    }
}

// ======================= Weather (6) =======================

fn draw_weather_now(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let temp = if !view.weather_display.is_empty() {
        view.weather_display.as_str()
    } else if !view.value.is_empty() {
        view.value.as_str()
    } else {
        "—"
    };
    let sub = if !view.weather_condition.is_empty() {
        view.weather_condition.as_str()
    } else if !view.detail.is_empty() {
        view.detail.as_str()
    } else {
        "Weather"
    };
    let night = is_night(view.hour);

    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        draw_sky_icon(tile, [cx - 12, sq[1] + 9, cx + 12, sq[1] + 33], night);
        tile.text(temp, [sq[0] + 4, sq[1] + 36, sq[2] - 4, sq[3] - 6], 18);
        return;
    }

    draw_sky_icon(tile, [l + 20, t + 18, l + 60, t + 58], night);
    tile.name(temp, [l + 72, t + 8, r - 12, t + 44], 26);
    tile.draw
        .left_caption(sub, [l + 72, t + 44, r - 12, b - 10], 12, tile.muted, false);
}

fn draw_weather_details(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    if compact {
        draw_weather_now(tile, view, rect, true);
        return;
    }
    let [l, t, r, b] = rect;
    let rows = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let temp = if !view.weather_display.is_empty() {
        view.weather_display.as_str()
    } else {
        rows.first().map_or("—", |m| m.value.as_str())
    };
    let cond = if !view.weather_condition.is_empty() {
        view.weather_condition.as_str()
    } else {
        "Conditions"
    };
    let mid = l + (r - l) * 48 / 100;
    draw_sky_icon(tile, [l + 14, t + 20, l + 46, t + 52], is_night(view.hour));
    tile.name(temp, [l + 54, t + 11, mid - 6, t + 40], 21);
    tile.draw.left_caption(
        cond,
        [l + 54, t + 41, mid - 6, b - 10],
        11,
        tile.muted,
        false,
    );
    tile.draw.stroke([mid, t + 12], [mid, b - 12], 1, tile.edge);

    let named = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| rows.iter().find(|m| m.label == *name))
    };
    fn value(metric: Option<&crate::ai_usage::Metric>) -> &str {
        metric.map_or("\u{2014}", |m| m.value.as_str())
    }
    let range = named(&["H/L", "Feels like"]);
    let tag = if range.is_some_and(|m| m.label == "H/L") {
        "H/L"
    } else {
        "Feel"
    };
    let items: [(Option<Icon>, &str, Color, &str); 3] = [
        (Some(Icon::Wind), "", SKY, value(named(&["Wind"]))),
        (
            Some(Icon::Droplet),
            "",
            accent(),
            value(named(&["Rain", "Humidity"])),
        ),
        (None, tag, ORANGE, value(range)),
    ];
    for (i, (icon, tag, col, val)) in items.into_iter().enumerate() {
        let y = t + 9 + i as i32 * 20;
        if let Some(ic) = icon {
            tile.draw.icon(ic, [mid + 12, y + 3, mid + 26, y + 17], col);
        } else {
            tile.draw
                .left_caption(tag, [mid + 10, y + 1, mid + 34, y + 19], 9, col, true);
        }
        tile.name(val, [mid + 34, y, r - 10, y + 19], 11);
    }
}

fn draw_today_forecast(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    if compact {
        draw_weather_now(tile, view, rect, true);
        return;
    }
    let [l, t, r, b] = rect;
    let rows = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let temp = if !view.weather_display.is_empty() {
        view.weather_display.as_str()
    } else {
        rows.first().map_or("—", |m| m.value.as_str())
    };
    let split = l + 94;
    draw_sky_icon(tile, [l + 12, t + 21, l + 40, t + 49], is_night(view.hour));
    tile.name(temp, [l + 44, t + 14, split - 4, t + 39], 18);
    tile.draw.left_caption(
        "Today",
        [l + 44, t + 40, split - 4, b - 12],
        10,
        tile.muted,
        false,
    );
    tile.draw
        .stroke([split, t + 12], [split, b - 12], 1, tile.edge);

    let col_w = ((r - split - 10) / 3).max(34);
    for i in 0..3 {
        let x = split + 6 + i as i32 * col_w;
        let wday = DAYS[(usize::from(view.weekday) + i + 1) % 7];
        tile.detail(wday, [x, t + 7, x + col_w, t + 22], 10);
        let cx = x + col_w / 2;
        tile.draw
            .icon(Icon::SunFilled, [cx - 9, t + 24, cx + 9, t + 42], SUN_GOLD);
        let val = rows.get(i).map_or("—", |m| m.value.as_str());
        if let Some((high, low)) = val.split_once(" / ") {
            let width = crate::theme::text_width(high, 11, 700)
                + crate::theme::text_width(low, 10, 400)
                + 3;
            let left = x + (col_w - width) / 2;
            let next = tile.run(high, [left, t + 60], 11, tile.ink, true);
            tile.run(low, [next + 3, t + 60], 10, tile.muted, false);
        } else {
            tile.text(val, [x, t + 45, x + col_w, b - 6], 10);
        }
    }
}

fn draw_weather_status(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let cond = if !view.weather_condition.is_empty() {
        view.weather_condition.as_str()
    } else {
        first_row(view).map_or("Weather", |m| m.value.as_str())
    };
    let city = if !view.weather_place.is_empty() {
        view.weather_place.as_str()
    } else {
        first_row(view).map_or("", |m| m.detail.as_str())
    };
    let temp = if !view.weather_display.is_empty() {
        view.weather_display.as_str()
    } else {
        "—"
    };

    if compact {
        let sq = tile.squircle_box(rect);
        let rad = ((sq[2] - sq[0]) * 24 / 100).max(10);
        tile.draw.fill(sq, rad, [37, 131, 246]);
        let cx = (sq[0] + sq[2]) / 2;
        tile.draw.icon(
            Icon::CloudSun,
            [cx - 12, sq[1] + 9, cx + 12, sq[1] + 33],
            WHITE,
        );
        tile.draw.caption(
            temp,
            [sq[0] + 4, sq[1] + 36, sq[2] - 4, sq[3] - 6],
            17,
            WHITE,
            true,
        );
        return;
    }

    let card = [l + 4, t + 4, r - 4, b - 4];
    let deep = crate::glass::mix(accent(), DARK, 0.12);
    let light = crate::glass::mix(accent(), WHITE, 0.22);
    tile.draw.fill(card, 18, deep);
    let (from, to) = (card[0] + 18, card[2] - 18);
    for step in 0..24 {
        let at = |i: i32| from + (to - from) * i / 24;
        tile.draw.fill(
            [at(step), card[1], at(step + 1), card[3]],
            0,
            crate::glass::mix(deep, light, step as f32 / 23.0),
        );
    }
    tile.draw
        .fill([to - 18, card[1], card[2], card[3]], 18, light);
    tile.draw.fill([to - 18, card[1], to, card[3]], 0, light);
    tile.draw
        .left_caption(cond, [l + 18, t + 13, r - 118, t + 37], 15, WHITE, true);
    tile.draw.left_caption(
        city,
        [l + 18, t + 39, r - 118, b - 10],
        13,
        [220, 236, 255],
        false,
    );
    tile.draw
        .right_caption(temp, [r - 126, t + 14, r - 56, b - 12], 28, WHITE, false);
    tile.draw
        .icon(Icon::SunFilled, [r - 48, t + 12, r - 16, t + 44], SUN_GOLD);
    tile.draw
        .icon(Icon::CloudFilled, [r - 56, t + 28, r - 14, b - 4], WHITE);
}

fn draw_hourly_weather(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    if compact {
        draw_weather_now(tile, view, rect, true);
        return;
    }
    let [l, t, r, b] = rect;
    let count = if r - l >= 240 { 6 } else { 4 };
    let col_w = ((r - l - 16) / count as i32).max(34);
    let series = view.series.as_deref().unwrap_or(&[]);
    for i in 0..count {
        let x = l + 8 + i as i32 * col_w;
        let hour = (view.hour as usize + i) % 24;
        if i == 0 {
            let hl = if tile.dark_mode {
                [48, 62, 78]
            } else {
                [224, 228, 234]
            };
            tile.draw.fill([x + 2, t + 6, x + col_w - 2, b - 6], 10, hl);
        }
        let label = if i == 0 {
            "Now".to_owned()
        } else {
            let (h12, ap, _) = format_12h(hour as u8, 0);
            format!("{h12}{ap}")
        };
        if i == 0 {
            tile.text(&label, [x, t + 8, x + col_w, t + 24], 10);
        } else {
            tile.detail(&label, [x, t + 8, x + col_w, t + 24], 9);
        }
        let cx = x + col_w / 2;
        draw_sky_icon(tile, [cx - 8, t + 28, cx + 8, t + 44], is_night(hour as u8));
        let temp = series
            .get(i)
            .filter(|v| v.is_finite())
            .map(|v| format!("{v:.0}°"))
            .unwrap_or_else(|| "—".to_owned());
        tile.text(&temp, [x, t + 48, x + col_w, b - 6], 11);
    }
}

fn draw_sunrise_sunset(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let rows = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let rise = rows.first().map_or("6:00", |m| m.value.as_str());
    let set = rows.get(1).map_or("18:00", |m| m.value.as_str());

    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.draw.icon(
            Icon::Sunrise,
            [cx - 10, sq[1] + 9, cx + 10, sq[1] + 29],
            ORANGE,
        );
        tile.text(rise, [sq[0] + 4, sq[1] + 31, sq[2] - 4, sq[1] + 49], 11);
        tile.detail(set, [sq[0] + 4, sq[1] + 49, sq[2] - 4, sq[3] - 4], 10);
        return;
    }

    // Gentle golden horizon arc across the top with glowing sun position dot.
    let arc_l = l + 16;
    let arc_r = r - 16;
    let arc_y_end = t + 32;
    let arc_peak = t + 14;
    let steps = 20;
    let arc_pt = |f: f32| {
        let x = arc_l + ((arc_r - arc_l) as f32 * f).round() as i32;
        let curve = 4.0 * f * (1.0 - f);
        let y = arc_y_end - ((arc_y_end - arc_peak) as f32 * curve).round() as i32;
        [x, y]
    };
    let mut prev = arc_pt(0.0);
    for s in 1..=steps {
        let next = arc_pt(s as f32 / steps as f32);
        tile.draw.stroke(prev, next, 2, ORANGE);
        prev = next;
    }
    let day_frac =
        ((f32::from(view.hour) * 60.0 + f32::from(view.minute) - 360.0) / 720.0).clamp(0.0, 1.0);
    let [sx, sy] = arc_pt(day_frac);
    tile.draw.fill(
        [sx - 6, sy - 6, sx + 6, sy + 6],
        6,
        crate::glass::mix(tile.surface, SUN_GOLD, 0.45),
    );
    tile.draw
        .fill([sx - 4, sy - 4, sx + 4, sy + 4], 4, SUN_GOLD);

    tile.draw
        .icon(Icon::Sunrise, [l + 14, b - 28, l + 30, b - 12], ORANGE);
    tile.name(rise, [l + 34, b - 30, (l + r) / 2, b - 10], 13);
    tile.right_text(set, [(l + r) / 2, b - 30, r - 34, b - 10], 13);
    tile.draw
        .icon(Icon::Sunset, [r - 30, b - 28, r - 14, b - 12], ORANGE);
}

// ======================= Stocks (3) =======================

fn parse_pct_positive(text: &str) -> bool {
    !text.trim_start().starts_with('-') && !text.trim_start().starts_with('▼')
}

fn draw_stock_chart(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let row = first_row(view);
    let (sym, price, delta) = match row {
        Some(m) if m.value != "No data" => (m.label.as_str(), m.value.as_str(), m.detail.as_str()),
        _ => ("AAPL", "—", ""),
    };
    let up = parse_pct_positive(delta);
    let col = if up { GREEN } else { RED };

    if compact {
        let sq = tile.squircle_box(rect);
        tile.name(sym, [sq[0] + 6, sq[1] + 8, sq[2] - 6, sq[1] + 24], 11);
        tile.text(
            price,
            [sq[0] + 4, sq[1] + 26, sq[2] - 4, sq[1] + 46],
            if price.len() > 6 { 11 } else { 14 },
        );
        tile.draw.caption(
            delta,
            [sq[0] + 4, sq[1] + 47, sq[2] - 4, sq[3] - 4],
            9,
            col,
            true,
        );
        return;
    }

    tile.name(sym, [l + 16, t + 7, l + 100, t + 28], 15);
    tile.right_text(price, [l + 100, t + 5, r - 14, t + 26], 16);
    if !delta.is_empty() {
        tile.draw
            .right_caption(delta, [l + 120, t + 24, r - 14, t + 39], 10, col, true);
    }
    let series = view.series.as_deref().unwrap_or(&[]);
    let chart_r = [l + 14, t + 38, r - 14, b - 7];
    if series.len() >= 2 {
        tile.area_sparkline(series, chart_r, col, true, false);
    } else {
        tile.area_sparkline(&[0.0, 0.0], chart_r, tile.track, false, false);
    }
}

fn draw_stock_watchlist(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let rows = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if compact {
        draw_stock_chart(tile, view, rect, true);
        return;
    }
    if rows.is_empty() || (rows.len() == 1 && rows[0].value == "No data") {
        tile.name("Stock Watchlist", [l + 16, t + 14, r - 16, t + 36], 14);
        tile.draw.left_caption(
            "Loading quotes…",
            [l + 16, t + 38, r - 16, b - 10],
            12,
            tile.muted,
            false,
        );
        return;
    }
    let count = rows.len().min(3) as i32;
    let row_h = 20;
    let start_y = t + ((b - t) - count * row_h) / 2;
    let mid = l + (r - l) * 38 / 100;
    for (i, row) in rows.iter().take(3).enumerate() {
        let y = start_y + i as i32 * row_h;
        tile.name(&row.label, [l + 16, y, mid - 4, y + 19], 12);
        tile.draw
            .left_caption(&row.value, [mid, y, r - 70, y + 19], 12, tile.muted, false);
        let col = if parse_pct_positive(&row.detail) {
            DEEP_GREEN
        } else {
            RED
        };
        tile.draw
            .right_caption(&row.detail, [r - 74, y, r - 14, y + 19], 11, col, true);
    }
}

fn draw_crypto(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let row = first_row(view);
    let (sym, price, delta) = match row {
        Some(m) if m.value != "No data" => (m.label.as_str(), m.value.as_str(), m.detail.as_str()),
        _ => ("BTC", "—", ""),
    };
    let up = parse_pct_positive(delta);
    let col = if up { DEEP_GREEN } else { RED };

    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.draw.fill(
            [cx - 12, sq[1] + 8, cx + 12, sq[1] + 32],
            12,
            BITCOIN_ORANGE,
        );
        tile.draw.icon(
            Icon::Bitcoin,
            [cx - 7, sq[1] + 13, cx + 7, sq[1] + 27],
            WHITE,
        );
        tile.text(
            price,
            [sq[0] + 4, sq[1] + 36, sq[2] - 4, sq[3] - 6],
            if price.len() > 6 { 10 } else { 13 },
        );
        return;
    }

    tile.draw
        .fill([l + 14, t + 9, l + 32, t + 27], 9, BITCOIN_ORANGE);
    tile.draw
        .icon(Icon::Bitcoin, [l + 18, t + 13, l + 28, t + 23], WHITE);
    tile.name(sym, [l + 38, t + 8, l + 130, t + 28], 13);
    tile.right_text(price, [l + 120, t + 5, r - 14, t + 26], 15);
    if !delta.is_empty() {
        let arrow = if up { "▲" } else { "▼" };
        tile.draw.right_caption(
            &format!("{arrow} {}", delta.trim_start_matches(['+', '-'])),
            [l + 120, t + 24, r - 14, t + 39],
            10,
            col,
            true,
        );
    }
    let series = view.series.as_deref().unwrap_or(&[]);
    let chart_r = [l + 14, t + 39, r - 14, b - 7];
    if series.len() >= 2 {
        tile.area_sparkline(series, chart_r, col, true, true);
    } else {
        tile.area_sparkline(&[0.0, 0.0], chart_r, tile.track, false, false);
    }
}

// ======================= Clocks (11 + Upcoming) =======================

fn draw_digital_clock(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, _b] = rect;
    let (_, ap, hm) = format_12h(view.hour, view.minute);
    let sec = format!(":{:02}", view.second);
    let date = format!(
        "{} {} {}",
        DAYS[usize::from(view.weekday) % 7],
        view.day,
        MONTHS_SHORT[usize::from(view.month.saturating_sub(1)) % 12]
    );
    if compact {
        let sq = tile.squircle_box(rect);
        tile.text(&hm, [sq[0] + 4, sq[1] + 14, sq[2] - 4, sq[1] + 40], 17);
        tile.detail(ap, [sq[0] + 4, sq[1] + 41, sq[2] - 4, sq[3] - 6], 11);
        return;
    }
    let width = crate::theme::text_width(&hm, 32, 700)
        + crate::theme::text_width(&sec, 23, 700)
        + crate::theme::text_width(ap, 15, 700)
        + 6;
    let start = ((l + r - width) / 2).max(l + 8);
    let base = t + 45;
    let x = tile.run(&hm, [start, base], 32, tile.ink, true);
    let x = tile.run(&sec, [x + 1, base], 23, tile.muted, true);
    tile.run(ap, [x + 5, base], 15, tile.ink, true);
    tile.run(&date, [start + 1, t + 65], 13, tile.muted, false);
}

fn draw_flip_clock(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let (h12, ap, _) = format_12h(view.hour, view.minute);
    let digits = [h12 / 10, h12 % 10, view.minute / 10, view.minute % 10];
    if compact {
        let sq = tile.squircle_box(rect);
        let card_bg = if tile.dark_mode { tile.track } else { WHITE };
        tile.draw
            .fill([sq[0] + 6, sq[1] + 14, sq[2] - 6, sq[3] - 14], 8, card_bg);
        tile.draw.stroke(
            [sq[0] + 6, (sq[1] + sq[3]) / 2],
            [sq[2] - 6, (sq[1] + sq[3]) / 2],
            1,
            tile.edge,
        );
        tile.text(
            &format!("{h12:02}:{:02}", view.minute),
            [sq[0] + 6, sq[1] + 16, sq[2] - 6, sq[3] - 16],
            16,
        );
        return;
    }
    let card_w = if r - l >= 240 { 42 } else { 34 };
    let card_h = 54;
    let gap = 6;
    let mid_gap = 12;
    let total_w = card_w * 4 + gap * 2 + mid_gap + 28;
    let mut x = (l + r - total_w) / 2;
    let cy = (t + b) / 2;
    let y0 = cy - card_h / 2;
    let card_bg = if tile.dark_mode { tile.track } else { WHITE };
    for (i, d) in digits.into_iter().enumerate() {
        let cr = [x, y0, x + card_w, y0 + card_h];
        let lower = crate::glass::mix(card_bg, tile.ink, 0.07);
        tile.draw
            .fill([x, y0 + 3, x + card_w, y0 + card_h + 3], 9, tile.edge);
        tile.draw.fill(cr, 9, lower);
        tile.draw.fill([x, y0, x + card_w, cy], 9, card_bg);
        tile.draw.fill([x, cy - 9, x + card_w, cy], 0, card_bg);
        tile.text(&d.to_string(), cr, 33);
        tile.draw
            .stroke([x + 1, cy], [x + card_w - 1, cy], 1, tile.edge);
        x += card_w + if i == 1 { mid_gap } else { gap };
    }
    tile.draw
        .left_caption(ap, [x, y0 + 28, x + 28, y0 + card_h], 11, tile.muted, true);
}

fn draw_world_clocks(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        if let Some((h, m)) = view.world_times[0] {
            draw_styled_clock(tile, cx, sq[1] + 27, 19, h, m);
        }
        tile.detail(
            &view.world_labels[0],
            [sq[0] + 4, sq[1] + 49, sq[2] - 4, sq[3] - 4],
            9,
        );
        return;
    }
    let step = (r - l - 20) / 3;
    for (i, (city, time)) in view.world_labels.iter().zip(view.world_times).enumerate() {
        let cx = l + 10 + i as i32 * step + step / 2;
        if let Some((h, m)) = time {
            draw_styled_clock(tile, cx, t + 28, 21, h, m);
        } else {
            tile.text("—", [cx - 20, t + 10, cx + 20, t + 48], 16);
        }
        tile.detail(city, [cx - 26, t + 52, cx + 26, b - 4], 11);
    }
}

fn draw_styled_clock(tile: &mut Content<'_>, cx: i32, cy: i32, radius: i32, hour: u8, minute: u8) {
    let night = is_night(hour);
    let face = if night { [24, 26, 30] } else { WHITE };
    let hand_ink = if night { WHITE } else { DARK };
    tile.draw.fill(
        [cx - radius, cy - radius, cx + radius, cy + radius],
        radius,
        face,
    );
    tile.draw.outline(
        [cx - radius, cy - radius, cx + radius, cy + radius],
        radius,
        1,
        tile.edge,
    );
    // 4 cardinal ticks
    for tick in 0..4 {
        let deg = tick as f32 * 90.0;
        let rad = deg.to_radians();
        let p0 = [
            cx + ((radius - 4) as f32 * rad.cos()).round() as i32,
            cy + ((radius - 4) as f32 * rad.sin()).round() as i32,
        ];
        let p1 = [
            cx + ((radius - 1) as f32 * rad.cos()).round() as i32,
            cy + ((radius - 1) as f32 * rad.sin()).round() as i32,
        ];
        tile.draw.stroke(p0, p1, 1, tile.muted);
    }
    for (val, steps, reach) in [
        (f32::from(hour % 12) + f32::from(minute) / 60.0, 12.0, 0.52),
        (f32::from(minute), 60.0, 0.74),
    ] {
        let angle = val / steps * std::f32::consts::TAU;
        let len = radius as f32 * reach;
        tile.draw.stroke(
            [cx, cy],
            [
                cx + (angle.sin() * len).round() as i32,
                cy - (angle.cos() * len).round() as i32,
            ],
            2,
            hand_ink,
        );
    }
    tile.draw.fill([cx - 2, cy - 2, cx + 2, cy + 2], 2, ORANGE);
}

fn draw_week_strip(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    if compact {
        let sq = tile.squircle_box(rect);
        tile.text(
            &view.day.to_string(),
            [sq[0] + 4, sq[1] + 10, sq[2] - 4, sq[1] + 40],
            22,
        );
        for i in 0..7 {
            let x = sq[0] + 9 + i * 7;
            tile.draw.fill(
                [x, sq[3] - 16, x + 5, sq[3] - 11],
                2,
                if i == i32::from(view.weekday) {
                    accent()
                } else {
                    tile.track
                },
            );
        }
        return;
    }
    let month = FULL_MONTHS[usize::from(view.month.saturating_sub(1)) % 12];
    tile.name(month, [l + 14, t + 5, r - 80, t + 22], 12);
    if !view.weather_display.is_empty() {
        tile.draw
            .icon(Icon::Sun, [r - 58, t + 7, r - 45, t + 20], tile.muted);
        tile.right_text(&view.weather_display, [r - 44, t + 5, r - 14, t + 22], 11);
    }
    let step = (r - l - 20) / 7;
    for (i, day) in DAYS.iter().enumerate() {
        let x = l + 10 + i as i32 * step;
        let cell_w = (step - 4).max(20);
        if i == usize::from(view.weekday) {
            tile.draw.fill([x, t + 25, x + cell_w, b - 6], 9, accent());
            tile.draw
                .caption(day, [x, t + 27, x + cell_w, t + 43], 9, WHITE, true);
            tile.draw.caption(
                &view.week_days[i].to_string(),
                [x, t + 43, x + cell_w, b - 8],
                14,
                WHITE,
                true,
            );
        } else {
            tile.detail(day, [x, t + 27, x + cell_w, t + 43], 9);
            tile.text(
                &view.week_days[i].to_string(),
                [x, t + 43, x + cell_w, b - 8],
                14,
            );
        }
    }
}

fn draw_world_time(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let first = first_row(view);
    let (city, time_str, offset) = match first {
        Some(m) if m.value != "No data" => (m.label.as_str(), m.value.as_str(), m.detail.as_str()),
        _ => ("UTC", "—", "Today"),
    };
    let (digits, ap) = time_str
        .split_once(':')
        .and_then(|(hour, minute)| Some((hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?)))
        .map_or_else(
            || (time_str.to_owned(), ""),
            |(hour, minute)| {
                let (_, ap, digits) = format_12h(hour, minute);
                (digits, ap)
            },
        );
    let time_str = digits.as_str();
    if compact {
        let sq = tile.squircle_box(rect);
        tile.detail(city, [sq[0] + 4, sq[1] + 10, sq[2] - 4, sq[1] + 26], 10);
        tile.text(
            time_str,
            [sq[0] + 4, sq[1] + 28, sq[2] - 4, sq[3] - 10],
            if time_str.len() > 5 { 12 } else { 15 },
        );
        return;
    }
    tile.draw.icon(
        Icon::MoonFilled,
        [l + 16, t + 16, l + 30, t + 30],
        [129, 140, 248],
    );
    tile.name(city, [l + 34, t + 12, l + 130, t + 34], 14);
    tile.draw.left_caption(
        offset,
        [l + 16, t + 38, l + 130, b - 12],
        11,
        tile.muted,
        false,
    );
    let ap_width = crate::theme::text_width(ap, 13, 700);
    let x = r - 16 - ap_width;
    let start = x - 4 - crate::theme::text_width(time_str, 27, 700);
    tile.run(time_str, [start, t + 48], 27, tile.ink, true);
    tile.run(ap, [x, t + 48], 13, tile.ink, true);
}

fn draw_today_tile(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let wday = FULL_DAYS[usize::from(view.weekday) % 7].to_ascii_uppercase();
    let short_date = format!(
        "{} {}",
        MONTHS_SHORT[usize::from(view.month.saturating_sub(1)) % 12],
        view.day
    );
    let (_, ap, hm) = format_12h(view.hour, view.minute);
    if compact {
        let sq = tile.squircle_box(rect);
        tile.draw.caption(
            DAYS[usize::from(view.weekday) % 7],
            [sq[0] + 4, sq[1] + 10, sq[2] - 4, sq[1] + 26],
            11,
            accent(),
            true,
        );
        tile.text(
            &view.day.to_string(),
            [sq[0] + 4, sq[1] + 26, sq[2] - 4, sq[3] - 8],
            25,
        );
        return;
    }
    let mid = l + (r - l) * 44 / 100;
    tile.draw
        .left_caption(&wday, [l + 16, t + 14, mid - 6, t + 32], 11, accent(), true);
    tile.name(&short_date, [l + 16, t + 32, mid - 6, b - 10], 20);
    tile.draw.stroke([mid, t + 14], [mid, b - 14], 1, tile.edge);

    tile.right_text(&format!("{hm} {ap}"), [mid + 6, t + 11, r - 14, t + 37], 17);
    if !view.weather_display.is_empty() {
        draw_sky_icon(tile, [r - 68, t + 42, r - 52, t + 58], is_night(view.hour));
        tile.right_detail(&view.weather_display, [r - 52, t + 40, r - 14, b - 10], 13);
    }
}

fn draw_date_tile(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    if compact {
        draw_day_number(tile, view, rect);
        return;
    }
    let wday = FULL_DAYS[usize::from(view.weekday) % 7];
    let full = format!(
        "{} {}",
        FULL_MONTHS[usize::from(view.month.saturating_sub(1)) % 12],
        view.day
    );
    tile.draw
        .left_caption(wday, [l + 18, t + 12, r - 16, t + 32], 13, tile.muted, true);
    tile.name(&full, [l + 18, t + 32, r - 16, b - 10], 22);
}

fn draw_day_number(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4]) {
    let sq = tile.squircle_box(rect);
    let wday = DAYS[usize::from(view.weekday) % 7].to_ascii_uppercase();
    tile.draw.caption(
        &wday,
        [sq[0] + 4, sq[1] + 9, sq[2] - 4, sq[1] + 25],
        11,
        accent(),
        true,
    );
    tile.text(
        &view.day.to_string(),
        [sq[0] + 4, sq[1] + 24, sq[2] - 4, sq[3] - 6],
        28,
    );
}

fn draw_analog_minimal(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4]) {
    let sq = tile.squircle_box(rect);
    let cx = (sq[0] + sq[2]) / 2;
    let cy = (sq[1] + sq[3]) / 2;
    let rad = ((sq[2] - sq[0]) * 41 / 100).max(18);
    let face = if tile.dark_mode {
        [38, 48, 62]
    } else {
        [230, 233, 238]
    };
    tile.draw
        .fill([cx - rad, cy - rad, cx + rad, cy + rad], rad, face);
    for tick in 0..12 {
        let deg = tick as f32 * 30.0;
        let r_ang = deg.to_radians();
        let major = tick % 3 == 0;
        let inner = (rad - if major { 6 } else { 4 }) as f32;
        let outer = (rad - 1) as f32;
        tile.draw.stroke(
            [
                cx + (inner * r_ang.cos()).round() as i32,
                cy + (inner * r_ang.sin()).round() as i32,
            ],
            [
                cx + (outer * r_ang.cos()).round() as i32,
                cy + (outer * r_ang.sin()).round() as i32,
            ],
            if major { 2 } else { 1 },
            if major { tile.ink } else { tile.muted },
        );
    }
    for (val, steps, reach, width) in [
        (
            f32::from(view.hour % 12) + f32::from(view.minute) / 60.0,
            12.0,
            0.50,
            3,
        ),
        (f32::from(view.minute), 60.0, 0.72, 2),
    ] {
        let angle = val / steps * std::f32::consts::TAU;
        let len = rad as f32 * reach;
        tile.draw.stroke(
            [cx, cy],
            [
                cx + (angle.sin() * len).round() as i32,
                cy - (angle.cos() * len).round() as i32,
            ],
            width,
            tile.ink,
        );
    }
    tile.draw.fill([cx - 3, cy - 3, cx + 3, cy + 3], 3, ORANGE);
}

/// Authentic 4-digit 7-segment display under red-outlined weekday pill & date.
fn draw_segment_clock(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let (h12, _, _) = format_12h(view.hour, view.minute);
    let digits = [h12 / 10, h12 % 10, view.minute / 10, view.minute % 10];
    let on = tile.ink;
    let off = crate::glass::mix(tile.surface, tile.ink, 0.09);

    if compact {
        let sq = tile.squircle_box(rect);
        let dw = 12;
        let dh = 26;
        let gap = 3;
        let mut x = sq[0] + 6;
        let y = (sq[1] + sq[3] - dh) / 2;
        for d in digits {
            draw_seven_segment(tile, x, y, dw, dh, d, on, off);
            x += dw + gap;
        }
        return;
    }

    let wday = FULL_DAYS[usize::from(view.weekday) % 7].to_ascii_uppercase();
    let date = format!(
        "{} {}",
        view.day,
        MONTHS_SHORT[usize::from(view.month.saturating_sub(1)) % 12].to_ascii_uppercase()
    );
    tile.draw
        .outline([l + 14, t + 6, l + 82, t + 21], 7, 1, accent());
    tile.draw
        .caption(&wday, [l + 15, t + 6, l + 81, t + 21], 8, accent(), true);
    tile.name(&date, [l + 88, t + 5, r - 14, t + 22], 11);

    let dh = (b - t - 32).clamp(32, 42);
    let dw = if r - l >= 240 { 52 } else { 36 };
    let gap = 10;
    let total_w = dw * 4 + gap * 3;
    let mut x = (l + r - total_w) / 2;
    let y = t + 26;
    for d in digits {
        draw_seven_segment(tile, x, y, dw, dh, d, on, off);
        x += dw + gap;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_seven_segment(
    tile: &mut Content<'_>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    digit: u8,
    on: Color,
    off: Color,
) {
    // Bit order: a(top), b(tr), c(br), d(bot), e(bl), f(tl), g(mid)
    let mask: u8 = match digit {
        0 => 0b0111111,
        1 => 0b0000110,
        2 => 0b1011011,
        3 => 0b1001111,
        4 => 0b1100110,
        5 => 0b1101101,
        6 => 0b1111101,
        7 => 0b0000111,
        8 => 0b1111111,
        9 => 0b1101111,
        _ => 0,
    };
    let th = (w / 7).clamp(3, 7);
    let mid_y = y + h / 2;
    let segs: [[i32; 4]; 7] = [
        [x + th + 1, y, x + w - th - 1, y + th],
        [x + w - th, y + th + 1, x + w, mid_y - 1],
        [x + w - th, mid_y + 1, x + w, y + h - th - 1],
        [x + th + 1, y + h - th, x + w - th - 1, y + h],
        [x, mid_y + 1, x + th, y + h - th - 1],
        [x, y + th + 1, x + th, mid_y - 1],
        [
            x + th + 1,
            mid_y - th / 2,
            x + w - th - 1,
            mid_y + (th + 1) / 2,
        ],
    ];
    for (bit, rect) in segs.into_iter().enumerate() {
        let color = if (mask >> bit) & 1 == 1 { on } else { off };
        tile.draw.fill(rect, th / 2, color);
    }
}

/// Three-block Clock & Weather squircle: orange-red top time, black bottom-left date, grey bottom-right temp.
fn draw_clock_and_weather(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4]) {
    let sq = tile.squircle_box(rect);
    let [x0, y0, x1, y1] = sq;
    let mid_x = (x0 + x1) / 2;
    let mid_y = (y0 + y1) / 2;
    let rad = ((x1 - x0) * 24 / 100).max(10);

    // Bottom-right grey block (base)
    tile.draw.fill(sq, rad, [216, 220, 226]);
    // Bottom-left pitch-black block
    tile.draw.fill([x0, mid_y, mid_x, y1], rad, [11, 11, 13]);
    tile.draw
        .fill([x0, mid_y, mid_x, mid_y + rad], 0, [11, 11, 13]);
    tile.draw
        .fill([mid_x - rad, mid_y, mid_x, y1], 0, [11, 11, 13]);
    // Top vivid orange-red block
    tile.draw.fill([x0, y0, x1, mid_y], rad, accent());
    tile.draw.fill([x0, mid_y - rad, x1, mid_y], 0, accent());

    let (_, ap, hm) = format_12h(view.hour, view.minute);
    tile.draw.caption(
        &format!("{hm}{ap}"),
        [x0 + 3, y0 + 6, x1 - 3, mid_y - 2],
        14,
        WHITE,
        true,
    );
    tile.draw.caption(
        DAYS[usize::from(view.weekday) % 7],
        [x0 + 2, mid_y + 3, mid_x - 1, mid_y + 16],
        9,
        [220, 224, 232],
        false,
    );
    tile.draw.caption(
        &view.day.to_string(),
        [x0 + 2, mid_y + 14, mid_x - 1, y1 - 3],
        13,
        WHITE,
        true,
    );
    let temp = if !view.weather_display.is_empty() {
        view.weather_display.as_str()
    } else {
        "—"
    };
    tile.draw
        .caption(temp, [mid_x + 1, mid_y + 6, x1 - 2, y1 - 4], 13, DARK, true);
    tile.draw.outline(sq, rad, 1, tile.edge);
}

fn draw_upcoming(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.badge(Icon::Calendar, cx - 14, sq[1] + 8, 28, accent());
        let time = view.detail.split_once(" · ").map_or("—", |(t, _)| t);
        tile.text(time, [sq[0] + 4, sq[1] + 40, sq[2] - 4, sq[3] - 6], 11);
        return;
    }
    tile.badge(Icon::Calendar, l + 12, t + 12, 50, accent());
    tile.name(&view.value, [l + 72, t + 10, r - 12, t + 40], 17);
    tile.draw.left_caption(
        &view.detail,
        [l + 72, t + 41, r - 12, b - 10],
        12,
        tile.muted,
        false,
    );
}
