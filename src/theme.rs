//! The one set of colours, glass treatment and text-field behaviour shared by
//! every GlassDrift window.

use crate::accent;
use crate::dock::Dib;
use crate::glass::{self, Sampler};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetParent, GetWindowTextLengthW, SendMessageW, WM_CONTEXTMENU, WM_GETFONT,
    WM_KEYUP, WM_KILLFOCUS, WM_PAINT, WM_SETFOCUS, WM_SETTEXT,
};
use windows::core::{PCWSTR, w};

/// The one typeface used by every GlassDrift window.
pub const FONT_FACE: PCWSTR = w!("Poppins");

static FONT_RESOURCES: std::sync::OnceLock<Vec<isize>> = std::sync::OnceLock::new();

/// Register bundled Poppins faces for this process without installing anything
/// into Windows. Keep the backing bytes and GDI registrations for the app life.
pub fn register_fonts() {
    FONT_RESOURCES.get_or_init(|| {
        let faces: [&[u8]; 3] = [
            include_bytes!("../assets/fonts/poppins/Poppins-Regular.ttf"),
            include_bytes!("../assets/fonts/poppins/Poppins-SemiBold.ttf"),
            include_bytes!("../assets/fonts/poppins/Poppins-Bold.ttf"),
        ];
        faces
            .iter()
            .filter_map(|bytes| {
                let mut count = 0u32;
                let count_ptr = std::ptr::from_mut(&mut count).cast_const();
                let handle = unsafe {
                    AddFontMemResourceEx(bytes.as_ptr().cast(), bytes.len() as u32, None, count_ptr)
                };
                (!handle.0.is_null() && count > 0).then_some(handle.0 as usize as isize)
            })
            .collect()
    });
}

/// The type scale, in logical pixels.
pub const SECTION: i32 = 18;
pub const BODY: i32 = 14;
pub const CAPTION: i32 = 12;

static DARK: AtomicBool = AtomicBool::new(false);
/// The accent as 0x00BBGGRR, and the setting it came from.
static ACCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x00f7_a27a);
static ACCENT_CHOICE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn set_accent(choice: &str) {
    if let Ok(mut held) = ACCENT_CHOICE.lock() {
        choice.clone_into(&mut held);
    }
    apply_accent();
}

fn apply_accent() {
    let choice = ACCENT_CHOICE.lock().map(|c| c.clone()).unwrap_or_default();
    let [r, g, b] = accent::resolve(&choice);
    ACCENT.store(u32::from_le_bytes([r, g, b, 0]), Ordering::Relaxed);
    let skin = skin();
    glass::set_tint(is_dark(), skin.surface, skin.card);
}

pub fn accent_color() -> [u8; 3] {
    let [r, g, b, _] = ACCENT.load(Ordering::Relaxed).to_le_bytes();
    [r, g, b]
}

/// A colour of the accent's hue: how every surface takes on the theme.
pub fn tone(saturation: f32, lightness: f32) -> [u8; 3] {
    let color = accent_color();
    // A grey accent keeps everything grey.
    let scale = (accent::saturation(color) * 2.0).min(1.0);
    accent::from_hsl(accent::hue(color), saturation * scale, lightness)
}
/// The colours of the dock and of every glass surface, so all of them change
/// together with the theme and the accent.
#[derive(Clone, Copy)]
pub struct Skin {
    /// The body of the glass.
    pub surface: [u8; 3],
    /// Widget cards and status chips resting on it.
    pub card: [u8; 3],
    pub hover: [u8; 3],
    pub ink: [u8; 3],
    pub dim: [u8; 3],
    /// Dividers, grips and markers.
    pub line: [u8; 3],
    /// The accent, readable on `surface`.
    pub accent: [u8; 3],
}

pub fn skin() -> Skin {
    skin_for(is_dark())
}

