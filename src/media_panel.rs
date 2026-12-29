use crate::{
    dock::{Dib, Layout},
    glass::{self, LiveGlass, Material},
    studio,
    theme::{self, Palette},
    wide,
    widget_icons::{self, Dancer, Icon, Pose},
    widget_tiles,
    widgets::{Visualizer, VisualizerAppearance, VisualizerColor, VisualizerSize, WidgetSize},
};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

const WIDTH: i32 = 360;
const HEIGHT: i32 = 580;
/// Over the names, where the cover begins to melt into its shade.
const MELT: i32 = 170;
const SEEK: [i32; 4] = [24, 386, 336, 402];
const LOUD: [i32; 4] = [56, 496, 304, 512];
pub const PROGRESS_TIMER: usize = 2;
/// Under a track with no picture.
const CALM: [u8; 3] = [58, 62, 74];
const OPTIONS_HEIGHT: i32 = 654;
const RADIUS: i32 = 30;
pub const GLASS_TIMER: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Close,
    Playback,
    Previous,
    Next,
    More,
    Style(Visualizer),
    Thickness(VisualizerSize),
    Height(VisualizerSize),
    Color(VisualizerColor),
    Finish(bool),
    Pet(usize),
    /// Seconds into the track.
    Seek(u32),
    /// Percent.
    Volume(u32),
    Shuffle(bool),
    Repeat(crate::media::Repeat),
    Output,
    Size(WidgetSize),
    Remove,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub style: Visualizer,
    pub appearance: VisualizerAppearance,
    pub size: WidgetSize,
    pub playing: Option<bool>,
}

struct Control {
    action: Action,
    label: &'static str,
    rect: RECT,
    selected: bool,
}

const PETS: [&str; 3] = ["Cat", "Panda", "Dog"];
const STYLES: [(Visualizer, &str); 7] = [
    (Visualizer::Bars, "Bars"),
    (Visualizer::Stacks, "Stacks"),
    (Visualizer::Spikes, "Spikes"),
    (Visualizer::Wave, "Wave"),
    (Visualizer::Dots, "Dots"),
    (Visualizer::Level, "Meter"),
    (Visualizer::Off, "Off"),
];
/// The glass modules that group the controls.
const MODULES: [[i32; 4]; 3] = [[14, 14, 346, 142], [14, 152, 346, 270], [14, 280, 346, 374]];
const OPTIONS_MODULE: [i32; 4] = [14, 434, 346, 640];
const OPTION_ROWS: [(&str, i32); 4] = [
    ("Thickness", 448),
    ("Height", 486),
    ("Finish", 524),
    ("Size", 562),
];

/// Where the window was opened, so it can grow without moving its bottom edge.
#[derive(Clone, Copy)]
struct Placement {
    center: i32,
    bottom: i32,
    work: RECT,
    material: Material,
}

pub struct MediaPanel {
    pub hwnd: HWND,
    scale: Cell<f32>,
    selection: Cell<Option<Selection>>,
    controls: RefCell<Vec<Control>>,
    focus: Cell<Option<usize>>,
    hover: Cell<Option<usize>>,
    pressed: Cell<Option<Action>>,
    glass: RefCell<LiveGlass>,
    buffer: RefCell<Option<Dib>>,
    placement: Cell<Option<Placement>>,
    expanded: Cell<bool>,
    idle: Cell<crate::perf::BufferIdleTracker>,
}

