mod ai_prod;
mod apps_world;
mod finance_web;
mod system;

use crate::{
    widget_icons::{Dancer, Icon, Pose},
    widgets::{Visualizer, VisualizerColor, VisualizerSize, Widget, WidgetView},
};

pub(crate) type Color = [u8; 3];
/// The accent colour chosen in Appearance.
pub(crate) fn accent() -> Color {
    crate::theme::skin().accent
}
pub(crate) const SKY: Color = [56, 189, 248];
pub(crate) const GREEN: Color = [34, 197, 94];
pub(crate) const DEEP_GREEN: Color = [22, 138, 68];
pub(crate) const ORANGE: Color = [245, 158, 11];
pub(crate) const RED: Color = [239, 68, 68];
pub(crate) const PURPLE: Color = [139, 92, 246];
pub(crate) const WHITE: Color = [255; 3];
pub(crate) const DARK: Color = [24, 27, 32];
pub(crate) const MEDIA: Color = [130, 72, 146];

pub trait TileCanvas {
    fn fill(&mut self, rect: [i32; 4], radius: i32, color: Color);
    fn outline(&mut self, rect: [i32; 4], radius: i32, width: i32, color: Color);
    fn stroke(&mut self, from: [i32; 2], to: [i32; 2], width: i32, color: Color);
    /// A switch that is on. Canvases with real glass make a liquid bead of it.
    fn bead(&mut self, rect: [i32; 4], radius: i32, color: Color) {
        self.fill(rect, radius, color);
    }
    fn icon(&mut self, icon: Icon, rect: [i32; 4], ink: Color);
    /// A round-capped arc, in degrees clockwise from 3 o'clock. Canvases that can
    /// only join straight strokes keep this default.
    fn arc(
        &mut self,
        [cx, cy]: [i32; 2],
        radius: f32,
        [start, end]: [f32; 2],
        width: i32,
        color: Color,
    ) {
        let steps = (((end - start).abs() / 8.0).ceil() as i32).clamp(4, 48);
        let point = |i: i32| {
            let angle = (start + (end - start) * i as f32 / steps as f32).to_radians();
            [
                cx + (radius * angle.cos()).round() as i32,
                cy + (radius * angle.sin()).round() as i32,
            ]
        };
        for i in 0..steps {
            self.stroke(point(i), point(i + 1), width, color);
        }
    }
    /// Fills a rounded box with liquid up to `percent`, its surface a wave.
    fn liquid(
        &mut self,
        [left, top, right, bottom]: [i32; 4],
        radius: i32,
        percent: u8,
        _phase: f32,
        [_, deep]: [Color; 2],
    ) {
        let level = bottom - (bottom - top) * i32::from(percent.min(100)) / 100;
        self.fill([left, level, right, bottom], radius, deep);
    }
    fn dancer(&mut self, dancer: Dancer, rect: [i32; 4]);
    fn caption(&mut self, text: &str, rect: [i32; 4], size: i32, color: Color, bold: bool);
    fn left_caption(&mut self, text: &str, rect: [i32; 4], size: i32, color: Color, bold: bool);
    fn right_caption(&mut self, text: &str, rect: [i32; 4], size: i32, color: Color, bold: bool);
}

pub const PREVIEW_SIZE: [i32; 2] = [296, 76];
pub const MEDIUM_SIZE: [i32; 2] = [216, 76];
pub const COMPACT_SIZE: [i32; 2] = [72, 76];

pub(crate) struct Content<'a> {
    pub(crate) draw: &'a mut dyn TileCanvas,
    pub(crate) ink: Color,
    pub(crate) muted: Color,
    pub(crate) track: Color,
    pub(crate) surface: Color,
    pub(crate) edge: Color,
    pub(crate) dark_mode: bool,
}

