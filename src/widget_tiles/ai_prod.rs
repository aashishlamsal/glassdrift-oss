//! Custom tile renderers for AI (11 + legacy Codex) and Productivity (10) widgets,
//! matching the reference visual catalog across Wide, Medium, and Compact sizes.

use super::{Color, Content, DAYS, GREEN, MONTHS_SHORT, ORANGE, RED, WHITE, accent};
use crate::{
    widget_icons::Icon,
    widgets::{Widget, WidgetView},
};

const CLAUDE_TERRA: Color = [217, 119, 87];
const DEEPSEEK_BLUE: Color = [77, 107, 254];
const WHATSAPP_GREEN: Color = [37, 211, 102];

/// Renders any AI or Productivity widget. Returns `true` if handled.
pub(super) fn render(
    tile: &mut Content<'_>,
    view: &WidgetView,
    rect: [i32; 4],
    compact: bool,
) -> bool {
    use Widget::*;
    match view.kind {
        // --- AI (11 + legacy CodexUsage) ---
        AiLimits => draw_ai_limits(tile, view, rect, compact),
        ClaudeUsage => {
            draw_single_meter_ai(tile, view, rect, compact, Icon::Claude, CLAUDE_TERRA, true)
        }
        ClaudePlanUsage => {
            draw_ai_rows(tile, view, rect, compact, Icon::Claude, CLAUDE_TERRA, false)
        }
        ChatGptUsage | CodexUsage => draw_ai_rows(
            tile,
            view,
            rect,
            compact,
            Icon::OpenAi,
            [250, 251, 253],
            false,
        ),
        GeminiUsage => draw_ai_rows(
            tile,
            view,
            rect,
            compact,
            Icon::Gemini,
            [250, 251, 253],
            false,
        ),
        GrokUsage => draw_ai_rows(tile, view, rect, compact, Icon::Grok, [18, 20, 24], false),
        DeepSeekBalance => draw_ai_rows(
            tile,
            view,
            rect,
            compact,
            Icon::DeepSeek,
            DEEPSEEK_BLUE,
            true,
        ),
        GlmUsage => draw_ai_rows(tile, view, rect, compact, Icon::Zai, [34, 37, 42], false),
        OpenCodeUsage => draw_single_meter_ai(
            tile,
            view,
            rect,
            compact,
            Icon::OpenCode,
            [24, 24, 27],
            false,
        ),
        OpenCodePlanUsage => draw_ai_rows(
            tile,
            view,
            rect,
            compact,
            Icon::OpenCode,
            [24, 24, 27],
            true,
        ),
        CursorUsage => draw_ai_rows(tile, view, rect, compact, Icon::Cursor, [11, 11, 13], false),

        // --- Productivity (10) ---
        DayTimeline => draw_day_timeline(tile, view, rect, compact),
        ScreenTime => draw_screen_time(tile, view, rect, compact),
        Pomodoro => draw_pomodoro(tile, view, rect, compact),
        Timer => draw_timer(tile, view, rect, compact),
        Stopwatch => draw_stopwatch(tile, view, rect, compact),
        Todos => draw_todos(tile, view, rect, compact),
        Notes => draw_notes(tile, view, rect, compact),
        Calendar => draw_calendar(tile, view, rect, compact),
        WhatsApp => draw_whatsapp(tile, view, rect, compact),
        Currency => draw_currency(tile, view, rect, compact),
        _ => return false,
    }
    true
}

fn mini_ai_brand(label: &str) -> (Icon, Color) {
    let lower = label.to_ascii_lowercase();
    if lower.contains("claude") {
        (Icon::Claude, CLAUDE_TERRA)
    } else if lower.contains("chatgpt") || lower.contains("codex") || lower.contains("openai") {
        (Icon::OpenAi, [250, 251, 253])
    } else if lower.contains("gemini") {
        (Icon::Gemini, [250, 251, 253])
    } else if lower.contains("grok") {
        (Icon::Grok, [18, 20, 24])
    } else if lower.contains("deepseek") {
        (Icon::DeepSeek, DEEPSEEK_BLUE)
    } else if lower.contains("glm") || lower.contains("z.ai") {
        (Icon::Zai, [34, 37, 42])
    } else if lower.contains("opencode") {
        (Icon::OpenCode, [24, 24, 27])
    } else if lower.contains("cursor") {
        (Icon::Cursor, [11, 11, 13])
    } else {
        (Icon::Sparkles, accent())
    }
}