impl MediaPanel {
    pub fn new(instance: HINSTANCE, owner: HWND, proc: WNDPROC) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftMediaPanel");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: proc,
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
                w!("Now Playing controls"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                Some(instance),
                None,
            )?;
            Ok(Self {
                hwnd,
                scale: Cell::new(1.0),
                selection: Cell::new(None),
                controls: RefCell::new(Vec::new()),
                focus: Cell::new(None),
                hover: Cell::new(None),
                pressed: Cell::new(None),
                glass: RefCell::new(LiveGlass::new()),
                buffer: RefCell::new(None),
                placement: Cell::new(None),
                expanded: Cell::new(false),
                idle: Cell::new(crate::perf::BufferIdleTracker::new()),
            })
        }
    }

    pub fn show(
        &self,
        layout: Layout,
        center: f32,
        work: RECT,
        mut material: Material,
        selection: Selection,
    ) {
        let scale = layout
            .dpi_scale
            .min((work.right - work.left) as f32 / WIDTH as f32)
            .min((work.bottom - work.top) as f32 / OPTIONS_HEIGHT as f32)
            .max(0.25);
        self.hide();
        {
            let mut tracker = self.idle.get();
            tracker.mark_shown();
            self.idle.set(tracker);
        }
        self.scale.set(scale);
        self.focus.set(None);
        self.hover.set(None);
        self.pressed.set(None);
        self.expanded.set(false);
        self.glass.borrow_mut().clear(self.hwnd);
        material.scale = scale;
        self.placement.set(Some(Placement {
            center: layout.origin.x + (center * layout.scale).round() as i32,
            bottom: layout.origin.y - self.px(7),
            work,
            material,
        }));
        self.selection.set(None);
        self.update(selection);
        self.place();
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            SetTimer(Some(self.hwnd), GLASS_TIMER, glass::STILL_INTERVAL_MS, None);
        }
        unsafe {
            SetTimer(Some(self.hwnd), PROGRESS_TIMER, 500, None);
        }
        self.invalidate();
    }

    /// The line of the track moves on while it plays.
    pub fn tick(&self) {
        if self.visible() && !self.expanded.get() && self.pressed.get().is_none() {
            self.refresh();
        }
    }

    /// Something the panel shows changed that is not part of the selection.
    pub fn refresh(&self) {
        if let Some(selection) = self.selection.take() {
            self.update(selection);
        }
        self.invalidate();
    }

    fn height(&self) -> i32 {
        if self.expanded.get() {
            OPTIONS_HEIGHT
        } else {
            HEIGHT
        }
    }

    pub fn toggle_options(&self) {
        self.expanded.set(!self.expanded.get());
        if let Some(selection) = self.selection.take() {
            self.update(selection);
        }
        self.place();
        self.invalidate();
    }

    /// Sizes the window above its anchor and samples the glass behind it.
    fn place(&self) {
        let Some(place) = self.placement.get() else {
            return;
        };
        let width = self.px(WIDTH);
        let height = self.px(self.height());
        let work = place.work;
        let x = (place.center - width / 2).clamp(work.left, (work.right - width).max(work.left));
        let y = (place.bottom - height).clamp(work.top, (work.bottom - height).max(work.top));
        let rect = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        self.glass.borrow_mut().capture(
            self.hwnd,
            rect,
            place.material.contrast,
            place.material.scale,
            RADIUS as f32,
            None,
        );
        unsafe {
            let diameter = self.px(RADIUS * 2);
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
            if !region.is_invalid() && SetWindowRgn(self.hwnd, Some(region), true) == 0 {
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
        }
    }

    pub fn refresh_glass(&self) {
        if !self.visible() {
            return;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) }.is_err() {
            return;
        }
        let contrast = self
            .placement
            .get()
            .map_or_else(|| Palette::current().high, |place| place.material.contrast);
        if self.glass.borrow_mut().capture(
            self.hwnd,
            rect,
            contrast,
            self.scale.get(),
            RADIUS as f32,
            None,
        ) {
            self.invalidate();
        }
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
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
            let _ = KillTimer(Some(self.hwnd), PROGRESS_TIMER);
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

    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale.get()).round() as i32
    }

    fn rect(&self, [left, top, right, bottom]: [i32; 4]) -> RECT {
        RECT {
            left: self.px(left),
            top: self.px(top),
            right: self.px(right),
            bottom: self.px(bottom),
        }
    }

    pub fn update(&self, selected: Selection) {
        if self.selection.replace(Some(selected)) == Some(selected) {
            return;
        }
        use Action::*;
        let mut buttons = Vec::new();
        let mut push = |action, label, bounds, selected| {
            buttons.push(Control {
                action,
                label,
                rect: self.rect(bounds),
                selected,
            });
        };
        let playing = selected.playing == Some(true);
        let media = crate::media::snapshot();
        let expanded = self.expanded.get();
        push(Close, "\u{E8BB}", [316, 12, 348, 44], false);
        if !expanded {
            push(Previous, "\u{E892}", [86, 428, 126, 468], false);
            push(
                Playback,
                if playing { "Pause" } else { "Play" },
                [153, 421, 207, 475],
                true,
            );
            push(Next, "\u{E893}", [234, 428, 274, 468], false);
            if let Some(media) = &media {
                if media.duration > 0.0 {
                    push(Seek(0), "Position", SEEK, false);
                }
                if let Some((_, muted)) = media.volume {
                    push(Volume(0), "Volume", LOUD, muted);
                }
            }
            let shuffle = media.as_ref().and_then(|media| media.shuffle);
            let repeat = media.as_ref().and_then(|media| media.repeat);
            if let Some(on) = shuffle {
                push(Shuffle(!on), "\u{E8B1}", [30, 528, 70, 568], on);
            }
            push(More, "\u{E9E9}", [116, 528, 156, 568], false);
            push(Output, "\u{E7F5}", [204, 528, 244, 568], false);
            if let Some(mode) = repeat {
                use crate::media::Repeat as Loop;
                let (next, sign) = match mode {
                    Loop::Off => (Loop::All, "\u{E8EE}"),
                    Loop::All => (Loop::One, "\u{E8EE}"),
                    Loop::One => (Loop::Off, "\u{E8ED}"),
                };
                push(Repeat(next), sign, [290, 528, 330, 568], mode != Loop::Off);
            }
            self.controls.replace(buttons);
            self.invalidate();
            return;
        }
        push(Previous, "Previous track", [96, 86, 136, 126], false);
        push(
            Playback,
            if playing { "Pause" } else { "Play" },
            [156, 82, 204, 130],
            true,
        );
        push(Next, "Next track", [224, 86, 264, 126], false);
        for (i, (value, label)) in STYLES.into_iter().enumerate() {
            let x = 23 + i as i32 * 45;
            push(
                Style(value),
                label,
                [x, 188, x + 44, 222],
                value == selected.style,
            );
        }
        for (i, value) in [
            VisualizerColor::Automatic,
            VisualizerColor::Blue,
            VisualizerColor::Violet,
            VisualizerColor::Green,
            VisualizerColor::Pink,
            VisualizerColor::Rainbow,
        ]
        .into_iter()
        .enumerate()
        {
            let x = 44 + i as i32 * 49;
            push(
                Color(value),
                color_name(value),
                [x, 230, x + 28, 258],
                value == selected.appearance.color,
            );
        }
        for (i, label) in PETS.into_iter().enumerate() {
            let x = 39 + i as i32 * 108;
            push(
                Pet(i),
                label,
                [x, 285, x + 66, 371],
                selected.appearance.pets[i],
            );
        }
        push(More, "Back to the player", [14, 384, 346, 422], true);
        {
            for (i, value) in [
                VisualizerSize::Small,
                VisualizerSize::Medium,
                VisualizerSize::Large,
            ]
            .into_iter()
            .enumerate()
            {
                let x = 118 + i as i32 * 72;
                push(
                    Thickness(value),
                    ["Thin", "Medium", "Thick"][i],
                    [x, 448, x + 72, 478],
                    value == selected.appearance.thickness,
                );
                push(
                    Height(value),
                    ["Short", "Medium", "Tall"][i],
                    [x, 486, x + 72, 516],
                    value == selected.appearance.height,
                );
            }
            // The two finish choices set explicit values even if reselected.
            for (i, label) in ["Filled", "Outline"].into_iter().enumerate() {
                let x = 118 + i as i32 * 108;
                let outline = i == 1;
                push(
                    Finish(outline),
                    label,
                    [x, 524, x + 108, 554],
                    selected.appearance.outline == outline,
                );
            }
            for (i, (value, label)) in [
                (WidgetSize::Compact, "Compact"),
                (WidgetSize::Medium, "Medium"),
                (WidgetSize::Wide, "Wide"),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 118 + i as i32 * 72;
                push(
                    Size(value),
                    label,
                    [x, 562, x + 72, 592],
                    value == selected.size,
                );
            }
            push(Remove, "Remove widget", [110, 600, 250, 632], false);
        }
        self.controls.replace(buttons);
        self.invalidate();
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn hit(&self, point: POINT) -> Option<usize> {
        self.controls.borrow().iter().position(|button| {
            let r = button.rect;
            (r.left..r.right).contains(&point.x) && (r.top..r.bottom).contains(&point.y)
        })
    }

    pub fn hover(&self, point: Option<POINT>) {
        let next = point.and_then(|p| self.hit(p));
        // A held slider follows the pointer.
        let sliding = matches!(
            self.pressed.get(),
            Some(Action::Seek(_) | Action::Volume(_))
        );
        if self.hover.replace(next) != next || sliding {
            self.invalidate();
        }
    }

    fn action_at(&self, index: Option<usize>) -> Option<Action> {
        let controls = self.controls.borrow();
        let button = controls.get(index?)?;
        Some(button.action)
    }

    pub fn press(&self, point: POINT) {
        let index = self.hit(point);
        self.focus.set(index);
        self.pressed.set(self.action_at(index));
        self.invalidate();
    }

    pub fn release(&self, point: POINT) -> Option<Action> {
        let pressed = self.pressed.take()?;
        // A slider goes where the button is let go, even off its line.
        match pressed {
            Action::Seek(_) => {
                let duration = crate::media::snapshot()?.duration;
                Some(Action::Seek((self.along(SEEK, point.x) * duration) as u32))
            }
            Action::Volume(_) => Some(Action::Volume(
                (self.along(LOUD, point.x) * 100.0).round() as u32
            )),
            action => (self.action_at(self.hit(point)) == Some(action)).then_some(action),
        }
    }

    fn along(&self, [left, _, right, _]: [i32; 4], x: i32) -> f32 {
        ((x - self.px(left)) as f32 / self.px(right - left).max(1) as f32).clamp(0.0, 1.0)
    }

    pub fn keyboard(&self, step: i32) {
        let count = self.controls.borrow().len() as i32;
        if count == 0 {
            return;
        }
        self.focus.set(Some(
            self.focus
                .get()
                .map_or(if step > 0 { 0 } else { count - 1 }, |i| {
                    (i as i32 + step).rem_euclid(count)
                }) as usize,
        ));
        self.invalidate();
    }

    pub fn activate_focused(&self) -> Option<Action> {
        self.action_at(self.focus.get())
            .filter(|action| !matches!(action, Action::Seek(_) | Action::Volume(_)))
    }

    pub fn paint(&self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut ps);
            self.paint_contents(dc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    fn paint_contents(&self, dc: HDC) {
        let (width, height) = (self.px(WIDTH), self.px(self.height()));
        let mut buffer = self.buffer.borrow_mut();
        if buffer
            .as_ref()
            .is_none_or(|d| d.width != width || d.height != height)
        {
            *buffer = Dib::new(width, height).ok();
        }
        let Some(buffer) = buffer.as_mut() else {
            return;
        };
        if !self.expanded.get() {
            self.paint_player(buffer);
            unsafe {
                let _ = BitBlt(dc, 0, 0, width, height, Some(buffer.dc), 0, 0, SRCCOPY);
            }
            return;
        }
        let target = buffer.dc;
        let palette = Palette::current();
        let [ink, muted] = [palette.ink, palette.muted].map(theme::channels);
        let media = crate::media::snapshot();
        let selected = self.selection.get();
        unsafe {
            if let Some(glass) = self.glass.borrow().image() {
                let _ = BitBlt(target, 0, 0, width, height, Some(glass.dc), 0, 0, SRCCOPY);
            } else {
                buffer
                    .pixels()
                    .fill(glass::packed(theme::channels(palette.background)));
            }
            SetBkMode(target, TRANSPARENT);
            let title = self.font(16, 600);
            let small = self.font(theme::CAPTION, 400);
            let body = self.font(13, 600);
            let previous = SelectObject(target, title.into());

            let extra = self.expanded.get().then_some(OPTIONS_MODULE);
            for module in MODULES.into_iter().chain(extra) {
                theme::round(
                    target,
                    self.rect(module),
                    self.px(40),
                    palette.card,
                    palette.edge,
                    1,
                );
            }

            let (track, artist) = media.map_or_else(
                || {
                    (
                        "Nothing playing".to_owned(),
                        "Play something on this PC".to_owned(),
                    )
                },
                |media| (media.title, media.artist),
            );
            caption(target, &track, self.rect([30, 24, 300, 48]), ink, DT_LEFT);
            SelectObject(target, small.into());
            caption(
                target,
                &artist,
                self.rect([30, 48, 300, 66]),
                muted,
                DT_LEFT,
            );

            SelectObject(target, body.into());
            caption(
                target,
                "Visualizer",
                self.rect([30, 160, 200, 182]),
                ink,
                DT_LEFT,
            );
            SelectObject(target, small.into());
            if let Some(selected) = selected {
                let style = STYLES
                    .iter()
                    .find(|(value, _)| *value == selected.style)
                    .map_or("", |(_, name)| name);
                let summary = format!("{style} · {}", color_name(selected.appearance.color));
                caption(
                    target,
                    &summary,
                    self.rect([160, 160, 330, 182]),
                    muted,
                    DT_RIGHT,
                );
            }
            if self.expanded.get() {
                for (label, y) in OPTION_ROWS {
                    caption(
                        target,
                        label,
                        self.rect([30, y, 110, y + 30]),
                        muted,
                        DT_LEFT,
                    );
                    let r = self.rect([118, y, 334, y + 30]);
                    theme::round(
                        target,
                        r,
                        r.bottom - r.top,
                        palette.control,
                        palette.edge,
                        1,
                    );
                }
            }
            for (i, button) in self.controls.borrow().iter().enumerate() {
                let focused = self.focus.get() == Some(i) || self.hover.get() == Some(i);
                self.paint_control(target, button, focused, &palette);
            }
            SelectObject(target, previous);
            for font in [title, small, body] {
                let _ = DeleteObject(font.into());
            }
            let _ = BitBlt(dc, 0, 0, width, height, Some(target), 0, 0, SRCCOPY);
        }
    }

    /// The cover from side to side, melting into a dark shade of its own
    /// colour, and on that all there is to press.
    fn paint_player(&self, buffer: &mut Dib) {
        let (width, height) = (buffer.width, buffer.height);
        let dc = buffer.dc;
        let media = crate::media::snapshot();
        let cover = media.as_ref().and_then(|media| media.cover.clone());
        let shade = cover.as_ref().map_or(CALM, |cover| cover.shade);
        let soft = |part: f32| {
            std::array::from_fn::<u8, 3, _>(|i| {
                (f32::from(shade[i]) + (255.0 - f32::from(shade[i])) * part).round() as u8
            })
        };
        let flat = glass::packed(shade);
        let (melt, end) = (self.px(HEIGHT - 250 - MELT), width.min(height));
        // Liquid lets the desktop through, coloured by the cover.
        let behind = self.glass.borrow();
        let behind = behind
            .image()
            .filter(|_| theme::liquid_glass(&Palette::current()));
        if let Some(behind) = behind {
            unsafe {
                let _ = BitBlt(dc, 0, 0, width, height, Some(behind.dc), 0, 0, SRCCOPY);
                let _ = GdiFlush();
            }
        }
        let tinted = if theme::is_dark() { 0.52 } else { 0.68 };
        let pixels = buffer.pixels();
        if behind.is_some() {
            for pixel in pixels.iter_mut() {
                *pixel = glass::packed(glass::mix(glass::rgb(*pixel), shade, tinted));
            }
        } else {
            pixels.fill(flat);
        }
        if let Some(cover) = &cover {
            let side = crate::media::COVER as usize;
            for y in 0..end {
                let down = (y - melt) as f32 / (end - melt).max(1) as f32;
                let gone = melted(down);
                let row = &mut pixels[(y * width) as usize..((y + 1) * width) as usize];
                let from = y as usize * side / width.max(1) as usize;
                for (x, pixel) in row.iter_mut().enumerate() {
                    let art = cover.pixels[from.min(side - 1) * side
                        + (x * side / width.max(1) as usize).min(side - 1)];
                    let [_, r, g, b] = art.to_be_bytes();
                    let mixed = std::array::from_fn(|i| {
                        let art = f32::from([r, g, b][i]);
                        (art + (f32::from(shade[i]) - art) * gone).round() as u8
                    });
                    // The art melts into whatever stands below it.
                    *pixel = if behind.is_some() {
                        let art = [r, g, b];
                        glass::packed(glass::mix(art, glass::rgb(*pixel), gone))
                    } else {
                        glass::packed(mixed)
                    };
                }
            }
        }
        let text = |value: &str, bounds: [i32; 4], size, weight, color, align| {
            let font = self.font(size, weight);
            unsafe {
                let old = SelectObject(dc, font.into());
                caption(dc, value, self.rect(bounds), color, align);
                SelectObject(dc, old);
                let _ = DeleteObject(font.into());
            }
        };
        let sign = |value: &str, bounds: [i32; 4], size: i32, color: [u8; 3]| unsafe {
            let font = theme::icon_font(-self.px(size));
            let old = SelectObject(dc, font.into());
            caption(dc, value, self.rect(bounds), color, DT_CENTER);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
        };
        unsafe {
            SetBkMode(dc, TRANSPARENT);
        }
        if cover.is_none() {
            sign("\u{E8D6}", [0, 90, WIDTH, 230], 84, soft(0.35));
        }
        let (track, artist) = media.as_ref().map_or_else(
            || ("Nothing playing", "Play something on this PC"),
            |media| (media.title.as_str(), media.artist.as_str()),
        );
        text(
            track,
            [24, 326, 336, 352],
            19,
            600,
            [255; 3],
            DT_LEFT | DT_END_ELLIPSIS,
        );
        text(
            artist,
            [24, 352, 336, 372],
            13,
            400,
            soft(0.72),
            DT_LEFT | DT_END_ELLIPSIS,
        );

        let pointer = {
            let mut point = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut point);
                let _ = ScreenToClient(self.hwnd, &mut point);
            }
            point
        };
        let line = |[left, top, right, bottom]: [i32; 4], part: f32| {
            let middle = (top + bottom) / 2;
            let at = left + ((right - left) as f32 * part).round() as i32;
            let bar = |from: i32, to: i32, color: [u8; 3]| {
                if to > from {
                    let r = self.rect([from, middle - 2, to, middle + 2]);
                    theme::round(dc, r, r.bottom - r.top, rgb(color), rgb(color), 1);
                }
            };
            bar(left, right, soft(0.22));
            bar(left, at, [255; 3]);
            let knob = self.rect([at - 6, middle - 6, at + 6, middle + 6]);
            theme::round(
                dc,
                knob,
                knob.bottom - knob.top,
                rgb([255; 3]),
                rgb([255; 3]),
                1,
            );
        };
        let held = self.pressed.get();
        if let Some(media) = &media {
            if media.duration > 0.0 {
                let elapsed = match held {
                    Some(Action::Seek(_)) => self.along(SEEK, pointer.x) * media.duration,
                    _ => media.elapsed(),
                };
                line(SEEK, elapsed / media.duration);
                text(
                    &clock(elapsed),
                    [24, 404, 100, 420],
                    12,
                    400,
                    soft(0.72),
                    DT_LEFT,
                );
                let left = format!("-{}", clock(media.duration - elapsed));
                text(&left, [260, 404, 336, 420], 12, 400, soft(0.72), DT_RIGHT);
            }
            if let Some((volume, muted)) = media.volume {
                let volume = match held {
                    Some(Action::Volume(_)) => self.along(LOUD, pointer.x),
                    _ if muted => 0.0,
                    _ => volume,
                };
                sign(
                    if volume == 0.0 {
                        "\u{E74F}"
                    } else {
                        "\u{E992}"
                    },
                    [22, 494, 44, 514],
                    15,
                    soft(0.6),
                );
                sign("\u{E995}", [316, 494, 340, 514], 15, soft(0.6));
                line(LOUD, volume);
            }
        }
        for (i, button) in self.controls.borrow().iter().enumerate() {
            let focused = self.focus.get() == Some(i) || self.hover.get() == Some(i);
            let r = button.rect;
            let disc = |fill: [u8; 3]| {
                theme::round(dc, r, r.bottom - r.top, rgb(fill), rgb(fill), 1);
            };
            let logical = |v: i32| (v as f32 / self.scale.get()).round() as i32;
            let bounds = [r.left, r.top, r.right, r.bottom].map(logical);
            match button.action {
                Action::Seek(_) | Action::Volume(_) => {}
                Action::Playback => {
                    let palette = Palette::current();
                    let accent = theme::channels(palette.accent);
                    disc(if focused {
                        accent.map(|c| c.saturating_add(24))
                    } else {
                        accent
                    });
                    let inset = self.px(15);
                    let art = RECT {
                        left: r.left + inset,
                        top: r.top + inset,
                        right: r.right - inset,
                        bottom: r.bottom - inset,
                    };
                    let icon = if button.label == "Pause" {
                        Icon::PauseSolid
                    } else {
                        Icon::PlaySolid
                    };
                    studio::draw_sprite(dc, art, |size| widget_icons::pixels(icon, size, [255; 3]));
                }
                action => {
                    let quiet = matches!(action, Action::Close);
                    if focused || button.selected || quiet {
                        disc(soft(if focused { 0.26 } else { 0.15 }));
                    }
                    let size = match action {
                        Action::Previous | Action::Next => 20,
                        Action::Close => 11,
                        _ => 16,
                    };
                    sign(button.label, bounds, size, [255; 3]);
                }
            }
        }
    }

    fn paint_control(&self, dc: HDC, button: &Control, focused: bool, palette: &Palette) {
        let r = button.rect;
        let ink = theme::channels(palette.ink);
        let pill = |r: RECT, fill: COLORREF, edge: COLORREF, width: i32| {
            theme::round(dc, r, r.bottom - r.top, fill, edge, width);
        };
        let ring = if focused {
            palette.accent
        } else {
            palette.edge
        };
        match button.action {
            Action::Color(color) => self.paint_swatch(dc, r, color, button.selected, focused),
            Action::Pet(animal) => {
                let side = r.right - r.left;
                let disc = RECT {
                    bottom: r.top + side,
                    ..r
                };
                pill(
                    disc,
                    if button.selected {
                        palette.selection
                    } else {
                        palette.control
                    },
                    if button.selected {
                        palette.accent
                    } else {
                        ring
                    },
                    if button.selected || focused {
                        self.px(2)
                    } else {
                        1
                    },
                );
                let inset = self.px(7);
                let art = RECT {
                    left: disc.left + inset,
                    top: disc.top + inset,
                    right: disc.right - inset,
                    bottom: disc.bottom - inset,
                };
                studio::draw_sprite(dc, art, |size| {
                    widget_icons::dancer(
                        Dancer {
                            animal,
                            pose: if button.selected {
                                Pose::LeftUp
                            } else {
                                Pose::Rest
                            },
                            happy: button.selected,
                        },
                        size,
                    )
                });
                let name = RECT {
                    top: disc.bottom,
                    ..r
                };
                caption(dc, button.label, name, ink, DT_CENTER);
            }
            Action::Playback | Action::Previous | Action::Next => {
                let play = button.action == Action::Playback;
                if play {
                    pill(r, palette.selected, ring, if focused { 2 } else { 1 });
                } else if focused {
                    pill(r, palette.control, palette.accent, 1);
                }
                let icon = match button.action {
                    Action::Previous => Icon::Previous,
                    Action::Next => Icon::Next,
                    _ if button.label == "Pause" => Icon::PauseSolid,
                    _ => Icon::PlaySolid,
                };
                let inset = self.px(if play { 13 } else { 8 });
                let art = RECT {
                    left: r.left + inset,
                    top: r.top + inset,
                    right: r.right - inset,
                    bottom: r.bottom - inset,
                };
                let color = if play { [255; 3] } else { ink };
                studio::draw_sprite(dc, art, |size| widget_icons::pixels(icon, size, color));
            }
            Action::Style(style) => {
                if button.selected || focused {
                    let fill = if button.selected {
                        palette.selected
                    } else {
                        palette.control
                    };
                    theme::round(
                        dc,
                        r,
                        self.px(22),
                        fill,
                        if focused { palette.accent } else { fill },
                        if focused { self.px(2) } else { 1 },
                    );
                }
                let color = if button.selected { [255; 3] } else { ink };
                self.paint_glyph(dc, r, style, color);
            }
            Action::Close => {
                pill(r, palette.control, ring, 1);
                caption(dc, button.label, r, ink, DT_CENTER);
            }
            Action::More => {
                pill(r, palette.card, ring, 1);
                caption(dc, button.label, r, ink, DT_CENTER);
            }
            Action::Remove => {
                pill(r, palette.control, ring, 1);
                caption(
                    dc,
                    button.label,
                    r,
                    theme::channels(palette.danger),
                    DT_CENTER,
                );
            }
            _ => {
                let inset = self.px(3);
                let segment = RECT {
                    left: r.left + inset,
                    top: r.top + inset,
                    right: r.right - inset,
                    bottom: r.bottom - inset,
                };
                if button.selected || focused {
                    let fill = if button.selected {
                        palette.selected
                    } else {
                        palette.preview
                    };
                    pill(
                        segment,
                        fill,
                        if focused { palette.accent } else { fill },
                        if focused { self.px(2) } else { 1 },
                    );
                }
                let color = if button.selected { [255; 3] } else { ink };
                caption(dc, button.label, r, color, DT_CENTER);
            }
        }
    }

    /// A small picture of each visualizer style.
    fn paint_glyph(&self, dc: HDC, r: RECT, style: Visualizer, color: [u8; 3]) {
        let paint = rgb(color);
        let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let mark = |x: i32, y: i32, w: i32, h: i32| {
            let shape = RECT {
                left: cx + self.px(x),
                top: cy + self.px(y),
                right: cx + self.px(x) + self.px(w).max(1),
                bottom: cy + self.px(y) + self.px(h).max(1),
            };
            theme::round(dc, shape, self.px(w.min(h)), paint, paint, 1);
        };
        match style {
            Visualizer::Bars => {
                for (i, h) in [8, 16, 11, 14].into_iter().enumerate() {
                    mark(-9 + i as i32 * 5, 8 - h, 3, h);
                }
            }
            Visualizer::Stacks => {
                for (column, rows) in [2, 4, 3].into_iter().enumerate() {
                    for row in 0..rows {
                        mark(-8 + column as i32 * 6, 5 - row * 4, 5, 3);
                    }
                }
            }
            Visualizer::Spikes => {
                for (i, h) in [6, 12, 17, 9, 14, 7].into_iter().enumerate() {
                    mark(-10 + i as i32 * 4, 8 - h, 2, h);
                }
            }
            Visualizer::Wave => {
                for (i, h) in [4, 10, 16, 8, 14, 5].into_iter().enumerate() {
                    mark(-10 + i as i32 * 4, -h / 2, 2, h);
                }
            }
            Visualizer::Dots => {
                for (column, rows) in [2, 4, 3].into_iter().enumerate() {
                    for row in 0..rows {
                        mark(-8 + column as i32 * 6, 5 - row * 5, 4, 4);
                    }
                }
            }
            Visualizer::Level => {
                for i in 0..5 {
                    mark(-11 + i * 5, -3, 3, 7);
                }
            }
            Visualizer::Off => unsafe {
                let pen = CreatePen(PS_SOLID, self.px(2), paint);
                let old_pen = SelectObject(dc, pen.into());
                let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
                let size = self.px(8);
                let _ = Ellipse(dc, cx - size, cy - size, cx + size, cy + size);
                let slant = self.px(5);
                let _ = MoveToEx(dc, cx - slant, cy + slant, None);
                let _ = LineTo(dc, cx + slant, cy - slant);
                SelectObject(dc, old_brush);
                SelectObject(dc, old_pen);
                let _ = DeleteObject(pen.into());
            },
        }
    }

    /// A round sample of the colour, ringed when chosen.
    fn paint_swatch(
        &self,
        dc: HDC,
        r: RECT,
        color: VisualizerColor,
        selected: bool,
        focused: bool,
    ) {
        let palette = Palette::current();
        if selected || focused {
            theme::round(
                dc,
                r,
                r.bottom - r.top,
                palette.control,
                if selected {
                    palette.accent
                } else {
                    palette.muted
                },
                self.px(2),
            );
        }
        let inset = self.px(4);
        let size = r.right - r.left - inset * 2;
        studio::draw_sprite(
            dc,
            RECT {
                left: r.left + inset,
                top: r.top + inset,
                right: r.right - inset,
                bottom: r.bottom - inset,
            },
            |_| Some(disc(size, color)),
        );
    }

    fn font(&self, size: i32, weight: i32) -> HFONT {
        theme::font(-self.px(size), weight)
    }
}