impl Content<'_> {
    pub(crate) fn name(&mut self, value: &str, bounds: [i32; 4], size: i32) {
        self.draw.left_caption(value, bounds, size, self.ink, true);
    }

    /// Sets `text` on `baseline` from `x` and returns where it ends.
    pub(crate) fn run(
        &mut self,
        text: &str,
        [x, baseline]: [i32; 2],
        size: i32,
        color: Color,
        bold: bool,
    ) -> i32 {
        let width = crate::theme::text_width(text, size, if bold { 700 } else { 400 });
        let top = baseline - (size * 13 + 5) / 10;
        self.draw.left_caption(
            text,
            [x, top, x + width + 4, top + (size * 17 + 5) / 10],
            size,
            color,
            bold,
        );
        x + width
    }

    pub(crate) fn right_text(&mut self, value: &str, bounds: [i32; 4], size: i32) {
        self.draw.right_caption(value, bounds, size, self.ink, true);
    }

    pub(crate) fn right_detail(&mut self, value: &str, bounds: [i32; 4], size: i32) {
        self.draw
            .right_caption(value, bounds, size, self.muted, false);
    }

    pub(crate) fn text(&mut self, value: &str, bounds: [i32; 4], size: i32) {
        self.draw.caption(value, bounds, size, self.ink, true);
    }

    pub(crate) fn detail(&mut self, value: &str, bounds: [i32; 4], size: i32) {
        self.draw.caption(value, bounds, size, self.muted, false);
    }

    pub(crate) fn bar(&mut self, x: i32, y: i32, width: i32, height: i32, pct: u8, color: Color) {
        self.draw
            .fill([x, y, x + width, y + height], height / 2, self.track);
        let filled = width * i32::from(pct.min(100)) / 100;
        if filled > 0 {
            self.draw.fill(
                [x, y, x + filled.max(height.min(width)), y + height],
                height / 2,
                color,
            );
        }
    }

    /// Returns a centered 68×68 squircle bounding box inside `rect` and paints its soft base.
    pub(crate) fn squircle_box(&mut self, rect: [i32; 4]) -> [i32; 4] {
        let [l, t, r, b] = rect;
        let size = (r - l - 4).min(b - t - 6).clamp(40, 68);
        let x = (l + r - size) / 2;
        let y = (t + b - size) / 2;
        let box_rect = [x, y, x + size, y + size];
        let radius = (size * 24 / 100).max(10);
        self.draw.fill(box_rect, radius, self.surface);
        self.draw.outline(box_rect, radius, 1, self.edge);
        box_rect
    }

    /// Draws an arc from `start_deg` to `end_deg` (degrees, 0° = 3 o'clock, -90° = 12 o'clock,
    /// increasing clockwise).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn arc_stroke(
        &mut self,
        cx: i32,
        cy: i32,
        radius: f32,
        start_deg: f32,
        end_deg: f32,
        width: i32,
        color: Color,
    ) {
        if (end_deg - start_deg).abs() >= 0.5 {
            self.draw
                .arc([cx, cy], radius, [start_deg, end_deg], width, color);
        }
    }

    /// Full 360° circular progress ring starting at 12 o'clock clockwise.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ring_progress(
        &mut self,
        cx: i32,
        cy: i32,
        radius: f32,
        width: i32,
        pct: u8,
        color: Color,
    ) {
        self.arc_stroke(cx, cy, radius, -90.0, 270.0, width, self.track);
        let clamped = pct.min(100);
        if clamped > 0 {
            let sweep = 360.0 * f32::from(clamped) / 100.0;
            self.arc_stroke(cx, cy, radius, -90.0, -90.0 + sweep, width, color);
        }
    }

    /// Draws a grid of circular dots, filled sequentially (`bottom_up` fills from bottom row upward).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dot_grid(
        &mut self,
        rect: [i32; 4],
        cols: usize,
        rows: usize,
        filled: usize,
        bottom_up: bool,
        on_color: Color,
        off_color: Color,
    ) {
        if cols == 0 || rows == 0 {
            return;
        }
        let [l, t, r, b] = rect;
        let w = (r - l).max(1) as f32;
        let h = (b - t).max(1) as f32;
        let cell_w = w / cols as f32;
        let cell_h = h / rows as f32;
        let diam = (cell_w.min(cell_h) * 0.72).max(2.0).round() as i32;
        let rad = (diam / 2).max(1);
        for row in 0..rows {
            for col in 0..cols {
                let idx = if bottom_up {
                    (rows - 1 - row) * cols + col
                } else {
                    row * cols + col
                };
                let cx = l + ((col as f32 + 0.5) * cell_w).round() as i32;
                let cy = t + ((row as f32 + 0.5) * cell_h).round() as i32;
                let color = if idx < filled { on_color } else { off_color };
                self.draw
                    .fill([cx - rad, cy - rad, cx + rad, cy + rad], rad, color);
            }
        }
    }

    /// Crisp 3×5 dot-matrix digits (`0`..`9` and `-`) centered horizontally at `cx`.
    pub(crate) fn dot_matrix_number(
        &mut self,
        text: &str,
        cx: i32,
        top: i32,
        dot: i32,
        step: i32,
        color: Color,
    ) {
        let chars: Vec<char> = text.chars().take(3).collect();
        if chars.is_empty() {
            return;
        }
        let glyph_w = 3 * step;
        let char_gap = step;
        let total_w = chars.len() as i32 * glyph_w + (chars.len() as i32 - 1) * char_gap;
        let start_x = cx - total_w / 2;
        let rad = (dot / 2).max(1);
        for (ci, ch) in chars.into_iter().enumerate() {
            let bits = dot_matrix_glyph(ch);
            let gx = start_x + ci as i32 * (glyph_w + char_gap);
            for (row, &row_bits) in bits.iter().enumerate() {
                for col in 0..3 {
                    if (row_bits >> (2 - col)) & 1 == 1 {
                        let px = gx + col * step;
                        let py = top + row as i32 * step;
                        self.draw.fill([px, py, px + dot, py + dot], rad, color);
                    }
                }
            }
        }
    }

    /// Draws a smooth line sparkline with soft gradient fill underneath and optional end dot.
    pub(crate) fn area_sparkline(
        &mut self,
        series: &[f64],
        rect: [i32; 4],
        stroke_color: Color,
        show_fill: bool,
        show_end_dot: bool,
    ) {
        let [l, t, r, b] = rect;
        if r - l < 8 || b - t < 6 {
            return;
        }
        let pts: Vec<f64> = series.iter().copied().filter(|v| v.is_finite()).collect();
        let pts = &pts[pts.len().saturating_sub(28)..];
        if pts.len() < 2 {
            let mid_y = b - 4;
            self.draw.stroke([l, mid_y], [r, mid_y], 2, stroke_color);
            return;
        }
        let low = pts.iter().copied().fold(f64::INFINITY, f64::min);
        let high = pts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let span = (high - low).max(1e-6);
        let pad_top = 3.0;
        let pad_bot = 3.0;
        let usable_h = ((b - t) as f64 - pad_top - pad_bot).max(2.0);
        let coords: Vec<[i32; 2]> = pts
            .iter()
            .enumerate()
            .map(|(i, &val)| {
                let frac_x = i as f64 / (pts.len() - 1) as f64;
                let frac_y = if (high - low).abs() < 1e-6 {
                    0.35
                } else {
                    (val - low) / span
                };
                let x = l + (frac_x * (r - l) as f64).round() as i32;
                let y = b - pad_bot as i32 - (frac_y * usable_h).round() as i32;
                [x, y.clamp(t + 1, b - 1)]
            })
            .collect();

        if show_fill {
            let base = self.surface;
            let steps = ((r - l) / 3).clamp(8, 64);
            for s in 0..steps {
                let x0 = l + s * (r - l) / steps;
                let x1 = (l + (s + 1) * (r - l) / steps).max(x0 + 1);
                let mx = (x0 + x1) / 2;
                let top_y = interpolate_y(&coords, mx);
                let col_h = (b - top_y).max(0);
                if col_h <= 1 {
                    continue;
                }
                let bands = 4.min(col_h);
                for band in 0..bands {
                    let y0 = top_y + band * col_h / bands;
                    let y1 = (top_y + (band + 1) * col_h / bands).max(y0 + 1);
                    let weight = 0.28 * (1.0 - band as f32 / bands as f32);
                    let shade = crate::glass::mix(base, stroke_color, weight);
                    self.draw.fill([x0, y0, x1, y1], 0, shade);
                }
            }
        }

        for pair in coords.windows(2) {
            self.draw.stroke(pair[0], pair[1], 2, stroke_color);
        }
        if show_end_dot && let Some(&[ex, ey]) = coords.last() {
            self.draw
                .fill([ex - 3, ey - 3, ex + 3, ey + 3], 3, stroke_color);
        }
    }

    /// Thick rounded-pill slider track (used by Brightness and Audio Output).
    pub(crate) fn pill_slider(&mut self, rect: [i32; 4], pct: Option<u8>, fill_color: Color) {
        let [l, t, r, b] = rect;
        let h = (b - t).max(4);
        let rad = h / 2;
        self.draw.fill(rect, rad, self.track);
        if let Some(p) = pct {
            let clamped = p.min(100);
            if clamped > 0 {
                let w = ((r - l) * i32::from(clamped) / 100).max(h.min(r - l));
                self.draw.fill([l, t, l + w, b], rad, fill_color);
            }
        }
    }

    pub(crate) fn activity(
        &mut self,
        left: i32,
        baseline: i32,
        width: i32,
        height: i32,
        hours: &[u16; 24],
        bucket: usize,
    ) {
        let step = (width / (hours.len() / bucket).max(1) as i32).max(2);
        for (i, group) in hours.chunks(bucket).enumerate() {
            let seconds = group.iter().map(|&s| i32::from(s)).sum::<i32>();
            let bar = (seconds * height / (3600 * bucket as i32)).clamp(0, height);
            let x = left + i as i32 * step;
            self.draw.fill(
                [x, baseline - bar.max(2), x + (step - 1).max(1), baseline],
                1,
                if seconds == 0 {
                    self.track
                } else {
                    [29, 122, 252]
                },
            );
        }
    }

    pub(crate) fn visualizer(&mut self, view: &WidgetView, [left, top, right, bottom]: [i32; 4]) {
        use Visualizer::*;
        let style = view.visualizer;
        if style == Off {
            return;
        }
        let look = view.visualizer_appearance;
        let width = right - left;
        let height = ((bottom - top)
            * match look.height {
                VisualizerSize::Small => 42,
                VisualizerSize::Medium => 80,
                VisualizerSize::Large => 100,
            }
            / 100)
            .max(2);
        let center = (top + bottom) / 2;
        let baseline = center + height / 2;
        let compact = width < 70;
        let thickness = match look.thickness {
            VisualizerSize::Small => 0.42,
            VisualizerSize::Medium => 0.69,
            VisualizerSize::Large => 0.87,
        };
        let samples: &[u8] = if style == Wave {
            &view.audio.wave
        } else {
            &view.audio.bands
        };
        let limit = if compact {
            13
        } else if style == Wave || style == Spikes {
            56
        } else {
            40
        };
        let count = samples.len().min(limit).min((width / 3).max(1) as usize);
        let step = width as f32 / count as f32;
        let mark = (step * thickness)
            .round()
            .max(1.0)
            .min((step - 1.0).max(1.0)) as i32;
        let backdrop = self.track;
        let tone = |i| visualizer_color(look.color, i as f32 / (count - 1).max(1) as f32);

        if style == Level {
            let meter_height = (height as f32 * thickness * 0.40).round().max(2.0) as i32;
            let y = center - meter_height / 2;
            let fill = (usize::from(view.audio.peak) * count).div_ceil(255);
            for i in 0..count {
                let x = left + (i as f32 * step).round() as i32;
                let color = if i < fill { tone(i) } else { backdrop };
                self.visual_mark([x, y, x + mark, y + meter_height], color, look.outline);
            }
            return;
        }

        if style == Wave {
            let color = crate::glass::mix(backdrop, tone(count / 2), 0.38);
            self.draw
                .stroke([left, center], [right - 1, center], 1, color);
        }
        let mut previous = None;
        for i in 0..count {
            let start = i * samples.len() / count;
            let end = (i + 1) * samples.len() / count;
            let amplitude = i32::from(*samples[start..end].iter().max().unwrap_or(&0));
            let x = left + ((i as f32 + 0.5) * step).round() as i32 - mark / 2;
            let color = tone(i);
            let length = amplitude * height / 255;
            if style == Wave {
                let half = length / 2;
                let x = x + mark / 2;
                if look.outline {
                    if let Some((last_x, last_half)) = previous {
                        for sign in [-1, 1] {
                            self.draw.stroke(
                                [last_x, center + sign * last_half],
                                [x, center + sign * half],
                                mark.min(2),
                                color,
                            );
                        }
                    }
                } else if half > 0 {
                    self.draw.fill(
                        [
                            x - mark / 2,
                            center - half,
                            x - mark / 2 + mark,
                            center + half + 1,
                        ],
                        mark / 2,
                        color,
                    );
                }
                previous = Some((x, half));
                continue;
            }
            if length == 0 {
                continue;
            }
            if style == Bars || style == Spikes {
                let w = if style == Spikes {
                    ((mark + 1) / 2).max(1)
                } else {
                    mark
                };
                let x = x + (mark - w) / 2;
                let cap = baseline - length;
                if look.outline {
                    self.visual_mark([x, cap, x + w, baseline], color, true);
                } else {
                    let foot = crate::glass::mix(backdrop, color, 0.46);
                    self.draw.fill([x, cap, x + w, baseline], w / 2, foot);
                    let strips = length.min(7);
                    for part in 0..strips {
                        let y = cap + part * length / strips;
                        let end = cap + (part + 1) * length / strips;
                        let shade = crate::glass::mix(color, foot, part as f32 / strips as f32);
                        self.draw.fill(
                            [x, y, x + w, end],
                            if part == 0 { w / 2 } else { 0 },
                            shade,
                        );
                    }
                }
            } else {
                let block = if style == Dots {
                    mark.min(5)
                } else {
                    (height / 12).max(2)
                };
                let pitch = block + if compact { 1 } else { 2 };
                let rows = (length + pitch - 1) / pitch;
                for row in 0..rows {
                    let y = baseline - row * pitch;
                    let shade = crate::glass::mix(
                        backdrop,
                        color,
                        0.52 + 0.48 * (row + 1) as f32 / rows as f32,
                    );
                    let w = if style == Dots { block } else { mark };
                    self.visual_mark(
                        [x + (mark - w) / 2, y - block, x + (mark - w) / 2 + w, y],
                        shade,
                        look.outline,
                    );
                }
            }
        }
    }

    fn visual_mark(&mut self, [x1, y1, x2, y2]: [i32; 4], color: Color, outline: bool) {
        if outline && x2 - x1 > 2 && y2 - y1 > 2 {
            for rect in [
                [x1, y1, x2, y1 + 1],
                [x1, y2 - 1, x2, y2],
                [x1, y1 + 1, x1 + 1, y2 - 1],
                [x2 - 1, y1 + 1, x2, y2 - 1],
            ] {
                self.draw.fill(rect, 0, color);
            }
        } else {
            self.draw.fill([x1, y1, x2, y2], 1, color);
        }
    }

    pub(crate) fn pets(&mut self, view: &WidgetView, [left, top, right, bottom]: [i32; 4]) {
        let chosen = view.visualizer_appearance.pets;
        let count = chosen.iter().filter(|&&on| on).count() as i32;
        if count == 0 {
            return;
        }
        let size = ((right - left) * 6 / (5 * count)).min(bottom - top).max(8);
        let step = if count > 1 {
            (size + size / 8).min((right - left - size) / (count - 1))
        } else {
            0
        };
        let start = (left + right - size - step * (count - 1)) / 2;
        let animate = view.active && view.media_animation;
        let loud = view.audio.peak > 170;
        for (slot, animal) in (0..chosen.len()).filter(|&i| chosen[i]).enumerate() {
            let time = view.media_phase + 375 * slot as u16;
            let beat = (time / 375) % 4;
            let pose = match beat {
                _ if !animate => Pose::Rest,
                0 => Pose::LeftUp,
                2 => Pose::RightUp,
                _ => Pose::Rest,
            };
            let hop = if animate && beat.is_multiple_of(2) {
                (size / 14).max(1)
            } else {
                0
            };
            let blink = (view.media_phase + 1300 * animal as u16) % 3000 < 160;
            let x = start + slot as i32 * step;
            let y = (top + bottom - size) / 2 - hop;
            self.draw.dancer(
                Dancer {
                    animal,
                    pose,
                    happy: animate && (blink || loud),
                },
                [x, y, x + size, y + size],
            );
        }
    }

    pub(crate) fn music_idle(&mut self, view: &WidgetView, [left, top, right, bottom]: [i32; 4]) {
        let pets = view.visualizer_appearance.pets.contains(&true);
        let both = pets && view.visualizer != Visualizer::Off;
        let split = top + (bottom - top) * 3 / 5;
        if pets {
            self.pets(view, [left, top, right, if both { split } else { bottom }]);
        }
        if view.visualizer != Visualizer::Off {
            self.visualizer(view, [left, if both { split } else { top }, right, bottom]);
        }
    }

    pub(crate) fn contributions(
        &mut self,
        graph: &crate::social::Calendar,
        rect: [i32; 4],
        columns: usize,
        rows: usize,
    ) {
        let [left, top, right, bottom] = rect;
        let stride_x = (right - left) / columns as i32;
        let stride_y = (bottom - top) / rows as i32;
        let colors: Vec<_> = graph
            .iter()
            .flatten()
            .flatten()
            .rev()
            .take(columns * rows)
            .collect();
        let start = columns * rows - colors.len();
        let shades = [
            self.track,
            [135, 217, 155],
            [70, 181, 107],
            [40, 153, 85],
            [22, 109, 61],
        ];
        for (index, &level) in colors.into_iter().rev().enumerate() {
            let index = index + start;
            let x = left + (index % columns) as i32 * stride_x;
            let y = top + (index / columns) as i32 * stride_y;
            self.draw.fill(
                [x, y, x + stride_x - 3, y + stride_y - 3],
                3,
                shades[usize::from(level)],
            );
        }
    }

    /// The shared layout for widgets that report rows of label, value and
    /// detail: a badge on the left and up to three non-overlapping rows beside it.
    fn shared_rows(&mut self, view: &WidgetView, icon: Icon, color: Color, rect: [i32; 4]) {
        let [l, t, r, b] = rect;
        let w = r - l;
        let h = b - t;
        let badge_sz = if w >= 240 { 52 } else { 44 };
        self.badge(icon, l + 10, t + (h - badge_sz) / 2, badge_sz, color);
        let text_l = l + 10 + badge_sz + 10;
        let text_r = r - 10;
        if let (Some(series), Some(Ok(rows))) = (view.series.as_deref(), &view.usage)
            && series.len() >= 2
            && let Some(row) = rows.first()
        {
            let mid = text_l + (text_r - text_l) * 55 / 100;
            self.name(&row.label, [text_l, t + 7, mid, t + 23], 11);
            self.right_text(&row.value, [mid, t + 5, text_r, t + 24], 14);
            self.area_sparkline(series, [text_l, t + 28, text_r, b - 7], color, true, true);
            return;
        }
        match &view.usage {
            Some(Ok(rows)) => {
                let count = rows.len().clamp(1, 3) as i32;
                let row_h = 21;
                let start_y = t + (h - count * row_h) / 2;
                for (i, row) in rows.iter().take(3).enumerate() {
                    let y = start_y + i as i32 * row_h;
                    if let Some(percent) = row.percent {
                        let val_w = 34;
                        let det_w = if w >= 250 && !row.detail.is_empty() {
                            46
                        } else {
                            0
                        };
                        let bar_w = (text_r - text_l - val_w - det_w - 64).max(24);
                        let label_r = (text_r - val_w - det_w - bar_w - 10).max(text_l + 42);
                        self.name(&row.label, [text_l, y + 1, label_r, y + 19], 10);
                        let bar_x = label_r + 4;
                        self.bar(bar_x, y + 9, bar_w, 4, percent.min(100), GREEN);
                        if det_w > 0 {
                            self.right_detail(
                                &row.detail,
                                [bar_x + bar_w + 2, y + 1, text_r - val_w - 2, y + 19],
                                9,
                            );
                        }
                        self.right_text(&row.value, [text_r - val_w, y + 1, text_r, y + 19], 10);
                    } else {
                        let val_w = 72.min((text_r - text_l) / 2);
                        let label_r = text_r - val_w - 4;
                        self.name(&row.label, [text_l, y + 1, label_r, y + 19], 11);
                        self.right_text(&row.value, [label_r + 4, y + 1, text_r, y + 19], 12);
                    }
                }
            }
            result => {
                self.name(view.kind.name(), [text_l, t + 11, text_r, t + 34], 14);
                let caption = match result {
                    Some(Err(message)) => message,
                    _ => "Loading…",
                };
                self.draw.left_caption(
                    caption,
                    [text_l, t + 36, text_r, b - 10],
                    11,
                    self.muted,
                    false,
                );
            }
        }
    }

    /// Compact 72×76 form of the shared rows: brand badge, first value, and optional bar.
    fn shared_compact(&mut self, view: &WidgetView, icon: Icon, color: Color, rect: [i32; 4]) {
        let [l, t, r, b] = rect;
        let cx = (l + r) / 2;
        self.badge(icon, cx - 13, t + 7, 26, color);
        let row = view
            .usage
            .as_ref()
            .and_then(|report| report.as_ref().ok())
            .and_then(|rows| rows.first());
        let value = row.map_or("—", |row| row.value.as_str());
        let font_sz = if value.len() > 6 {
            9
        } else if value.len() > 4 {
            11
        } else {
            14
        };
        self.text(value, [l + 2, t + 36, r - 2, t + 58], font_sz);
        if let Some(percent) = row.and_then(|row| row.percent) {
            self.bar(
                l + 10,
                b - 12,
                (r - l - 20).max(16),
                4,
                percent.min(100),
                GREEN,
            );
        }
    }

    pub(crate) fn badge(&mut self, icon: Icon, x: i32, y: i32, size: i32, color: Color) {
        let (color, ink) = match icon {
            Icon::OpenAi => ([250, 251, 253], [19, 25, 33]),
            Icon::Gemini => ([250, 251, 253], WHITE),
            _ => (color, WHITE),
        };
        let inset = (size * 20 / 100).max(2);
        self.draw.fill([x, y, x + size, y + size], size / 4, color);
        self.draw.icon(
            icon,
            [x + inset, y + inset, x + size - inset, y + size - inset],
            ink,
        );
    }

    fn clock(&mut self, x: i32, y: i32, radius: i32, hour: u8, minute: u8) {
        self.draw.fill(
            [x - radius, y - radius, x + radius, y + radius],
            radius,
            self.track,
        );
        for (value, steps, reach, width, color) in [
            (
                f32::from(hour) + f32::from(minute) / 60.0,
                12.0,
                0.55,
                2,
                self.ink,
            ),
            (f32::from(minute), 60.0, 0.76, 2, accent()),
        ] {
            let angle = value / steps * std::f32::consts::TAU;
            let length = radius as f32 * reach;
            self.draw.stroke(
                [x, y],
                [
                    x + (angle.sin() * length).round() as i32,
                    y - (angle.cos() * length).round() as i32,
                ],
                width,
                color,
            );
        }
        self.draw.fill([x - 2, y - 2, x + 2, y + 2], 2, self.ink);
    }

    fn gauge(&mut self, x: i32, y: i32, label: &str, percent_value: Option<u8>, color: Color) {
        const SEGMENTS: i32 = 20;
        const RADIUS: f32 = 30.0;
        let point = |fraction: f32| {
            let angle = std::f32::consts::PI * (1.0 - fraction);
            [
                x + (RADIUS * angle.cos()).round() as i32,
                y - (RADIUS * angle.sin()).round() as i32,
            ]
        };
        let fraction = f32::from(percent_value.unwrap_or(0)) / 100.0;
        for i in 0..SEGMENTS {
            let start = i as f32 / SEGMENTS as f32;
            let end = (i + 1) as f32 / SEGMENTS as f32;
            self.draw.stroke(point(start), point(end), 6, self.track);
        }
        for i in 0..SEGMENTS {
            let start = i as f32 / SEGMENTS as f32;
            if fraction <= start {
                break;
            }
            let end = ((i + 1) as f32 / SEGMENTS as f32).min(fraction);
            self.draw.stroke(point(start), point(end), 6, color);
        }
        self.text(&percent(percent_value), [x - 29, y - 18, x + 29, y + 6], 20);
        self.detail(label, [x - 27, y + 10, x + 27, y + 27], 13);
    }
}