/// Renders the distinctive OpenCode geometric dark-framed block mark, or a standard brand badge.
fn draw_ai_badge(tile: &mut Content<'_>, icon: Icon, x: i32, y: i32, size: i32, color: Color) {
    if icon == Icon::OpenCode {
        let frame = [28, 28, 31];
        let inset = (size * 22 / 100).max(3);
        let top_h = ((size - inset * 2) * 32 / 100).max(3);
        tile.draw.fill([x, y, x + size, y + size], size / 6, frame);
        tile.draw.fill(
            [x + inset, y + inset, x + size - inset, y + inset + top_h],
            0,
            [244, 244, 245],
        );
        tile.draw.fill(
            [
                x + inset,
                y + inset + top_h,
                x + size - inset,
                y + size - inset,
            ],
            0,
            [188, 190, 196],
        );
        return;
    }
    tile.badge(icon, x, y, size, color);
    if matches!(icon, Icon::OpenAi | Icon::Gemini) {
        tile.draw
            .outline([x, y, x + size, y + size], size / 4, 1, tile.edge);
    }
}

/// 1. AI Limits: up to three stacked rows with mini per-provider icons, bars, reset times, and values.
fn draw_ai_limits(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let rows = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if compact {
        let sq = tile.squircle_box(rect);
        let [x0, y0, x1, y1] = sq;
        if rows.is_empty() {
            tile.badge(Icon::Sparkles, (x0 + x1) / 2 - 14, y0 + 8, 28, accent());
            tile.detail("AI", [x0 + 4, y0 + 40, x1 - 4, y1 - 6], 11);
            return;
        }
        let count = rows.len().min(3);
        if count == 3 {
            for (i, row) in rows.iter().take(3).enumerate() {
                let y = y0 + 6 + i as i32 * 19;
                let (icon, color) = mini_ai_brand(&row.label);
                draw_ai_badge(tile, icon, x0 + 6, y, 14, color);
                tile.right_text(&row.value, [x0 + 22, y - 1, x1 - 5, y + 14], 10);
                if let Some(pct) = row.percent {
                    tile.bar(x0 + 6, y + 15, x1 - x0 - 12, 2, pct, GREEN);
                }
            }
        } else {
            let start_y = if count == 1 {
                (y0 + y1) / 2 - 12
            } else {
                y0 + 9
            };
            for (i, row) in rows.iter().take(2).enumerate() {
                let y = start_y + i as i32 * 27;
                let (icon, color) = mini_ai_brand(&row.label);
                draw_ai_badge(tile, icon, x0 + 6, y, 16, color);
                tile.right_text(&row.value, [x0 + 24, y - 1, x1 - 5, y + 17], 11);
                if let Some(pct) = row.percent {
                    tile.bar(x0 + 6, y + 19, x1 - x0 - 12, 3, pct, GREEN);
                }
            }
        }
        return;
    }

    if rows.is_empty() {
        draw_ai_badge(tile, Icon::Claude, l + 14, t + 11, 16, CLAUDE_TERRA);
        draw_ai_badge(tile, Icon::OpenAi, l + 14, t + 30, 16, [250, 251, 253]);
        draw_ai_badge(tile, Icon::Gemini, l + 14, t + 49, 16, [250, 251, 253]);
        tile.name("AI Limits", [l + 40, t + 12, r - 12, t + 34], 14);
        let msg = match &view.usage {
            Some(Err(err)) => err.as_str(),
            _ => "Connect Claude, Codex, or Gemini",
        };
        tile.draw
            .left_caption(msg, [l + 40, t + 36, r - 12, b - 10], 11, tile.muted, false);
        return;
    }

    let count = rows.len().min(3) as i32;
    let row_h = if count == 3 { 22 } else { 28 };
    let badge_sz = if count == 3 { 16 } else { 20 };
    let text_sz = if count == 3 { 11 } else { 12 };
    let bar_h = if count == 3 { 4 } else { 5 };
    let start_y = t + ((b - t) - count * row_h) / 2;
    let w = r - l;
    let label_l = l + 12 + badge_sz + 6;
    for (i, row) in rows.iter().take(3).enumerate() {
        let y = start_y + i as i32 * row_h;
        let (icon, color) = mini_ai_brand(&row.label);
        draw_ai_badge(
            tile,
            icon,
            l + 12,
            y + (row_h - badge_sz) / 2,
            badge_sz,
            color,
        );
        let row_t = y + 2;
        let row_b = y + row_h - 2;
        if let Some(pct) = row.percent {
            let val_w = 38;
            let det_w = if w >= 240 && !row.detail.is_empty() {
                52
            } else {
                0
            };
            let label_w = if w >= 240 { 64 } else { 52 };
            let bar_l = label_l + label_w + 4;
            let bar_r = r - 12 - val_w - det_w - if det_w > 0 { 6 } else { 4 };
            tile.name(
                &row.label,
                [label_l, row_t, label_l + label_w, row_b],
                text_sz,
            );
            if bar_r - bar_l >= 20 {
                tile.bar(
                    bar_l,
                    y + (row_h - bar_h) / 2,
                    bar_r - bar_l,
                    bar_h,
                    pct,
                    GREEN,
                );
            }
            if det_w > 0 {
                tile.right_detail(
                    &row.detail,
                    [bar_r + 2, row_t, r - 12 - val_w - 4, row_b],
                    if count == 3 { 9 } else { 10 },
                );
            }
            tile.right_text(&row.value, [r - 12 - val_w, row_t, r - 12, row_b], text_sz);
        } else {
            let val_w = 50.min((r - 12 - label_l) * 36 / 100);
            let det_w = if w >= 240 && !row.detail.is_empty() {
                60
            } else {
                0
            };
            let label_r = (r - 12 - val_w - det_w - 6).max(label_l + 48);
            tile.name(&row.label, [label_l, row_t, label_r, row_b], text_sz);
            if det_w > 0 {
                tile.right_detail(
                    &row.detail,
                    [label_r + 2, row_t, r - 12 - val_w - 4, row_b],
                    if count == 3 { 9 } else { 10 },
                );
            }
            tile.right_text(&row.value, [r - 12 - val_w, row_t, r - 12, row_b], text_sz);
        }
    }
}