/// The shaders ask for this at every pixel, and working out the accent's shades
/// searches for contrast, so each is kept until the accent changes.
pub fn skin_for(dark: bool) -> Skin {
    /// The accent a skin was mixed from, and the skin.
    type Held = Option<([u8; 3], Skin)>;
    thread_local! {
        static HELD: std::cell::Cell<[Held; 2]> =
            const { std::cell::Cell::new([None; 2]) };
    }
    let color = accent_color();
    let mut held = HELD.get();
    if let Some((of, skin)) = held[usize::from(dark)]
        && of == color
    {
        return skin;
    }
    let skin = mix_skin(dark);
    held[usize::from(dark)] = Some((color, skin));
    HELD.set(held);
    skin
}

fn mix_skin(dark: bool) -> Skin {
    let accent = accent::vivid(accent_color());
    if dark {
        Skin {
            surface: tone(0.24, 0.13),
            card: tone(0.22, 0.19),
            hover: tone(0.34, 0.32),
            ink: [246, 247, 250],
            dim: tone(0.28, 0.77),
            line: tone(0.35, 0.82),
            accent,
        }
    } else {
        Skin {
            surface: tone(0.48, 0.91),
            card: tone(0.50, 0.975),
            hover: tone(0.45, 0.82),
            ink: [24, 26, 32],
            dim: tone(0.20, 0.34),
            line: tone(0.30, 0.38),
            accent: accent::deep(accent),
        }
    }
}

/// Changes whenever anything that colours a surface does.
pub fn revision() -> u64 {
    let [r, g, b] = accent_color();
    u64::from(u32::from_le_bytes([r, g, b, u8::from(is_dark())]))
        | u64::from(FINISH.load(Ordering::Relaxed)) << 32
}

static APPEARANCE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static FINISH: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn configure(appearance: crate::settings::Appearance, finish: crate::settings::GlassFinish) {
    APPEARANCE.store(
        match appearance {
            crate::settings::Appearance::System => 0,
            crate::settings::Appearance::Light => 1,
            crate::settings::Appearance::Dark => 2,
        },
        Ordering::Relaxed,
    );
    FINISH.store(
        match finish {
            crate::settings::GlassFinish::Liquid => 0,
            crate::settings::GlassFinish::Frosted => 1,
            crate::settings::GlassFinish::Solid => 2,
        },
        Ordering::Relaxed,
    );
    crate::glass::set_finish(FINISH.load(Ordering::Relaxed));
    refresh_system_appearance();
}

pub fn refresh_system_appearance() {
    let dark = match APPEARANCE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => crate::widget_data::system::read_light_theme() == Some(false),
    };
    DARK.store(dark, Ordering::Relaxed);
    apply_accent();
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

static HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);

pub fn set_high_contrast(high: bool) {
    HIGH_CONTRAST.store(high, Ordering::Relaxed);
}

pub const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | (g << 8) | (b << 16))
}

pub fn channels(color: COLORREF) -> [u8; 3] {
    let [r, g, b, _] = color.0.to_le_bytes();
    [r, g, b]
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub high: bool,
    pub background: COLORREF,
    pub header: COLORREF,
    pub card: COLORREF,
    pub control: COLORREF,
    pub edge: COLORREF,
    pub rim: COLORREF,
    pub ink: COLORREF,
    pub muted: COLORREF,
    pub accent: COLORREF,
    pub selected: COLORREF,
    /// Tint behind a highlighted row; keeps `ink` readable on top.
    pub selection: COLORREF,
    pub preview: COLORREF,
    pub track: COLORREF,
    pub positive: COLORREF,
    pub warning: COLORREF,
    pub danger: COLORREF,
}

impl Palette {
    pub fn new(high: bool) -> Self {
        Self::for_appearance(high, is_dark())
    }