fn interpolate_y(coords: &[[i32; 2]], x: i32) -> i32 {
    if coords.is_empty() {
        return 0;
    }
    if x <= coords[0][0] {
        return coords[0][1];
    }
    for pair in coords.windows(2) {
        if x <= pair[1][0] {
            let dx = (pair[1][0] - pair[0][0]).max(1);
            let t = (x - pair[0][0]) as f32 / dx as f32;
            return (pair[0][1] as f32 + t * (pair[1][1] - pair[0][1]) as f32).round() as i32;
        }
    }
    coords[coords.len() - 1][1]
}

fn dot_matrix_glyph(ch: char) -> [u8; 5] {
    match ch {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b001, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        '-' | '—' => [0b000, 0b000, 0b111, 0b000, 0b000],
        _ => [0b000; 5],
    }
}

pub(crate) const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub(crate) const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub(crate) fn visualizer_color(color: VisualizerColor, position: f32) -> Color {
    let gradient: &[[u8; 3]] = match color {
        VisualizerColor::Automatic => &[[46, 232, 225], [71, 146, 255], [185, 96, 255]],
        VisualizerColor::Blue => &[[65, 187, 255]],
        VisualizerColor::Violet => &[[169, 102, 255]],
        VisualizerColor::Green => &[[52, 239, 147]],
        VisualizerColor::Pink => &[[255, 92, 173]],
        VisualizerColor::Rainbow => &[
            [35, 248, 128],
            [30, 213, 255],
            [74, 107, 255],
            [148, 63, 255],
            [255, 56, 180],
            [255, 105, 92],
            [255, 205, 77],
        ],
    };
    let position = position.clamp(0.0, 1.0) * (gradient.len() - 1) as f32;
    let index = position as usize;
    crate::glass::mix(
        gradient[index],
        gradient[(index + 1).min(gradient.len() - 1)],
        position.fract(),
    )
}