/// 2 & 9. Claude Usage (with bottom bar) and OpenCode Usage (big token count, no bar).
fn draw_single_meter_ai(
    tile: &mut Content<'_>,
    view: &WidgetView,
    rect: [i32; 4],
    compact: bool,
    icon: Icon,
    color: Color,
    with_bar: bool,
) {
    let [l, t, r, b] = rect;
    let first = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .and_then(|rows| rows.first());

    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        draw_ai_badge(tile, icon, cx - 14, sq[1] + 7, 28, color);
        let val = first.map_or("—", |row| row.value.as_str());
        tile.text(
            val,
            [sq[0] + 4, sq[1] + 38, sq[2] - 4, sq[1] + 56],
            if val.len() > 5 { 11 } else { 14 },
        );
        if with_bar && let Some(pct) = first.and_then(|row| row.percent) {
            tile.bar(sq[0] + 10, sq[3] - 10, sq[2] - sq[0] - 20, 4, pct, GREEN);
        }
        return;
    }

    draw_ai_badge(tile, icon, l + 12, t + 11, 52, color);
    let text_l = l + 74;
    let text_r = r - 14;
    match first {
        Some(row) => {
            let split = text_l + (text_r - text_l) * 55 / 100;
            tile.name(&row.label, [text_l, t + 8, split, t + 26], 13);
            tile.right_detail(&row.detail, [split, t + 8, text_r, t + 26], 11);
            if with_bar {
                tile.name(&row.value, [text_l, t + 26, text_r, t + 52], 22);
                tile.bar(
                    text_l,
                    b - 15,
                    (text_r - text_l).max(24),
                    6,
                    row.percent.unwrap_or(0),
                    GREEN,
                );
            } else {
                tile.name(&row.value, [text_l, t + 30, text_r, b - 10], 24);
            }
        }
        None => {
            tile.name(view.kind.name(), [text_l, t + 12, text_r, t + 34], 14);
            let msg = match &view.usage {
                Some(Err(err)) => err.as_str(),
                _ => "Loading…",
            };
            tile.draw
                .left_caption(msg, [text_l, t + 36, text_r, b - 10], 11, tile.muted, false);
        }
    }
}