    pub fn for_appearance(high: bool, dark: bool) -> Self {
        if high {
            let black = rgb(0, 0, 0);
            let white = rgb(255, 255, 255);
            let cyan = rgb(143, 247, 231);
            return Self {
                high,
                background: black,
                header: black,
                card: black,
                control: black,
                edge: white,
                rim: white,
                ink: white,
                muted: white,
                accent: cyan,
                selected: rgb(22, 51, 55),
                selection: rgb(22, 51, 55),
                preview: black,
                track: rgb(70, 70, 70),
                positive: cyan,
                warning: rgb(255, 214, 102),
                danger: rgb(255, 150, 160),
            };
        }
        let color = |[r, g, b]: [u8; 3]| rgb(r.into(), g.into(), b.into());
        let shade = |s, l| color(tone(s, l));
        let base = accent_color();
        if dark {
            let accent = accent::vivid(base);
            return Self {
                high,
                background: shade(0.16, 0.11),
                header: shade(0.18, 0.14),
                card: shade(0.15, 0.165),
                control: shade(0.14, 0.19),
                edge: shade(0.14, 0.29),
                rim: shade(0.16, 0.40),
                ink: rgb(246, 246, 248),
                muted: shade(0.14, 0.74),
                accent: color(accent),
                selected: color(accent::deep(accent)),
                selection: color(glass::mix(tone(0.15, 0.165), accent, 0.26)),
                preview: shade(0.20, 0.15),
                track: shade(0.14, 0.26),
                positive: rgb(120, 229, 174),
                warning: rgb(255, 208, 132),
                danger: rgb(255, 169, 179),
            };
        }
        let accent = accent::deep(accent::vivid(base));
        Self {
            high,
            background: shade(0.34, 0.945),
            header: shade(0.36, 0.968),
            card: shade(0.40, 0.982),
            control: rgb(255, 255, 255),
            edge: shade(0.22, 0.86),
            rim: shade(0.24, 0.87),
            ink: rgb(22, 22, 26),
            muted: shade(0.10, 0.33),
            accent: color(accent),
            selected: color(accent),
            selection: color(glass::mix([255; 3], accent, 0.16)),
            preview: shade(0.36, 0.93),
            track: shade(0.18, 0.84),
            positive: rgb(17, 122, 82),
            warning: rgb(166, 90, 0),
            danger: rgb(180, 35, 52),
        }
    }

    pub fn current() -> Self {
        Self::new(HIGH_CONTRAST.load(Ordering::Relaxed))
    }
}

/// Poppins, as a `LOGFONTW` names it.
pub fn face_name() -> [u16; 32] {
    let mut name = [0; 32];
    for (slot, unit) in name.iter_mut().zip(unsafe { FONT_FACE.as_wide() }) {
        *slot = *unit;
    }
    name
}

/// Creates the app font using the bundled Poppins family.
pub fn font(height: i32, weight: i32) -> HFONT {
    let weight = match weight {
        ..600 => 400,
        600..700 => 600,
        _ => 700,
    };
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            // Natural widths: the GDI-compatible ones space Poppins unevenly.
            FONT_QUALITY(CLEARTYPE_NATURAL_QUALITY as u8),
            0,
            FONT_FACE,
        )
    }
}

/// Returns `"Segoe Fluent Icons"` when installed (Windows 11) and falls back
/// to `"Segoe MDL2 Assets"` (built into Windows 10).
pub fn icon_font_face() -> PCWSTR {
    static HAS_FLUENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let has_fluent = *HAS_FLUENT.get_or_init(|| {
        unsafe extern "system" fn callback(
            _logfont: *const LOGFONTW,
            _textmetric: *const TEXTMETRICW,
            _font_type: u32,
            lparam: LPARAM,
        ) -> i32 {
            unsafe {
                *(lparam.0 as *mut bool) = true;
            }
            0
        }
        let mut found = false;
        let mut query = LOGFONTW {
            lfCharSet: DEFAULT_CHARSET,
            ..Default::default()
        };
        let face = w!("Segoe Fluent Icons");
        for (slot, unit) in query.lfFaceName.iter_mut().zip(unsafe { face.as_wide() }) {
            *slot = *unit;
        }
        unsafe {
            let dc = GetDC(None);
            if !dc.is_invalid() {
                let _ = EnumFontFamiliesExW(
                    dc,
                    &query,
                    Some(callback),
                    LPARAM(std::ptr::from_mut(&mut found) as isize),
                    0,
                );
                let _ = ReleaseDC(None, dc);
            }
        }
        found
    });
    if has_fluent {
        w!("Segoe Fluent Icons")
    } else {
        w!("Segoe MDL2 Assets")
    }
}

/// Creates a system glyph icon font compatible with both Windows 10 and 11.
pub fn icon_font(height: i32) -> HFONT {
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            icon_font_face(),
        )
    }
}