pub(crate) fn social_metric(value: Option<u64>) -> String {
    value.map_or_else(|| "—".into(), crate::social::count)
}

pub(crate) fn time(view: &WidgetView) -> (u8, u8) {
    let (hour, minute) = view.value.split_once(':').unwrap_or_default();
    (hour.parse().unwrap_or(0), minute.parse().unwrap_or(0))
}

pub(crate) fn percent(value: Option<u8>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{value}%"))
}

fn make_content(draw: &mut dyn TileCanvas, dark_mode: bool) -> Content<'_> {
    use crate::theme::tone;
    let (ink, muted, track, surface, edge) = if dark_mode {
        (
            WHITE,
            tone(0.28, 0.80),
            tone(0.24, 0.30),
            tone(0.24, 0.22),
            tone(0.24, 0.36),
        )
    } else {
        (
            [24, 28, 36],
            tone(0.16, 0.40),
            tone(0.28, 0.83),
            tone(0.40, 0.945),
            tone(0.30, 0.86),
        )
    };
    Content {
        draw,
        ink,
        muted,
        track,
        surface,
        edge,
        dark_mode,
    }
}

pub fn preview(draw: &mut dyn TileCanvas, view: &WidgetView, contrast: bool) {
    // High contrast keeps its dark palette whatever the theme.
    let mut tile = make_content(draw, contrast || crate::theme::is_dark());
    render_wide_or_medium(&mut tile, view, [0, 0, PREVIEW_SIZE[0], PREVIEW_SIZE[1]]);
}