/// 3–8, 10–11. Multi-row AI widgets (Claude Plan, ChatGPT, Gemini, Grok, DeepSeek, GLM, OpenCode Plan, Cursor).
fn draw_ai_rows(
    tile: &mut Content<'_>,
    view: &WidgetView,
    rect: [i32; 4],
    compact: bool,
    icon: Icon,
    color: Color,
    suppress_bars: bool,
) {
    let [l, t, r, b] = rect;
    let rows = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        draw_ai_badge(tile, icon, cx - 14, sq[1] + 7, 28, color);
        let val = rows.first().map_or("—", |row| row.value.as_str());
        tile.text(
            val,
            [sq[0] + 4, sq[1] + 38, sq[2] - 4, sq[1] + 56],
            if val.len() > 5 { 11 } else { 14 },
        );
        if !suppress_bars && let Some(pct) = rows.first().and_then(|row| row.percent) {
            tile.bar(sq[0] + 10, sq[3] - 10, sq[2] - sq[0] - 20, 4, pct, GREEN);
        }
        return;
    }

    let badge_sz = if r - l >= 240 { 52 } else { 44 };
    draw_ai_badge(
        tile,
        icon,
        l + 12,
        t + ((b - t) - badge_sz) / 2,
        badge_sz,
        color,
    );
    let text_l = l + 12 + badge_sz + 10;
    let text_r = r - 12;

    if rows.is_empty() {
        tile.name(view.kind.name(), [text_l, t + 12, text_r, t + 34], 14);
        let msg = match &view.usage {
            Some(Err(err)) => err.as_str(),
            _ => "Loading…",
        };
        tile.draw
            .left_caption(msg, [text_l, t + 36, text_r, b - 10], 11, tile.muted, false);
        return;
    }

    let count = rows.len().min(3) as i32;
    let row_h = if count == 3 { 20 } else { 24 };
    let start_y = t + ((b - t) - count * row_h) / 2;
    let wide = r - l >= 240;

    for (i, row) in rows.iter().take(3).enumerate() {
        let y = start_y + i as i32 * row_h;
        if !suppress_bars && let Some(pct) = row.percent {
            let val_w = 34;
            let det_w = if wide && !row.detail.is_empty() {
                48
            } else {
                0
            };
            let label_w = if wide { 56 } else { 48 };
            let bar_l = text_l + label_w + 4;
            let bar_r = text_r - val_w - det_w - if det_w > 0 { 6 } else { 4 };
            tile.name(
                &row.label,
                [text_l, y + 1, text_l + label_w, y + row_h - 1],
                11,
            );
            if bar_r - bar_l >= 18 {
                tile.bar(bar_l, y + row_h / 2 - 2, bar_r - bar_l, 4, pct, GREEN);
            }
            if det_w > 0 {
                tile.right_detail(
                    &row.detail,
                    [bar_r + 2, y + 1, text_r - val_w - 4, y + row_h - 1],
                    9,
                );
            }
            tile.right_text(
                &row.value,
                [text_r - val_w, y + 1, text_r, y + row_h - 1],
                11,
            );
        } else {
            let val_w = 64.min((text_r - text_l) * 40 / 100);
            let det_w = if wide && !row.detail.is_empty() {
                54
            } else {
                0
            };
            let label_r = (text_r - val_w - det_w - 6).max(text_l + 48);
            tile.name(&row.label, [text_l, y + 1, label_r, y + row_h - 1], 11);
            if det_w > 0 {
                tile.right_detail(
                    &row.detail,
                    [label_r + 2, y + 1, text_r - val_w - 4, y + row_h - 1],
                    9,
                );
            }
            tile.right_text(
                &row.value,
                [text_r - val_w, y + 1, text_r, y + row_h - 1],
                11,
            );
        }
    }
}