/// A premultiplied, smooth-edged circle filled with the colour's gradient.
fn disc(size: i32, color: VisualizerColor) -> std::rc::Rc<[u32]> {
    let radius = size as f32 / 2.0;
    (0..size * size)
        .map(|index| {
            let x = (index % size) as f32 + 0.5;
            let y = (index / size) as f32 + 0.5;
            let alpha = (radius + 0.5 - (x - radius).hypot(y - radius)).clamp(0.0, 1.0);
            let shade = widget_tiles::visualizer_color(color, x / size as f32);
            let [red, green, blue] =
                shade.map(|channel| (f32::from(channel) * alpha).round() as u32);
            (((alpha * 255.0) as u32) << 24) | (red << 16) | (green << 8) | blue
        })
        .collect()
}

fn color_name(color: VisualizerColor) -> &'static str {
    match color {
        VisualizerColor::Automatic => "Auto",
        VisualizerColor::Blue => "Blue",
        VisualizerColor::Violet => "Violet",
        VisualizerColor::Green => "Green",
        VisualizerColor::Pink => "Pink",
        VisualizerColor::Rainbow => "Rainbow",
    }
}

/// How much of the shade is over the cover, `down` the way through the melt.
fn melted(down: f32) -> f32 {
    const STOPS: [(f32, f32); 6] = [
        (0.0, 0.0),
        (0.3, 0.16),
        (0.62, 0.66),
        (0.86, 0.96),
        (0.94, 1.0),
        (1.0, 1.0),
    ];
    let mut last = STOPS[0];
    for next in STOPS {
        if down <= next.0 {
            let span = (next.0 - last.0).max(0.001);
            return last.1 + (next.1 - last.1) * ((down - last.0) / span).clamp(0.0, 1.0);
        }
        last = next;
    }
    1.0
}