pub fn detailed(draw: &mut dyn TileCanvas, view: &WidgetView) {
    let mut tile = make_content(draw, crate::theme::is_dark());
    render_wide_or_medium(&mut tile, view, [0, 0, PREVIEW_SIZE[0], PREVIEW_SIZE[1]]);
}

/// Quick Toggles takes the whole of its card, whatever its width.
pub fn quick_toggles(draw: &mut dyn TileCanvas, view: &WidgetView, width: i32) {
    let mut tile = make_content(draw, crate::theme::is_dark());
    render_wide_or_medium(&mut tile, view, [0, 0, width, PREVIEW_SIZE[1]]);
}

pub fn medium(draw: &mut dyn TileCanvas, view: &WidgetView) {
    let mut tile = make_content(draw, crate::theme::is_dark());
    render_wide_or_medium(&mut tile, view, [0, 0, MEDIUM_SIZE[0], MEDIUM_SIZE[1]]);
}

/// A part of the wide Quick Toggles tile that does something of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickSpot {
    WifiSwitch,
    WifiPage,
    BluetoothSwitch,
    BluetoothPage,
    /// Switches between dark and light.
    Theme,
}

/// What lies `x` dock units right of the centre of a Quick Toggles slot. Mirrors the
/// sizing in `Canvas::widget`; `None` means the tile as a whole.
pub fn quick_toggle_at(slot: f32, icon_size: u8, x: f32) -> Option<QuickSpot> {
    use QuickSpot::*;
    let available = (slot - 6.0).max(1.0);
    let [width, height] = if available >= 185.0 {
        PREVIEW_SIZE
    } else if available >= 105.0 {
        MEDIUM_SIZE
    } else {
        return None;
    };
    let card = (f32::from(icon_size) + 20.0).clamp(43.0, 54.0);
    let scale = (available / width as f32).min(card / height as f32);
    // The tile is stretched to its card, so it is measured as it is drawn.
    let width = (available / scale) as i32;
    let x = (x / scale + width as f32 / 2.0) as i32;
    let (gap, _, circle, split) = system::toggle_columns(width, height);
    let mut left = 10;
    for (switch, page) in [(WifiSwitch, WifiPage), (BluetoothSwitch, BluetoothPage)] {
        if (left..left + split).contains(&x) {
            return Some(if x < left + split / 2 { switch } else { page });
        }
        left += split + gap;
    }
    // Past hotspot and airplane, which open the panel, lies dark mode.
    left += 2 * (circle + gap);
    (left..left + circle).contains(&x).then_some(Theme)
}