/// 12. Day Timeline: date + PC hours + focus rounds over 16-slot stacked hourly activity bar & now line.
fn draw_day_timeline(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let total_mins: u32 = view.screen_hours.iter().map(|&s| u32::from(s)).sum::<u32>() / 60;
    let time_str = if total_mins >= 60 {
        format!("{}h {}m", total_mins / 60, total_mins % 60)
    } else {
        format!("{total_mins}m")
    };
    let day_name = DAYS[usize::from(view.weekday) % 7];
    let month_name = MONTHS_SHORT[usize::from(view.month.saturating_sub(1)) % 12];
    let date_label = format!("{day_name} {} {month_name}", view.day);

    if compact {
        let sq = tile.squircle_box(rect);
        tile.detail(day_name, [sq[0] + 4, sq[1] + 6, sq[2] - 4, sq[1] + 20], 9);
        tile.text(
            &time_str,
            [sq[0] + 4, sq[1] + 19, sq[2] - 4, sq[1] + 39],
            13,
        );
        tile.activity(
            sq[0] + 8,
            sq[3] - 8,
            sq[2] - sq[0] - 16,
            18,
            &view.screen_hours,
            2,
        );
        return;
    }

    tile.name(&date_label, [l + 14, t + 6, l + 120, t + 23], 12);
    let right_summary = format!("{time_str} on the PC");
    tile.right_detail(&right_summary, [l + 110, t + 6, r - 14, t + 23], 10);

    // 16 hourly slots (06:00..22:00) with stacked colored activity blocks + now marker line.
    let slots = 16usize;
    let strip_l = l + 14;
    let strip_r = r - 14;
    let base_y = b - 14;
    let max_h = 26;
    let slot_w = ((strip_r - strip_l) as f32 / slots as f32).max(4.0);
    let bar_w = (slot_w - 3.0).max(2.0).round() as i32;
    let colors = [
        crate::theme::skin().accent,
        [245, 158, 11],
        [34, 197, 94],
        [168, 85, 247],
    ];

    for s in 0..slots {
        let hour = 6 + s;
        let x = strip_l + (s as f32 * slot_w).round() as i32;
        tile.draw
            .fill([x, base_y - 2, x + bar_w, base_y], 1, tile.track);
        let secs = u32::from(view.screen_hours.get(hour).copied().unwrap_or(0));
        if secs > 0 {
            let total_h = ((secs * max_h as u32) / 3600).clamp(4, max_h as u32) as i32;
            let primary_h = (total_h * 62 / 100).max(2);
            let accent_h = (total_h - primary_h).max(1);
            let primary_col = colors[s % colors.len()];
            let top_col = colors[(s + 1) % colors.len()];
            tile.draw
                .fill([x, base_y - primary_h, x + bar_w, base_y], 2, primary_col);
            tile.draw.fill(
                [x, base_y - total_h, x + bar_w, base_y - primary_h],
                1,
                top_col,
            );
            if secs >= 1500 {
                // Focus session underline pill
                tile.draw
                    .fill([x + 2, base_y + 3, x + bar_w - 2, base_y + 6], 1, RED);
            }
            let _ = accent_h;
        }
        // Current hour indicator line & dot
        if usize::from(view.hour) == hour {
            let nx = x + bar_w / 2;
            tile.draw.stroke(
                [nx, t + 28],
                [nx, base_y + 6],
                2,
                crate::theme::skin().accent,
            );
            tile.draw.fill(
                [nx - 3, base_y + 4, nx + 3, base_y + 10],
                3,
                crate::theme::skin().accent,
            );
        }
    }
    // Sunrise / sunset markers above the timeline
    let sun_x = strip_l + (slot_w * 1.5) as i32;
    let set_x = strip_l + (slot_w * 12.5) as i32;
    tile.draw
        .fill([sun_x - 2, t + 26, sun_x + 2, t + 30], 2, accent());
    tile.draw
        .outline([set_x - 3, t + 25, set_x + 3, t + 31], 3, 2, ORANGE);
}

/// 13. Screen Time: blue watch silhouette + bold duration + 24-hour blue sparkline bars.
fn draw_screen_time(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        draw_watch_icon(tile, cx, sq[1] + 22, 22);
        tile.text(
            &view.value,
            [sq[0] + 4, sq[1] + 40, sq[2] - 4, sq[3] - 6],
            if view.value.len() > 5 { 11 } else { 14 },
        );
        return;
    }

    draw_watch_icon(tile, l + 34, (t + b) / 2, 34);
    let mid = l + 62 + ((r - l) - 72) * 52 / 100;
    tile.draw.left_caption(
        "Screen Time",
        [l + 62, t + 11, mid, t + 29],
        12,
        tile.muted,
        true,
    );
    tile.name(&view.value, [l + 62, t + 28, mid, t + 62], 23);
    tile.activity(
        mid + 6,
        b - 16,
        (r - mid - 18).max(36),
        34,
        &view.screen_hours,
        1,
    );
}

fn draw_watch_icon(tile: &mut Content<'_>, cx: i32, cy: i32, size: i32) {
    let strap_w = (size * 44 / 100).max(8);
    let strap_h = (size * 98 / 100).max(20);
    tile.draw.fill(
        [
            cx - strap_w / 2,
            cy - strap_h / 2,
            cx + strap_w / 2,
            cy + strap_h / 2,
        ],
        4,
        [29, 122, 252],
    );
    let case_w = (size * 76 / 100).max(14);
    let case_h = (size * 68 / 100).max(14);
    tile.draw.fill(
        [
            cx - case_w / 2,
            cy - case_h / 2,
            cx + case_w / 2,
            cy + case_h / 2,
        ],
        case_w / 3,
        [96, 165, 250],
    );
    let hand = (case_h / 4).max(3);
    tile.draw
        .stroke([cx, cy], [cx, cy - hand], 2, [29, 78, 216]);
    tile.draw
        .stroke([cx, cy], [cx + hand - 1, cy + hand / 2], 2, [29, 78, 216]);
}