/// How much larger than shown text is drawn before being scaled down.
const FINE: i32 = 4;

thread_local! {
    static TEXT_SURFACES: std::cell::RefCell<[Option<Dib>; 2]> =
        const { std::cell::RefCell::new([None, None]) };
}

fn surface(slot: &mut Option<Dib>, width: i32, height: i32) -> Option<&mut Dib> {
    if slot
        .as_ref()
        .is_none_or(|old| old.width < width || old.height < height)
    {
        *slot = Dib::new(width.max(64), height.max(64)).ok();
    }
    slot.as_mut()
}

/// How much of each pixel of a `width` by `height` box `text` covers, set in
/// `face`. Windows snaps small Poppins to whole pixels, which spaces its letters
/// unevenly and lets them bounce off the baseline, so it is drawn large and
/// averaged down.
pub fn text_coverage(
    face: &LOGFONTW,
    text: &mut [u16],
    [width, height]: [i32; 2],
    format: DRAW_TEXT_FORMAT,
) -> Option<Vec<u8>> {
    if width <= 0 || height <= 0 || width > 4096 || height > 2048 {
        return None;
    }
    register_fonts();
    let mut face = *face;
    face.lfHeight *= FINE;
    face.lfWidth = 0;
    face.lfQuality = ANTIALIASED_QUALITY;
    TEXT_SURFACES.with_borrow_mut(|[large, _]| {
        let large = surface(large, width * FINE, height * FINE)?;
        let stride = large.width as usize;
        large.pixels().fill(0);
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: width * FINE,
            bottom: height * FINE,
        };
        unsafe {
            let font = CreateFontIndirectW(&face);
            let old = SelectObject(large.dc, font.into());
            SetTextColor(large.dc, COLORREF(0x00ff_ffff));
            SetBkMode(large.dc, TRANSPARENT);
            DrawTextW(large.dc, text, &mut bounds, format);
            SelectObject(large.dc, old);
            let _ = DeleteObject(font.into());
            let _ = GdiFlush();
        }
        let pixels = large.pixels();
        let fine = FINE as usize;
        let mut coverage = Vec::with_capacity((width * height) as usize);
        for y in 0..height as usize {
            for x in 0..width as usize {
                let sum: u32 = (0..fine)
                    .flat_map(|row| {
                        let start = (y * fine + row) * stride + x * fine;
                        &pixels[start..start + fine]
                    })
                    .map(|pixel| pixel & 255)
                    .sum();
                coverage.push((sum / (fine * fine) as u32) as u8);
            }
        }
        Some(coverage)
    })
}

/// `DrawTextW` with even letters: same arguments, same font and colour.
pub fn draw_text(dc: HDC, text: &mut [u16], rect: &mut RECT, format: DRAW_TEXT_FORMAT) -> i32 {
    if format.0 & DT_CALCRECT.0 != 0 {
        return unsafe { DrawTextW(dc, text, rect, format) };
    }
    let mut face = LOGFONTW::default();
    let mut corners = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
    ];
    // A mapped surface draws in its own units; the letters are set in pixels.
    let mut unit = [POINT { x: 0, y: 0 }, POINT { x: 0, y: 1000 }];
    let colour = unsafe {
        let font = GetCurrentObject(dc, OBJ_FONT);
        let size = std::mem::size_of::<LOGFONTW>() as i32;
        if GetObjectW(font, size, Some((&raw mut face).cast())) == 0
            || !LPtoDP(dc, &mut corners).as_bool()
            || !LPtoDP(dc, &mut unit).as_bool()
        {
            return DrawTextW(dc, text, rect, format);
        }
        channels(GetTextColor(dc))
    };
    face.lfHeight = (face.lfHeight as f32 * (unit[1].y - unit[0].y) as f32 / 1000.0).round() as i32;
    let [width, height] = [corners[1].x - corners[0].x, corners[1].y - corners[0].y];
    let Some(coverage) = text_coverage(&face, text, [width, height], format) else {
        return 0;
    };
    TEXT_SURFACES.with_borrow_mut(|[_, ink]| {
        let Some(ink) = surface(ink, width, height) else {
            return;
        };
        let stride = ink.width as usize;
        let pixels = ink.pixels();
        for (y, row) in coverage.chunks(width as usize).enumerate() {
            for (x, &cover) in row.iter().enumerate() {
                let alpha = u32::from(cover);
                let [r, g, b] = colour.map(|c| (u32::from(c) * alpha + 127) / 255);
                pixels[y * stride + x] = (alpha << 24) | (r << 16) | (g << 8) | b;
            }
        }
        unsafe {
            let _ = GdiFlush();
            let saved = SaveDC(dc);
            SetMapMode(dc, MM_TEXT);
            let _ = SetViewportOrgEx(dc, 0, 0, None);
            let _ = SetWindowOrgEx(dc, 0, 0, None);
            let _ = AlphaBlend(
                dc,
                corners[0].x,
                corners[0].y,
                width,
                height,
                ink.dc,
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
            let _ = RestoreDC(dc, saved);
        }
    });
    height
}