pub fn compact(draw: &mut dyn TileCanvas, view: &WidgetView) {
    let mut tile = make_content(draw, crate::theme::is_dark());
    render_compact(&mut tile, view, [0, 0, COMPACT_SIZE[0], COMPACT_SIZE[1]]);
}

fn render_wide_or_medium(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4]) {
    if system::render(tile, view, rect, false)
        || ai_prod::render(tile, view, rect, false)
        || finance_web::render(tile, view, rect, false)
        || apps_world::render(tile, view, rect, false)
    {
        return;
    }
    if let Some((icon, color)) = crate::ai_usage::appearance(view.kind) {
        tile.shared_rows(view, icon, color, rect);
        return;
    }
    let [l, t, r, b] = rect;
    let w = r - l;
    use Widget::*;
    match view.kind {
        NetRevenue | Visitors => {
            let (icon, color) = if view.kind == NetRevenue {
                (Icon::Dollar, GREEN)
            } else {
                (Icon::Chart, ORANGE)
            };
            let row = view
                .usage
                .as_ref()
                .and_then(|report| report.as_ref().ok())
                .and_then(|rows| rows.first());
            tile.badge(icon, l + 12, t + 15, 45, color);
            tile.name(view.kind.name(), [l + 68, t + 6, r - 10, t + 29], 15);
            tile.text(
                row.map_or("No data", |row| &row.value),
                [l + 68, t + 28, r - 10, t + 54],
                19,
            );
            tile.detail(
                row.map_or("Connect a local metrics feed", |row| &row.detail),
                [l + 68, t + 53, r - 10, b - 4],
                11,
            );
        }
        GitHubContributions if view.calendar.is_some() => {
            let cols = if w >= 240 { 13 } else { 9 };
            let stride = (w - 20) / 3;
            for (i, (label, value)) in ["today", "week", "streak"]
                .into_iter()
                .zip(view.social_summary)
                .enumerate()
            {
                let x = l + 10 + i as i32 * stride;
                tile.text(
                    &social_metric(value),
                    [x, t + 4, x + stride / 2, t + 26],
                    15,
                );
                tile.draw.left_caption(
                    label,
                    [x + stride / 2 + 2, t + 4, x + stride, t + 26],
                    11,
                    tile.muted,
                    false,
                );
            }
            tile.contributions(
                view.calendar.as_deref().unwrap(),
                [l + 12, t + 29, r - 10, b - 2],
                cols,
                3,
            );
        }
        GitHubOverview if view.social_summary.iter().any(Option::is_some) => {
            tile.badge(Icon::GitHub, l + 12, t + 12, 52, [31, 35, 44]);
            for (i, (label, value)) in ["Unread", "PRs", "Stars"]
                .into_iter()
                .zip(view.social_summary)
                .enumerate()
            {
                let y = t + 8 + i as i32 * 20;
                tile.draw
                    .left_caption(label, [l + 77, y, r - 72, y + 20], 13, tile.muted, false);
                tile.right_text(&social_metric(value), [r - 72, y, r - 12, y + 20], 15);
            }
        }
        GitHubNotifications if view.social_summary[0].is_some() => {
            tile.name(&view.value, [l + 18, t + 6, r - 56, t + 45], 30);
            tile.draw.left_caption(
                &view.detail,
                [l + 18, t + 44, r - 56, t + 66],
                14,
                tile.muted,
                false,
            );
            tile.badge(Icon::GitHub, r - 48, t + 12, 34, [31, 35, 44]);
        }
        GitHubActivity | GitHubContributions | GitHubNotifications | GitHubOverview
        | XFollowers | Instagram | Facebook | YouTube => {
            if let Some(provider) = view.kind.social_provider() {
                let (icon, color) = provider.appearance();
                tile.badge(icon, l + 12, t + 11, 52, color);
                tile.name(&view.value, [l + 74, t + 7, r - 10, t + 44], 21);
                tile.draw.left_caption(
                    &view.detail,
                    [l + 74, t + 41, r - 10, t + 67],
                    12,
                    tile.muted,
                    false,
                );
            }
        }
        ScreenTime => {
            tile.badge(Icon::Clock, l + 12, t + 13, 50, accent());
            let mid = l + 72 + (w - 84) * 52 / 100;
            tile.draw.left_caption(
                "Screen Time",
                [l + 72, t + 10, mid, t + 31],
                14,
                tile.muted,
                false,
            );
            tile.name(&view.value, [l + 72, t + 28, mid, t + 64], 22);
            tile.activity(
                mid + 4,
                t + 58,
                (r - mid - 14).max(32),
                32,
                &view.screen_hours,
                1,
            );
        }
        SystemMonitor => {
            if w >= 250 {
                tile.gauge(l + 47, t + 43, "CPU", view.resources.cpu, [49, 190, 113]);
                tile.gauge(l + 128, t + 43, "GPU", view.resources.gpu, [88, 154, 255]);
                tile.draw.left_caption(
                    "RAM",
                    [l + 178, t + 18, l + 230, t + 41],
                    14,
                    tile.muted,
                    true,
                );
                tile.right_text(
                    &percent(view.resources.memory),
                    [l + 228, t + 17, r - 10, t + 43],
                    18,
                );
                tile.bar(
                    l + 178,
                    t + 49,
                    (r - l - 190).max(40),
                    6,
                    view.resources.memory.unwrap_or(0),
                    accent(),
                );
            } else {
                tile.gauge(l + 42, t + 43, "CPU", view.resources.cpu, [49, 190, 113]);
                tile.draw.left_caption(
                    "GPU",
                    [l + 96, t + 14, l + 144, t + 34],
                    12,
                    tile.muted,
                    true,
                );
                tile.right_text(
                    &percent(view.resources.gpu),
                    [l + 144, t + 14, r - 10, t + 34],
                    14,
                );
                tile.bar(
                    l + 96,
                    t + 34,
                    (r - l - 108).max(40),
                    5,
                    view.resources.gpu.unwrap_or(0),
                    SKY,
                );
                tile.draw.left_caption(
                    "RAM",
                    [l + 96, t + 42, l + 144, t + 62],
                    12,
                    tile.muted,
                    true,
                );
                tile.right_text(
                    &percent(view.resources.memory),
                    [l + 144, t + 42, r - 10, t + 62],
                    14,
                );
                tile.bar(
                    l + 96,
                    t + 62,
                    (r - l - 108).max(40),
                    5,
                    view.resources.memory.unwrap_or(0),
                    accent(),
                );
            }
        }
        Upcoming | DockWeather => {
            let (icon, color) = if view.kind == Upcoming {
                (Icon::Calendar, accent())
            } else {
                (Icon::Sun, [165, 99, 21])
            };
            tile.badge(icon, l + 12, t + 11, 52, color);
            tile.name(&view.value, [l + 74, t + 9, r - 10, t + 43], 19);
            tile.detail(&view.detail, [l + 74, t + 41, r - 10, t + 62], 12);
        }
        WorldClocks => {
            let step = (w - 20) / 3;
            for (i, (city, time)) in view.world_labels.iter().zip(view.world_times).enumerate() {
                let x = l + 10 + i as i32 * step + step / 2;
                if let Some((hour, minute)) = time {
                    tile.clock(x, t + 29, 21, hour, minute);
                } else {
                    tile.text("—", [x - 20, t + 10, x + 20, t + 49], 16);
                }
                tile.detail(city, [x - 28, t + 51, x + 28, t + 71], 12);
            }
        }
        AnalogClock => {
            let (hour, minute) = time(view);
            tile.clock((l + r) / 2, (t + b) / 2, 30, hour, minute);
        }
        WeekStrip => {
            let step = (w - 20) / 7;
            for (i, day) in DAYS.iter().enumerate() {
                let x = l + 10 + i as i32 * step;
                let cell_w = (step - 4).max(20);
                if i == usize::from(view.weekday) {
                    tile.draw.fill([x, t + 13, x + cell_w, t + 63], 9, accent());
                    tile.draw
                        .caption(day, [x, t + 15, x + cell_w, t + 38], 10, WHITE, true);
                    tile.draw.caption(
                        &view.week_days[i].to_string(),
                        [x, t + 35, x + cell_w, t + 59],
                        15,
                        WHITE,
                        true,
                    );
                } else {
                    tile.detail(day, [x, t + 14, x + cell_w, t + 39], 10);
                    tile.detail(
                        &view.week_days[i].to_string(),
                        [x, t + 35, x + cell_w, t + 59],
                        15,
                    );
                }
            }
        }
        DayNumber | Today => {
            tile.draw
                .fill([l + 14, t + 12, l + 66, t + 64], 13, accent());
            tile.draw.caption(
                DAYS[usize::from(view.weekday) % 7],
                [l + 14, t + 12, l + 66, t + 64],
                16,
                WHITE,
                true,
            );
            tile.text(&view.day.to_string(), [l + 72, t + 8, l + 136, t + 68], 34);
            if view.kind == Today {
                tile.right_text(&view.value, [l + 136, t + 12, r - 12, t + 64], 24);
            }
        }
        Stopwatch => {
            tile.text(&view.value, [l + 18, t + 10, r - 58, t + 66], 30);
            let icon = if view.active { Icon::Pause } else { Icon::Play };
            tile.badge(icon, r - 48, t + 22, 32, ORANGE);
        }
        Clock | FlipClock => {
            let split = view.value.split_once(':').unwrap_or(("--", "--"));
            let cx = (l + r) / 2;
            for (x, number) in [(cx - 84, split.0), (cx + 8, split.1)] {
                tile.draw.fill([x, t + 10, x + 76, t + 66], 11, tile.track);
                tile.text(number, [x, t + 10, x + 76, t + 66], 32);
            }
            tile.text(":", [cx - 10, t + 10, cx + 10, t + 66], 23);
        }
        _ => {
            let (icon, color) =
                crate::widgets::brand(view.kind).unwrap_or((Icon::Chart, [88, 108, 140]));
            tile.shared_rows(view, icon, color, rect);
        }
    }
}