// Pomodoro: dark charcoal pill with red/green accent border, round counter, big white timer,
// skip circle, and bright red play/pause circle.
fn draw_pomodoro(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let accent = if view.pomodoro_focus {
        [244, 63, 62]
    } else {
        GREEN
    };
    let time_str = format_mm_ss(view.pomodoro_remaining);
    let phase = if view.pomodoro_focus {
        "Focus"
    } else {
        "Break"
    };

    if compact {
        let sq = tile.squircle_box(rect);
        let rad = ((sq[2] - sq[0]) * 24 / 100).max(10);
        tile.draw.fill(sq, rad, [28, 28, 30]);
        tile.draw.outline(sq, rad, 2, accent);
        tile.draw.caption(
            phase,
            [sq[0] + 4, sq[1] + 10, sq[2] - 4, sq[1] + 26],
            10,
            accent,
            true,
        );
        tile.draw.caption(
            &time_str,
            [sq[0] + 4, sq[1] + 28, sq[2] - 4, sq[3] - 12],
            16,
            WHITE,
            true,
        );
        return;
    }

    let card = [l + 4, t + 4, r - 4, b - 4];
    tile.draw.fill(card, 18, [28, 28, 30]);
    tile.draw.outline(card, 18, 2, accent);
    tile.draw
        .left_caption(phase, [l + 18, t + 10, l + 72, t + 28], 13, accent, true);
    tile.draw.left_caption(
        &format!("{}/4", view.pomodoro_round.clamp(1, 4)),
        [l + 68, t + 10, l + 110, t + 28],
        12,
        [156, 163, 175],
        false,
    );
    tile.draw
        .left_caption(&time_str, [l + 18, t + 28, r - 92, b - 10], 26, WHITE, true);

    let cy = (t + b) / 2;
    let play_r = 19;
    let play_cx = r - 14 - play_r;
    let skip_r = 14;
    let skip_cx = play_cx - play_r - 8 - skip_r;
    if skip_cx - skip_r > l + 106 {
        tile.draw.fill(
            [skip_cx - skip_r, cy - skip_r, skip_cx + skip_r, cy + skip_r],
            skip_r,
            [50, 52, 58],
        );
        tile.draw.icon(
            Icon::SkipForward,
            [skip_cx - 7, cy - 7, skip_cx + 7, cy + 7],
            WHITE,
        );
    }
    tile.draw.fill(
        [play_cx - play_r, cy - play_r, play_cx + play_r, cy + play_r],
        play_r,
        accent,
    );
    let icon = if view.pomodoro_running {
        Icon::PauseSolid
    } else {
        Icon::PlaySolid
    };
    tile.draw
        .icon(icon, [play_cx - 7, cy - 7, play_cx + 7, cy + 7], WHITE);
}

/// 15. Timer: blue-bordered light pill with blue label, bold countdown, and blue play/pause circle.
fn draw_timer(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let blue = crate::theme::skin().accent;
    let time_str = format_mm_ss(view.timer_remaining);

    if compact {
        let sq = tile.squircle_box(rect);
        let rad = ((sq[2] - sq[0]) * 24 / 100).max(10);
        tile.draw.outline(sq, rad, 2, blue);
        tile.draw.caption(
            "Timer",
            [sq[0] + 4, sq[1] + 10, sq[2] - 4, sq[1] + 26],
            10,
            blue,
            true,
        );
        tile.text(
            &time_str,
            [sq[0] + 4, sq[1] + 28, sq[2] - 4, sq[3] - 12],
            16,
        );
        return;
    }

    let card = [l + 4, t + 4, r - 4, b - 4];
    tile.draw.fill(card, 18, tile.surface);
    tile.draw.outline(card, 18, 2, blue);
    tile.draw
        .left_caption("Timer", [l + 18, t + 10, r - 66, t + 28], 13, blue, true);
    tile.name(&time_str, [l + 18, t + 28, r - 66, b - 10], 26);

    let cy = (t + b) / 2;
    let play_r = 19;
    let play_cx = r - 14 - play_r;
    tile.draw.fill(
        [play_cx - play_r, cy - play_r, play_cx + play_r, cy + play_r],
        play_r,
        blue,
    );
    let icon = if view.timer_running {
        Icon::PauseSolid
    } else {
        Icon::PlaySolid
    };
    tile.draw
        .icon(icon, [play_cx - 7, cy - 7, play_cx + 7, cy + 7], WHITE);
}