/// The frosted surface colour at a relative position, optionally letting a
/// little of the sampled desktop through.
pub fn frost(sample: Option<[u8; 3]>, horizontal: f32, vertical: f32) -> [u8; 3] {
    let upper = glass::mix([250, 248, 255], [215, 247, 250], horizontal);
    let lower = glass::mix([218, 226, 245], [223, 246, 254], horizontal);
    let frost = glass::mix(upper, lower, vertical);
    let frost = sample.map_or(frost, |sample| glass::mix(frost, sample, 0.10));
    if is_dark() { dark_glass(frost) } else { frost }
}

pub fn dark_glass(color: [u8; 3]) -> [u8; 3] {
    let veil = match FINISH.load(Ordering::Relaxed) {
        1 => 0.38,
        2 => 0.0,
        _ => 0.22,
    };
    if veil == 0.0 {
        color
    } else {
        glass::mix(tone(0.45, 0.10), color, veil)
    }
}

/// How much of a surface colour covers the glass behind it.
fn coverage(fill: COLORREF, palette: &Palette) -> f32 {
    if FINISH.load(Ordering::Relaxed) == 2 {
        return 1.0;
    }
    if palette.high {
        1.0
    } else if fill == palette.card {
        if FINISH.load(Ordering::Relaxed) == 1 {
            0.76
        } else {
            0.46
        }
    } else if fill == palette.control || fill == palette.header {
        if FINISH.load(Ordering::Relaxed) == 1 {
            0.88
        } else {
            0.62
        }
    } else if fill == palette.preview {
        0.44
    } else {
        1.0
    }
}

/// The width of `text` set at `size`, in the same units as `size`.
pub fn text_width(text: &str, size: i32, weight: i32) -> i32 {
    register_fonts();
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut extent = windows::Win32::Foundation::SIZE::default();
    unsafe {
        let dc = CreateCompatibleDC(None);
        let face = font(-size * 16, weight);
        let old = SelectObject(dc, face.into());
        let _ = GetTextExtentPoint32W(dc, &wide, &mut extent);
        SelectObject(dc, old);
        let _ = DeleteObject(face.into());
        let _ = DeleteDC(dc);
    }
    (extent.cx + 15) / 16
}

/// Whether windows are to show Liquid glass.
pub fn liquid_glass(palette: &Palette) -> bool {
    !palette.high && FINISH.load(Ordering::Relaxed) == 0
}

/// Lays a translucent sheet of `color` over `area`.
pub fn veil(dc: HDC, area: RECT, [red, green, blue]: [u8; 3], opacity: f32) {
    let Ok(mut pixel) = Dib::new(1, 1) else {
        return;
    };
    let alpha = opacity.clamp(0.0, 1.0);
    let [red, green, blue] = [red, green, blue].map(|c| (f32::from(c) * alpha).round() as u32);
    pixel.pixels()[0] =
        (((alpha * 255.0).round() as u32) << 24) | (red << 16) | (green << 8) | blue;
    unsafe {
        let _ = GdiFlush();
        let _ = AlphaBlend(
            dc,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            pixel.dc,
            0,
            0,
            1,
            1,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            },
        );
    }
}