fn render_compact(tile: &mut Content<'_>, view: &WidgetView, rect: [i32; 4]) {
    if system::render(tile, view, rect, true)
        || ai_prod::render(tile, view, rect, true)
        || finance_web::render(tile, view, rect, true)
        || apps_world::render(tile, view, rect, true)
    {
        return;
    }
    if let Some((icon, color)) = crate::ai_usage::appearance(view.kind) {
        tile.shared_compact(view, icon, color, rect);
        return;
    }
    let [l, t, r, b] = rect;
    let cx = (l + r) / 2;
    use Widget::*;
    match view.kind {
        NetRevenue | Visitors => {
            let value = view
                .usage
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .and_then(|rows| rows.first())
                .map_or("—", |row| &row.value);
            tile.text(
                value,
                [l + 2, t + 14, r - 2, b - 14],
                if value.len() > 5 { 11 } else { 16 },
            );
        }
        GitHubContributions if view.calendar.is_some() => {
            tile.contributions(
                view.calendar.as_deref().unwrap(),
                [l + 5, t + 14, r - 5, b - 14],
                7,
                3,
            );
        }
        GitHubOverview if view.social_summary.iter().any(Option::is_some) => {
            for (i, (label, value)) in ["New", "PRs", "Stars"]
                .into_iter()
                .zip(view.social_summary)
                .enumerate()
            {
                let y = t + 10 + i as i32 * 19;
                tile.name(label, [l + 5, y, l + 38, y + 18], 10);
                tile.right_text(&social_metric(value), [l + 36, y, r - 5, y + 18], 10);
            }
        }
        GitHubActivity | GitHubContributions | GitHubNotifications | GitHubOverview
        | XFollowers | Instagram | Facebook | YouTube => {
            if let Some(provider) = view.kind.social_provider() {
                let (icon, color) = provider.appearance();
                tile.badge(icon, cx - 14, t + 7, 28, color);
                let value = if view.value.len() > 7 {
                    "—"
                } else {
                    &view.value
                };
                tile.text(value, [l + 2, t + 40, r - 2, b - 6], 13);
            }
        }
        SystemMonitor => {
            tile.name("CPU", [l + 5, t + 10, l + 34, t + 28], 10);
            tile.right_text(
                &percent(view.resources.cpu),
                [l + 34, t + 10, r - 5, t + 28],
                10,
            );
            tile.bar(
                l + 6,
                t + 30,
                r - l - 12,
                4,
                view.resources.cpu.unwrap_or(0),
                GREEN,
            );
            tile.name("RAM", [l + 5, t + 40, l + 34, t + 58], 10);
            tile.right_text(
                &percent(view.resources.memory),
                [l + 34, t + 40, r - 5, t + 58],
                10,
            );
            tile.bar(
                l + 6,
                t + 60,
                r - l - 12,
                4,
                view.resources.memory.unwrap_or(0),
                accent(),
            );
        }
        ScreenTime => {
            tile.badge(Icon::Clock, cx - 14, t + 8, 28, accent());
            let size = if view.value.len() > 5 { 12 } else { 15 };
            tile.text(&view.value, [l + 2, t + 41, r - 2, b - 6], size);
        }
        Upcoming | DockWeather => {
            let (icon, value, color) = match view.kind {
                Upcoming => (
                    Icon::Calendar,
                    view.detail.split_once(" · ").map_or("", |(time, _)| time),
                    accent(),
                ),
                DockWeather => (
                    Icon::Sun,
                    if view.active { &view.value } else { "" },
                    [165, 99, 21],
                ),
                _ => unreachable!(),
            };
            if value.is_empty() {
                tile.badge(icon, cx - 18, t + 20, 36, color);
            } else {
                tile.badge(icon, cx - 13, t + 8, 26, color);
                tile.text(
                    value,
                    [l + 2, t + 40, r - 2, b - 6],
                    if value.len() > 5 { 10 } else { 14 },
                );
            }
        }
        AnalogClock => {
            let (hour, minute) = time(view);
            tile.clock(cx, (t + b) / 2, 24, hour, minute);
        }
        WorldClocks => {
            if let Some((hour, minute)) = view.world_times[0] {
                tile.clock(cx, t + 28, 20, hour, minute);
            }
            tile.detail(&view.world_labels[0], [l + 4, t + 52, r - 4, b - 4], 10);
        }
        WeekStrip => {
            for i in 0..7 {
                let x = l + 8 + i * 8;
                tile.draw.fill(
                    [x, t + 50, x + 6, t + 56],
                    3,
                    if i == i32::from(view.weekday) {
                        [107, 194, 255]
                    } else {
                        tile.track
                    },
                );
            }
            tile.text(&view.value, [l + 2, t + 12, r - 2, t + 44], 22);
        }
        DayNumber | Today => {
            tile.detail(
                DAYS[usize::from(view.weekday) % 7],
                [l + 4, t + 10, r - 4, t + 28],
                12,
            );
            tile.text(&view.value, [l + 4, t + 26, r - 4, b - 8], 24);
        }
        Clock | FlipClock | Stopwatch => {
            tile.text(
                &view.value,
                [l + 2, t + 14, r - 2, b - 20],
                if view.value.len() > 5 { 13 } else { 18 },
            );
            if view.active {
                tile.bar(cx - 14, b - 14, 28, 4, 100, [77, 220, 133]);
            }
        }
        _ => {
            let (icon, color) =
                crate::widgets::brand(view.kind).unwrap_or((Icon::Chart, [88, 108, 140]));
            tile.shared_compact(view, icon, color, rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ai_usage::Metric, status::Battery, widget_data::system::QuickTogglesState, widgets::Widgets,
    };

    #[derive(Default)]
    struct CountingCanvas {
        fills: usize,
        outlines: usize,
        strokes: usize,
        icons: usize,
        texts: Vec<String>,
    }

    impl TileCanvas for CountingCanvas {
        fn fill(&mut self, _: [i32; 4], _: i32, _: Color) {
            self.fills += 1;
        }
        fn outline(&mut self, _: [i32; 4], _: i32, _: i32, _: Color) {
            self.outlines += 1;
        }
        fn stroke(&mut self, _: [i32; 2], _: [i32; 2], _: i32, _: Color) {
            self.strokes += 1;
        }
        fn icon(&mut self, _: Icon, _: [i32; 4], _: Color) {
            self.icons += 1;
        }
        fn dancer(&mut self, _: Dancer, _: [i32; 4]) {
            self.icons += 1;
        }
        fn caption(&mut self, text: &str, _: [i32; 4], _: i32, _: Color, _: bool) {
            self.texts.push(text.to_owned());
        }
        fn left_caption(&mut self, text: &str, _: [i32; 4], _: i32, _: Color, _: bool) {
            self.texts.push(text.to_owned());
        }
        fn right_caption(&mut self, text: &str, _: [i32; 4], _: i32, _: Color, _: bool) {
            self.texts.push(text.to_owned());
        }
    }

    impl CountingCanvas {
        fn total_ops(&self) -> usize {
            self.fills + self.outlines + self.strokes + self.icons + self.texts.len()
        }
    }

    #[test]
    fn all_three_dock_tile_sizes_share_full_height() {
        assert_eq!(PREVIEW_SIZE[1], MEDIUM_SIZE[1]);
        assert_eq!(PREVIEW_SIZE[1], COMPACT_SIZE[1]);
        assert!(COMPACT_SIZE[0] < MEDIUM_SIZE[0] && MEDIUM_SIZE[0] < PREVIEW_SIZE[0]);
    }

    #[test]
    fn every_widget_draws_across_wide_medium_and_compact() {
        let widgets = Widgets::default();
        for kind in Widget::ALL {
            let view = widgets.view(kind, Visualizer::Off, Default::default());
            for (name, draw_fn) in [
                (
                    "preview_light",
                    (|c: &mut CountingCanvas, v: &WidgetView| preview(c, v, false))
                        as fn(&mut CountingCanvas, &WidgetView),
                ),
                ("preview_dark", |c, v| preview(c, v, true)),
                ("medium", |c, v| medium(c, v)),
                ("compact", |c, v| compact(c, v)),
            ] {
                let mut canvas = CountingCanvas::default();
                draw_fn(&mut canvas, &view);
                assert!(
                    canvas.total_ops() > 0,
                    "{} ({name}) drew zero operations",
                    kind.name()
                );
            }
        }
    }

    #[test]
    fn battery_variants_handle_charged_charging_low_and_desktop_states() {
        let widgets = Widgets::default();
        let states = [
            Battery {
                level: Some(86),
                charging: true,
                plugged: true,
            },
            Battery {
                level: Some(12),
                charging: false,
                plugged: false,
            },
            Battery {
                level: Some(100),
                charging: false,
                plugged: true,
            },
            Battery {
                level: None,
                charging: false,
                plugged: true,
            },
        ];
        for kind in [
            Widget::Battery,
            Widget::BatteryRing,
            Widget::BatteryCore,
            Widget::BatteryDots,
            Widget::BatteryGauge,
        ] {
            for battery in states {
                let mut view = widgets.view(kind, Visualizer::Off, Default::default());
                view.battery = battery;
                for is_compact in [false, true] {
                    let mut canvas = CountingCanvas::default();
                    if is_compact {
                        compact(&mut canvas, &view);
                    } else {
                        preview(&mut canvas, &view, false);
                    }
                    assert!(
                        canvas.total_ops() >= 3,
                        "{kind:?} with {battery:?} drew {} ops",
                        canvas.total_ops()
                    );
                }
            }
        }
    }

    #[test]
    fn quick_toggles_and_finance_charts_render_populated_states() {
        let widgets = Widgets::default();
        let mut tview = widgets.view(Widget::QuickToggles, Visualizer::Off, Default::default());
        tview.toggles = QuickTogglesState {
            wifi: true,
            bluetooth: false,
            hotspot: true,
            airplane: false,
        };
        let mut c1 = CountingCanvas::default();
        preview(&mut c1, &tview, false);
        assert!(c1.icons >= 6);

        let mut fview = widgets.view(Widget::StripeChart, Visualizer::Off, Default::default());
        fview.usage = Some(Ok(vec![Metric::new("Net revenue", "$2,980".into(), "30d")]));
        fview.series = Some(vec![100.0, 140.0, 130.0, 180.0, 210.0, 240.0]);
        let mut c2 = CountingCanvas::default();
        preview(&mut c2, &fview, false);
        assert!(c2.strokes >= 5);
        assert!(c2.texts.iter().any(|t| t == "$2,980"));
    }
}