fn clock(seconds: f32) -> String {
    let all = seconds.max(0.0) as u32;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn rgb([r, g, b]: [u8; 3]) -> COLORREF {
    COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
}

fn caption(dc: HDC, label: &str, mut rect: RECT, color: [u8; 3], alignment: DRAW_TEXT_FORMAT) {
    let mut text = wide(label);
    text.pop();
    unsafe {
        SetTextColor(dc, rgb(color));
        crate::theme::draw_text(
            dc,
            &mut text,
            &mut rect,
            alignment | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_of_a_track_and_the_melt_of_its_cover() {
        assert_eq!(
            (clock(21.9), clock(3725.0), clock(-4.0)),
            ("0:21".into(), "1:02:05".into(), "0:00".into())
        );
        assert_eq!(
            (melted(-1.0), melted(0.0), melted(1.0), melted(2.0)),
            (0.0, 0.0, 1.0, 1.0)
        );
        assert!(melted(0.3) < melted(0.62));
    }

    #[test]
    #[ignore = "renders the README player from synthetic data; run with --test-threads=1"]
    fn render_readme_player() {
        use crate::glass::stage;
        theme::register_fonts();
        let folder = std::path::PathBuf::from(std::env::var_os("GLASSDRIFT_PREVIEWS").unwrap());
        theme::set_accent("#f472b6");
        theme::configure(
            crate::settings::Appearance::Dark,
            crate::settings::GlassFinish::Liquid,
        );
        // A sunset over water, drawn here so no one's artwork is shipped.
        let side = crate::media::COVER as i32;
        let pixels: Vec<u32> = (0..side * side)
            .map(|i| {
                let (x, y) = (i % side, i / side);
                let sun = (x - 256).pow(2) + (y - 210).pow(2) < 130 * 130 && y < 290;
                let ripple = y >= 300 && y % 34 < 9 && (x - 256).abs() < 150 - (y - 300) / 2;
                glass::packed(if sun || ripple {
                    [255, 196, 62]
                } else if y < 290 {
                    [255, 88, 48]
                } else {
                    [172, 38, 34]
                })
            })
            .collect();
        let shade = crate::media::shade(&pixels);
        crate::media::preview(crate::media::Snapshot {
            title: "Liquid Light".into(),
            artist: "glassdrift".into(),
            playing: true,
            cover: Some(std::sync::Arc::new(crate::media::Cover { pixels, shade })),
            position: 21.0,
            duration: 200.0,
            shuffle: Some(true),
            repeat: Some(crate::media::Repeat::Off),
            volume: Some((0.6, false)),
            read: None,
        });
        unsafe extern "system" fn proc(
            hwnd: HWND,
            msg: u32,
            wp: windows::Win32::Foundation::WPARAM,
            lp: windows::Win32::Foundation::LPARAM,
        ) -> windows::Win32::Foundation::LRESULT {
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        let instance = unsafe {
            windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                .unwrap()
                .into()
        };
        let panel = MediaPanel::new(instance, HWND::default(), Some(proc)).unwrap();
        panel.update(Selection {
            style: Visualizer::Bars,
            appearance: Default::default(),
            size: WidgetSize::Medium,
            playing: Some(true),
        });
        let canvas = [WIDTH + 100, HEIGHT + 60];
        let mut behind = Dib::new(WIDTH, HEIGHT).unwrap();
        stage::glass(&mut behind, [50, 30], canvas, RADIUS as f32);
        panel.glass.borrow_mut().show_image(behind);
        let mut buffer = Dib::new(WIDTH, HEIGHT).unwrap();
        panel.paint_player(&mut buffer);
        stage::save(
            &folder.join("readme-player.png"),
            buffer.pixels(),
            [WIDTH, HEIGHT],
            [50, 30],
            canvas,
            RADIUS as f32,
        );
    }
}