/// A thin rounded frame just inside `area`.
pub fn outline(dc: HDC, area: RECT, diameter: i32, [red, green, blue]: [u8; 3]) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, rgb(red.into(), green.into(), blue.into()));
        let old_pen = SelectObject(dc, pen.into());
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let _ = RoundRect(
            dc,
            area.left,
            area.top,
            area.right,
            area.bottom,
            diameter,
            diameter,
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        let _ = DeleteObject(pen.into());
    }
}

/// Fills and outlines a rounded rectangle with smooth edges. Surface colours
/// are translucent and get a specular rim; `diameter` is the corner ellipse.
pub fn round(dc: HDC, r: RECT, diameter: i32, fill: COLORREF, edge: COLORREF, width: i32) {
    let palette = Palette::current();
    shape(dc, r, diameter, fill, edge, width, coverage(fill, &palette));
}

fn shape(
    dc: HDC,
    r: RECT,
    diameter: i32,
    fill: COLORREF,
    edge: COLORREF,
    width: i32,
    opacity: f32,
) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let Ok(mut image) = crate::dock::Dib::new(w.max(1), h.max(1)) else {
        return;
    };
    let palette = Palette::current();
    let radius = (diameter as f32 / 2.0).min(w.min(h) as f32 / 2.0);
    let bounds = [0.0, 0.0, w as f32, h as f32];
    // Neutral outlines become light on glass; accents and focus rings stay.
    let specular = !palette.high
        && !is_dark()
        && (edge == palette.edge || edge == palette.rim || edge == fill);
    // On Liquid every surface is a little pane of its own, lit at two corners.
    let lit = !palette.high
        && FINISH.load(Ordering::Relaxed) == 0
        && w.min(h) >= 20
        && (edge == palette.edge || edge == palette.rim || edge == fill);
    let width = width.max(1) as f32;
    let base = channels(fill);
    let outline = channels(edge);
    let white = [255; 3];
    for (index, pixel) in image.pixels().iter_mut().enumerate() {
        let x = (index % w.max(1) as usize) as f32 + 0.5;
        let y = (index / w.max(1) as usize) as f32 + 0.5;
        let d = glass::distance([x, y], bounds, radius);
        let inside = (0.5 - d).clamp(0.0, 1.0);
        if inside == 0.0 {
            continue;
        }
        let depth = y / h.max(1) as f32;
        let line = (width + 0.5 + d).clamp(0.0, 1.0);
        let mut color = base;
        let mut alpha = opacity;
        if lit {
            let shine = (line * 0.16 + glass::shine([x, y], bounds, radius) * 1.5).min(0.85);
            color = glass::mix(color, white, shine);
            alpha += (1.0 - alpha) * shine;
        } else if specular {
            if !palette.high {
                // A soft sheen on the upper half and a bright top and bottom edge.
                color = glass::mix(color, white, 0.16 * (1.0 - depth * 2.0).max(0.0));
                let shine = line * (0.95 * (1.0 - depth).powi(2) + 0.55 * depth.powi(2) + 0.08);
                color = glass::mix(color, white, shine.min(1.0));
                alpha += (1.0 - alpha) * shine.min(1.0);
            }
        } else {
            color = glass::mix(color, outline, line);
            alpha += (1.0 - alpha) * line;
        }
        let alpha = inside * alpha;
        let [red, green, blue] = color.map(|channel| (f32::from(channel) * alpha).round() as u32);
        *pixel = (((alpha * 255.0).round() as u32) << 24) | (red << 16) | (green << 8) | blue;
    }
    unsafe {
        let _ = AlphaBlend(
            dc,
            r.left,
            r.top,
            w,
            h,
            image.dc,
            0,
            0,
            w,
            h,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            },
        );
    }
}

/// The frame drawn around a borderless edit control. It stays opaque because
/// the edit control inside it cannot be translucent.
pub fn field(dc: HDC, r: RECT, edit: HWND, palette: &Palette, scale: f32) {
    let focused = unsafe { GetFocus() } == edit;
    shape(
        dc,
        r,
        (22.0 * scale).round() as i32,
        palette.control,
        if focused {
            palette.accent
        } else {
            palette.edge
        },
        if focused {
            (2.0 * scale).round() as i32
        } else {
            1
        },
        1.0,
    );
}