/// 16. Stopwatch: amber label + bold time + amber circular play/pause button.
fn draw_stopwatch(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let display = if view.value.is_empty() {
        "0:00"
    } else {
        view.value.as_str()
    };

    if compact {
        let sq = tile.squircle_box(rect);
        tile.draw.caption(
            "Watch",
            [sq[0] + 4, sq[1] + 10, sq[2] - 4, sq[1] + 26],
            10,
            ORANGE,
            true,
        );
        tile.text(
            display,
            [sq[0] + 4, sq[1] + 28, sq[2] - 4, sq[3] - 14],
            if display.len() > 5 { 12 } else { 16 },
        );
        if view.active {
            tile.bar(sq[0] + 16, sq[3] - 11, sq[2] - sq[0] - 32, 3, 100, ORANGE);
        }
        return;
    }

    tile.draw.left_caption(
        "Stopwatch",
        [l + 18, t + 10, r - 66, t + 28],
        13,
        ORANGE,
        true,
    );
    tile.name(display, [l + 18, t + 28, r - 66, b - 10], 26);
    let cy = (t + b) / 2;
    let play_r = 19;
    let play_cx = r - 14 - play_r;
    tile.draw.fill(
        [play_cx - play_r, cy - play_r, play_cx + play_r, cy + play_r],
        play_r,
        ORANGE,
    );
    let icon = if view.active {
        Icon::PauseSolid
    } else {
        Icon::PlaySolid
    };
    tile.draw
        .icon(icon, [play_cx - 7, cy - 7, play_cx + 7, cy + 7], WHITE);
}

/// 17. Todos: blue progress ring with open count + hollow checkbox + next open task.
fn draw_todos(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let pct = if view.todos_total > 0 {
        let done = view.todos_total.saturating_sub(view.todos_open);
        let completed_pct = (done * 100) / view.todos_total;
        completed_pct.max(if view.todos_open > 0 { 65 } else { 100 }) as u8
    } else {
        0
    };
    let blue = crate::theme::skin().accent;
    let count_str = view.todos_open.to_string();

    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        let cy = (sq[1] + sq[3]) / 2;
        tile.ring_progress(cx, cy, 22.0, 4, pct, blue);
        tile.text(&count_str, [cx - 18, cy - 11, cx + 18, cy + 11], 17);
        return;
    }

    let rcx = l + 36;
    let rcy = (t + b) / 2;
    tile.ring_progress(rcx, rcy, 20.0, 4, pct, blue);
    tile.text(&count_str, [rcx - 16, rcy - 10, rcx + 16, rcy + 10], 16);

    let chk_cx = l + 76;
    tile.draw
        .outline([chk_cx - 8, rcy - 8, chk_cx + 8, rcy + 8], 8, 2, tile.muted);
    let title = if !view.todos_next.is_empty() {
        view.todos_next.as_str()
    } else if view.todos_total > 0 {
        "All tasks completed"
    } else {
        "Click to add a todo"
    };
    tile.name(title, [chk_cx + 14, rcy - 12, r - 12, rcy + 12], 13);
}

/// 18. Notes: yellow-top ruled notepad icon + bold title + snippet + edit icon button.
fn draw_notes(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        draw_notepad_icon(tile, cx - 18, sq[1] + 10, 36);
        let title = if view.note_title.is_empty() {
            "Notes"
        } else {
            view.note_title.as_str()
        };
        tile.detail(title, [sq[0] + 4, sq[1] + 50, sq[2] - 4, sq[3] - 4], 9);
        return;
    }

    draw_notepad_icon(tile, l + 14, t + 14, 48);
    let edit_l = r - 42;
    let title = if view.note_title.is_empty() {
        "Notes"
    } else {
        view.note_title.as_str()
    };
    let body = if !view.note_body.is_empty() {
        view.note_body.as_str()
    } else if view.note_title.is_empty() {
        "Click to write a note"
    } else {
        "Click to edit note"
    };
    tile.name(title, [l + 72, t + 12, edit_l - 8, t + 34], 14);
    tile.draw.left_caption(
        body,
        [l + 72, t + 35, edit_l - 8, b - 10],
        11,
        tile.muted,
        false,
    );

    let cy = (t + b) / 2;
    tile.draw.icon(
        Icon::SquarePen,
        [edit_l + 6, cy - 9, edit_l + 24, cy + 9],
        tile.ink,
    );
}

fn draw_notepad_icon(tile: &mut Content<'_>, x: i32, y: i32, size: i32) {
    let rad = (size * 22 / 100).max(6);
    tile.draw
        .fill([x, y, x + size, y + size], rad, [248, 247, 242]);
    let header_h = (size * 28 / 100).max(8);
    tile.draw
        .fill([x, y, x + size, y + header_h], rad, [250, 204, 21]);
    tile.draw.fill(
        [x, y + header_h - 3, x + size, y + header_h],
        0,
        [234, 179, 8],
    );
    for i in 1..=3 {
        let ly = y + header_h + i * (size - header_h) / 4;
        tile.draw
            .stroke([x + 3, ly], [x + size - 3, ly], 1, [224, 222, 214]);
    }
    tile.draw
        .outline([x, y, x + size, y + size], rad, 1, tile.edge);
}

