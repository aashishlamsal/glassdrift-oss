use crate::{
    apps::OpenWindow,
    dock::{Item, Layout},
    wide,
};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

pub const ACTIVATE: u32 = WM_APP + 30;
pub const LEAVE: u32 = WM_APP + 31;

thread_local! {
    static TARGETS: RefCell<HashMap<isize, Vec<(isize, RECT)>>> = RefCell::new(HashMap::new());
}

pub struct Preview {
    hwnd: HWND,
    thumbnails: Vec<isize>,
}

impl Preview {
    pub fn new(instance: HINSTANCE, dock: HWND) -> Result<Self> {
        unsafe {
            let class = w!("GlassDriftWindowPreview");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(preview_proc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(dock),
                None,
                Some(instance),
                None,
            )?;
            let preference = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&preference as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                4,
            );
            Ok(Self {
                hwnd,
                thumbnails: Vec::new(),
            })
        }
    }

    pub fn show(
        &mut self,
        app_name: &str,
        windows: &[&OpenWindow],
        layout: Layout,
        item: Item,
        work: RECT,
    ) {
        self.hide();
        let count = windows.len().min(9);
        if count == 0 {
            return;
        }
        let scale = layout.scale;
        let px = |value: f32| (value * scale).round() as i32;
        let columns = count.min(3);
        let rows = count.div_ceil(columns);
        let gap = px(8.0);
        let padding = px(9.0);
        let tile_width = if count == 1 { px(232.0) } else { px(210.0) };
        let tile_height = if count == 1 { px(135.0) } else { px(112.0) };
        let outer_width = (padding * 2 + columns as i32 * tile_width + (columns as i32 - 1) * gap)
            .min(work.right - work.left);
        let outer_height =
            padding + px(28.0) + rows as i32 * tile_height + (rows as i32 - 1) * gap + padding;
        let mut registered = Vec::new();
        let mut targets = Vec::new();
        unsafe {
            for (index, window) in windows.iter().take(count).enumerate() {
                let source = HWND(window.handle as *mut _);
                let mut pid = 0;
                GetWindowThreadProcessId(source, Some(&mut pid));
                if pid != window.pid || !IsWindowVisible(source).as_bool() {
                    continue;
                }
                let Ok(thumbnail) = DwmRegisterThumbnail(self.hwnd, source) else {
                    continue;
                };
                let Ok(size) = DwmQueryThumbnailSourceSize(thumbnail) else {
                    let _ = DwmUnregisterThumbnail(thumbnail);
                    continue;
                };
                if size.cx <= 0 || size.cy <= 0 {
                    let _ = DwmUnregisterThumbnail(thumbnail);
                    continue;
                }
                let col = index % columns;
                let row = index / columns;
                let left = padding + col as i32 * (tile_width + gap);
                let top = padding + px(28.0) + row as i32 * (tile_height + gap);
                let max_thumb_height = tile_height - px(16.0);
                let ratio = (tile_width as f32 / size.cx as f32)
                    .min(max_thumb_height as f32 / size.cy as f32);
                let width = (size.cx as f32 * ratio).round() as i32;
                let height = (size.cy as f32 * ratio).round() as i32;
                let thumbnail_rect = RECT {
                    left: left + (tile_width - width) / 2,
                    top: top + (max_thumb_height - height) / 2,
                    right: left + (tile_width + width) / 2,
                    bottom: top + (max_thumb_height + height) / 2,
                };
                if DwmUpdateThumbnailProperties(
                    thumbnail,
                    &DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                        rcDestination: thumbnail_rect,
                        opacity: 255,
                        fVisible: true.into(),
                        ..Default::default()
                    },
                )
                .is_err()
                {
                    let _ = DwmUnregisterThumbnail(thumbnail);
                    continue;
                }
                registered.push(thumbnail);
                targets.push((
                    window.handle,
                    RECT {
                        left,
                        top,
                        right: left + tile_width,
                        bottom: top + tile_height,
                    },
                ));
            }
            if registered.is_empty() {
                return;
            }
            self.thumbnails = registered;
            let title = wide(&format!("{app_name}  ·  {count} windows"));
            let _ = SetWindowTextW(self.hwnd, PCWSTR(title.as_ptr()));
            let x = (layout.origin.x + (layout.center(item) * scale).round() as i32
                - outer_width / 2)
                .clamp(work.left, (work.right - outer_width).max(work.left));
            let y = (layout.origin.y - outer_height - px(8.0)).max(work.top);
            TARGETS.with(|map| {
                map.borrow_mut().insert(
                    self.hwnd.0 as isize,
                    targets
                        .into_iter()
                        .map(|(handle, mut rect)| {
                            rect.left += x;
                            rect.right += x;
                            rect.top += y;
                            rect.bottom += y;
                            (handle, rect)
                        })
                        .collect(),
                );
            });
            if SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                outer_width,
                outer_height,
                SWP_NOACTIVATE,
            )
            .is_err()
            {
                self.hide();
                return;
            }
            let preference = DWMWCP_ROUND;
            if DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&preference as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                4,
            )
            .is_err()
            {
                crate::theme::apply_round_region(self.hwnd, px(16.0));
            }
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn hide(&mut self) {
        TARGETS.with(|map| {
            map.borrow_mut().remove(&(self.hwnd.0 as isize));
        });
        unsafe {
            for thumbnail in self.thumbnails.drain(..) {
                let _ = DwmUnregisterThumbnail(thumbnail);
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn contains(&self, point: windows::Win32::Foundation::POINT) -> bool {
        unsafe {
            let mut bounds = RECT::default();
            IsWindowVisible(self.hwnd).as_bool()
                && GetWindowRect(self.hwnd, &mut bounds).is_ok()
                && point.x >= bounds.left
                && point.x < bounds.right
                && point.y >= bounds.top
                && point.y < bounds.bottom
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.hide();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn preview_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => unsafe {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            LRESULT(0)
        },
        WM_MOUSELEAVE => unsafe {
            if let Ok(parent) = GetParent(hwnd) {
                let _ = PostMessageW(Some(parent), LEAVE, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        },
        WM_LBUTTONUP => unsafe {
            let mut pointer = windows::Win32::Foundation::POINT {
                x: lparam.0 as u16 as i16 as i32,
                y: (lparam.0 >> 16) as u16 as i16 as i32,
            };
            let _ = ClientToScreen(hwnd, &mut pointer);
            let target = TARGETS.with(|map| {
                map.borrow()
                    .get(&(hwnd.0 as isize))?
                    .iter()
                    .find(|(_, rect)| {
                        pointer.x >= rect.left
                            && pointer.x < rect.right
                            && pointer.y >= rect.top
                            && pointer.y < rect.bottom
                    })
                    .map(|(handle, _)| *handle)
            });
            if let Some(handle) = target
                && let Ok(parent) = GetParent(hwnd)
            {
                let _ = PostMessageW(Some(parent), ACTIVATE, WPARAM(handle as usize), LPARAM(0));
            }
            LRESULT(0)
        },
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => unsafe {
            let mut paint = PAINTSTRUCT::default();
            let mut bounds = RECT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let _ = GetClientRect(hwnd, &mut bounds);
            let palette = crate::theme::Palette::current();
            let background = CreateSolidBrush(palette.background);
            FillRect(dc, &bounds, background);
            let _ = DeleteObject(background.into());
            let mut title = [0; 512];
            let copied = GetWindowTextW(hwnd, &mut title).max(0) as usize;
            if copied > 0 {
                let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as i32;
                let font = crate::theme::font(-(crate::theme::CAPTION * dpi / 96), 600);
                let previous = SelectObject(dc, font.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, palette.ink);
                let mut label = RECT {
                    left: 10,
                    top: 1,
                    right: bounds.right - 10,
                    bottom: 30,
                };
                crate::theme::draw_text(
                    dc,
                    &mut title[..copied],
                    &mut label,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                SelectObject(dc, previous);
                let _ = DeleteObject(font.into());
            }
            let _ = EndPaint(hwnd, &paint);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