/// Applies a rounded `HRGN` fallback for Windows 10 where `DWMWA_WINDOW_CORNER_PREFERENCE`
/// is unavailable. Caller should only invoke this when the DWM attribute fails.
pub fn apply_round_region(hwnd: HWND, diameter: i32) {
    unsafe {
        let mut rect = RECT::default();
        if windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return;
        }
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
        if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

/// Rounds a top-level popup and replaces the square system border.
/// On Windows 10 (where the DWM corner and border attributes are unsupported),
/// falls back to a rounded window region.
pub fn round_window(hwnd: HWND, palette: &Palette) {
    unsafe {
        let corners = DWMWCP_ROUND;
        let rounded = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corners as *const windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE).cast(),
            std::mem::size_of_val(&corners) as u32,
        )
        .is_ok();
        if rounded {
            let border = palette.edge;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&border as *const COLORREF).cast(),
                std::mem::size_of_val(&border) as u32,
            );
        } else {
            apply_round_region(hwnd, 16);
        }
    }
}

/// Fills a whole window with the shared frosted gradient.
pub fn backdrop(dc: HDC, r: RECT, palette: &Palette) {
    const STRIPS: i32 = 64;
    let width = r.right - r.left;
    for strip in 0..STRIPS {
        let color = if palette.high {
            palette.background
        } else {
            let [red, green, blue] = frost(None, strip as f32 / (STRIPS - 1) as f32, 0.5);
            rgb(red.into(), green.into(), blue.into())
        };
        let part = RECT {
            left: r.left + width * strip / STRIPS,
            right: r.left + width * (strip + 1) / STRIPS,
            ..r
        };
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(dc, &part, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

/// The desktop behind `area` rendered as liquid glass, one pixel per device
/// pixel. Call before the window covers the area.
pub fn glass_image(area: RECT, monitor: RECT, scale: f32, radius: f32) -> Option<Dib> {
    let mut sampler = Sampler::new();
    if !sampler.update_region(area, None, monitor, scale) {
        return None;
    }
    let frame = sampler.frosted(scale)?;
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let mut image = Dib::new(width, height).ok()?;
    glass::render_liquid(image.pixels(), width, height, &frame, scale, radius);
    Some(image)
}

/// Gives an edit control the app's right-click menu and placeholder, and lets
/// its parent redraw the surrounding field when focus moves. The placeholder is
/// painted here because the system cue banner needs common controls 6.
pub fn style_edit(edit: HWND, placeholder: PCWSTR) {
    unsafe {
        let _ = SetWindowSubclass(edit, Some(edit_proc), 2, placeholder.0 as usize);
    }
}

fn paint_placeholder(edit: HWND, placeholder: *const u16) {
    unsafe {
        if placeholder.is_null() || GetWindowTextLengthW(edit) != 0 {
            return;
        }
        let mut text = PCWSTR(placeholder).as_wide().to_vec();
        let mut bounds = RECT::default();
        let _ = GetClientRect(edit, &mut bounds);
        bounds.left += 2;
        let dc = GetDC(Some(edit));
        let font = SendMessageW(edit, WM_GETFONT, None, None).0;
        let previous = SelectObject(dc, HGDIOBJ(font as *mut _));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, Palette::current().muted);
        draw_text(
            dc,
            &mut text,
            &mut bounds,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(dc, previous);
        ReleaseDC(Some(edit), dc);
    }
}

unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    placeholder: usize,
) -> LRESULT {
    if message == WM_CONTEXTMENU && crate::ui::edit_menu(hwnd, lp) {
        return LRESULT(0);
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wp, lp) };
    // The edit paints typed and erased text directly, outside WM_PAINT too.
    if matches!(
        message,
        WM_PAINT | WM_SETFOCUS | WM_KILLFOCUS | WM_KEYUP | WM_SETTEXT
    ) {
        paint_placeholder(hwnd, placeholder as *const u16);
    }
    if matches!(message, WM_SETFOCUS | WM_KILLFOCUS)
        && let Ok(parent) = unsafe { GetParent(hwnd) }
    {
        unsafe {
            let _ = InvalidateRect(Some(parent), None, false);
        }
    }
    result
}