/// 19. Calendar: TUE/20 date square + blue calendar badge + next event title & time.
fn draw_calendar(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let wday = DAYS[usize::from(view.weekday) % 7].to_ascii_uppercase();
    let day_num = view.day.to_string();

    if compact {
        let sq = tile.squircle_box(rect);
        tile.draw.caption(
            &wday,
            [sq[0] + 4, sq[1] + 9, sq[2] - 4, sq[1] + 25],
            11,
            RED,
            true,
        );
        tile.text(&day_num, [sq[0] + 4, sq[1] + 24, sq[2] - 4, sq[3] - 8], 26);
        return;
    }

    let badge_bg = if tile.dark_mode {
        tile.track
    } else {
        [226, 230, 236]
    };
    tile.draw
        .fill([l + 12, t + 12, l + 62, t + 64], 12, badge_bg);
    tile.draw
        .caption(&wday, [l + 12, t + 15, l + 62, t + 32], 10, RED, true);
    tile.text(&day_num, [l + 12, t + 30, l + 62, t + 60], 22);

    let first = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .and_then(|rows| rows.first());
    let (title, sub) = match first {
        Some(row) if row.value != "No data" => (row.value.as_str(), row.detail.as_str()),
        _ => ("No events today", "Open calendar to add"),
    };
    tile.badge(Icon::Calendar, l + 72, t + 15, 18, [37, 99, 235]);
    tile.name(title, [l + 96, t + 12, r - 12, t + 35], 14);
    tile.draw
        .left_caption(sub, [l + 72, t + 40, r - 52, b - 10], 11, tile.muted, false);
}

/// 20. WhatsApp: green WhatsApp rounded badge + big unread count + last sender.
fn draw_whatsapp(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let first = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .and_then(|rows| rows.first());
    let (count, sender) = match first {
        Some(row) if row.value != "No data" => (row.value.as_str(), row.detail.as_str()),
        _ => ("0", "No unread"),
    };

    if compact {
        let sq = tile.squircle_box(rect);
        let cx = (sq[0] + sq[2]) / 2;
        tile.badge(Icon::WhatsApp, cx - 14, sq[1] + 7, 28, WHATSAPP_GREEN);
        tile.text(count, [sq[0] + 4, sq[1] + 38, sq[2] - 4, sq[3] - 6], 16);
        return;
    }

    tile.badge(Icon::WhatsApp, l + 12, t + 11, 52, WHATSAPP_GREEN);
    tile.name(count, [l + 76, t + 8, r - 12, t + 42], 24);
    tile.draw.left_caption(
        sender,
        [l + 76, t + 42, r - 12, b - 8],
        13,
        tile.muted,
        false,
    );
}

/// 21. Currency: base amount & big converted figure on left, stacked `USD ⇅ EUR` pills on right.
fn draw_currency(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4], compact: bool) {
    let [l, t, r, b] = rect;
    let first = view
        .usage
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .and_then(|rows| rows.first());
    let (base_code, target_code, converted) = match first {
        Some(row) if row.value != "No data" => {
            let (a, c) = row
                .label
                .split_once('/')
                .or_else(|| row.label.split_once('→'))
                .unwrap_or(("USD", "EUR"));
            (a.trim(), c.trim(), row.value.as_str())
        }
        _ => ("USD", "EUR", "—"),
    };

    if compact {
        let sq = tile.squircle_box(rect);
        tile.detail(
            &format!("{base_code}/{target_code}"),
            [sq[0] + 4, sq[1] + 10, sq[2] - 4, sq[1] + 26],
            10,
        );
        tile.text(
            converted,
            [sq[0] + 4, sq[1] + 28, sq[2] - 4, sq[3] - 10],
            if converted.len() > 5 { 11 } else { 15 },
        );
        return;
    }

    let right_col = r - 66;
    tile.draw.left_caption(
        "1",
        [l + 16, t + 11, right_col - 6, t + 30],
        14,
        tile.muted,
        true,
    );
    tile.name(
        converted,
        [l + 16, t + 31, right_col - 6, b - 10],
        if converted.len() > 8 { 19 } else { 23 },
    );

    let pill_bg = if tile.dark_mode {
        tile.track
    } else {
        [230, 234, 240]
    };
    tile.draw
        .fill([right_col, t + 8, r - 12, t + 28], 8, pill_bg);
    tile.text(base_code, [right_col, t + 8, r - 12, t + 28], 11);
    tile.detail("⇅", [right_col, t + 28, r - 12, t + 48], 12);
    tile.draw
        .fill([right_col, t + 48, r - 12, b - 8], 8, pill_bg);
    tile.text(target_code, [right_col, t + 48, r - 12, b - 8], 11);
}

fn format_mm_ss(total_secs: u32) -> String {
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}
