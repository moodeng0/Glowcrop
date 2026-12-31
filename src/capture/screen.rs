//! Takes a picture of everything on your screens, and finds out where the windows are.

use crate::ui::paint::{Color, Pixels, Rect, rect};
use std::hash::{BuildHasher, Hasher, RandomState};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::{Dwm::*, Gdi::*},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{BOOL, Error, Result},
};

pub struct Monitor {
    pub area: Rect,
    pub scale: f32,
}

/// The screens at one moment. All places in here are in real pixels, counted from the top left of the picture.
pub struct Shot {
    pub pixels: Pixels,
    /// Where the picture starts on the desktop. A screen on the left can make this less than zero.
    pub start: (i32, i32),
    pub monitors: Vec<Monitor>,
    /// Which one the mouse was on
    pub current: usize,
    /// Where the windows are, with the one in front first
    pub windows: Vec<Rect>,
    /// Makes hidden parts impossible to calculate back
    secret: u64,
}

/// The graphics card can't handle pictures that are wider or taller than this.
const MOST: i32 = 16384;

impl Shot {
    pub fn take(with_pointer: bool) -> Result<Self> {
        unsafe {
            let measure = |what| GetSystemMetrics(what);
            let mut all = (measure(SM_XVIRTUALSCREEN), measure(SM_YVIRTUALSCREEN), measure(SM_CXVIRTUALSCREEN), measure(SM_CYVIRTUALSCREEN));
            let mut mouse = POINT::default();
            let _ = GetCursorPos(&mut mouse);
            if all.2 > MOST || all.3 > MOST {
                // Only the screen with the mouse, then.
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                GetMonitorInfoW(MonitorFromPoint(mouse, MONITOR_DEFAULTTOPRIMARY), &mut info).ok()?;
                let r = info.rcMonitor;
                all = (r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
            let (left, top, width, height) = all;
            let pixels = copy_desktop(left, top, width, height, with_pointer)?;
            let whole = rect(0.0, 0.0, width as f32, height as f32);
            let mut monitors = monitors(left, top);
            monitors.retain(|m| m.area.overlap(&whole).w > 0.0 && m.area.overlap(&whole).h > 0.0);
            if monitors.is_empty() {
                monitors.push(Monitor { area: whole, scale: 1.0 });
            }
            let at = ((mouse.x - left) as f32, (mouse.y - top) as f32);
            let current = monitors.iter().position(|m| m.area.has(at)).unwrap_or(0);
            Ok(Self { pixels, start: (left, top), monitors, current, windows: windows(left, top, &whole), secret: RandomState::new().build_hasher().finish() })
        }
    }

    /// Something else instead of the real screen, for tests and videos.
    #[cfg(any(test, feature = "film"))]
    pub fn pretend(pixels: Pixels, scale: f32, windows: Vec<Rect>) -> Self {
        let area = rect(0.0, 0.0, pixels.width as f32, pixels.height as f32);
        Self { pixels, start: (0, 0), monitors: vec![Monitor { area, scale }], current: 0, windows, secret: 7 }
    }

    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.pixels.width as f32, self.pixels.height as f32)
    }

    pub fn monitor_at(&self, at: (f32, f32)) -> &Monitor {
        self.monitors.iter().find(|m| m.area.has(at)).unwrap_or(&self.monitors[self.current])
    }

    /// The window at a place, or the whole screen if it's only the desktop there.
    pub fn window_at(&self, at: (f32, f32)) -> Rect {
        self.windows.iter().copied().find(|w| w.has(at)).unwrap_or(self.monitor_at(at).area)
    }

    pub fn color_at(&self, (x, y): (f32, f32)) -> Color {
        let (x, y) = (x.clamp(0.0, self.area().w - 1.0) as usize, y.clamp(0.0, self.area().h - 1.0) as usize);
        let at = (y * self.pixels.width as usize + x) * 4;
        let dot = &self.pixels.bytes[at..at + 4];
        Color { r: dot[2], g: dot[1], b: dot[0], a: 1.0 }
    }

    /// Only a part of it.
    pub fn cut(&self, area: Rect) -> Pixels {
        let area = area.overlap(&self.area());
        let (x, y, w, h) = (area.x as usize, area.y as usize, area.w as usize, area.h as usize);
        let wide = self.pixels.width as usize;
        let mut bytes = Vec::with_capacity(w * h * 4);
        (y..y + h).for_each(|row| bytes.extend_from_slice(&self.pixels.bytes[(row * wide + x) * 4..(row * wide + x + w) * 4]));
        Pixels { width: w as u32, height: h as u32, bytes }
    }

    /// Big flat squares instead of what's there. Each one gets the average color of a bigger part around it plus
    /// a bit of chance, so there's nothing left of the words to work out. `area` is in squares.
    pub fn squares(&self, left: i32, top: i32, columns: u32, rows: u32, side: i32) -> Pixels {
        let (wide, tall) = (self.pixels.width as i32, self.pixels.height as i32);
        let mut bytes = Vec::with_capacity((columns * rows * 4) as usize);
        for row in top..top + rows as i32 {
            for column in left..left + columns as i32 {
                let limit = |at: i32, most: i32| at.clamp(0, most);
                let (x1, x2) = (limit(column * side - side / 2, wide - 1), limit((column + 1) * side + side / 2, wide));
                let (y1, y2) = (limit(row * side - side / 2, tall - 1), limit((row + 1) * side + side / 2, tall));
                let mut sum = [0u64; 3];
                let mut count = 0;
                // Every second pixel is enough for an average.
                for y in (y1..y2).step_by(2) {
                    for x in (x1..x2).step_by(2) {
                        let at = ((y * wide + x) * 4) as usize;
                        (0..3).for_each(|i| sum[i] += self.pixels.bytes[at + i] as u64);
                        count += 1;
                    }
                }
                let mut chance = self.secret ^ (row as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ (column as u64).wrapping_mul(0xC2B2AE3D27D4EB4F);
                chance = (chance ^ chance >> 31).wrapping_mul(0xBF58476D1CE4E5B9);
                chance ^= chance >> 29;
                let shift = (chance % 25) as i64 - 12;
                bytes.extend(sum.map(|s| ((s / count.max(1)) as i64 + shift).clamp(0, 255) as u8));
                bytes.push(255);
            }
        }
        Pixels { width: columns, height: rows, bytes }
    }
}

fn copy_desktop(left: i32, top: i32, width: i32, height: i32, with_pointer: bool) -> Result<Pixels> {
    unsafe {
        let screen = GetDC(None);
        let page = CreateCompatibleDC(Some(screen));
        let about = BITMAPINFO {
            // A height below zero means the first row is at the top.
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut place = std::ptr::null_mut();
        let copied = CreateDIBSection(Some(screen), &about, DIB_RGB_COLORS, &mut place, None, 0).and_then(|sheet| {
            let before = SelectObject(page, sheet.into());
            let done = BitBlt(page, 0, 0, width, height, Some(screen), left, top, SRCCOPY | CAPTUREBLT);
            if with_pointer {
                draw_pointer(page, left, top);
            }
            let _ = GdiFlush();
            let result = done.and_then(|_| if place.is_null() { Err(Error::from_thread()) } else { Ok(()) }).map(|_| {
                let mut bytes = std::slice::from_raw_parts(place as *const u8, (width * height * 4) as usize).to_vec();
                bytes.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
                Pixels { width: width as u32, height: height as u32, bytes }
            });
            SelectObject(page, before);
            let _ = DeleteObject(sheet.into());
            result
        });
        let _ = DeleteDC(page);
        ReleaseDC(None, screen);
        copied
    }
}

fn draw_pointer(page: HDC, left: i32, top: i32) {
    unsafe {
        let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        if GetCursorInfo(&mut info).is_err() || info.flags != CURSOR_SHOWING {
            return;
        }
        let mut shape = ICONINFO::default();
        if GetIconInfo(HICON(info.hCursor.0), &mut shape).is_ok() {
            let (x, y) = (info.ptScreenPos.x - left - shape.xHotspot as i32, info.ptScreenPos.y - top - shape.yHotspot as i32);
            let _ = DrawIconEx(page, x, y, HICON(info.hCursor.0), 0, 0, 0, None, DI_NORMAL);
            for part in [shape.hbmMask, shape.hbmColor] {
                let _ = DeleteObject(part.into());
            }
        }
    }
}

fn from_native(r: RECT, left: i32, top: i32) -> Rect {
    rect((r.left - left) as f32, (r.top - top) as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

fn monitors(left: i32, top: i32) -> Vec<Monitor> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, area: *mut RECT, list: LPARAM) -> BOOL {
        unsafe {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            (*(list.0 as *mut Vec<(RECT, f32)>)).push((*area, x as f32 / 96.0));
        }
        true.into()
    }
    let mut list: Vec<(RECT, f32)> = Vec::new();
    unsafe { _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut list as *mut _ as isize)) };
    list.into_iter().map(|(area, scale)| Monitor { area: from_native(area, left, top), scale }).collect()
}

fn windows(left: i32, top: i32, whole: &Rect) -> Vec<Rect> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        if let Some(area) = visible_area(window) {
            unsafe { (*(list.0 as *mut Vec<RECT>)).push(area) };
        }
        true.into()
    }
    let mut list: Vec<RECT> = Vec::new();
    unsafe { _ = EnumWindows(Some(add), LPARAM(&mut list as *mut _ as isize)) };
    list.into_iter().map(|area| from_native(area, left, top).overlap(whole)).filter(|area| area.w >= 12.0 && area.h >= 12.0).collect()
}

/// Where a window is, without its shadow. Nothing if you can't see it, or if it's the desktop.
fn visible_area(window: HWND) -> Option<RECT> {
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        // Some programs cover the screen with a see-through window that lets every click through.
        if GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 {
            return None;
        }
        let mut hidden = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, &mut hidden as *mut _ as _, 4);
        let mut name = [0u16; 64];
        let length = GetClassNameW(window, &mut name) as usize;
        let is_desktop = matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW");
        if hidden != 0 || is_desktop {
            return None;
        }
        let mut area = RECT::default();
        DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut area as *mut _ as _, size_of::<RECT>() as u32).or_else(|_| GetWindowRect(window, &mut area)).ok()?;
        Some(area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes(width: u32, height: u32) -> Shot {
        let bytes = (0..width * height).flat_map(|i| if i % width / 4 % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        Shot::pretend(Pixels { width, height, bytes }, 1.0, vec![rect(2.0, 2.0, 5.0, 5.0)])
    }

    #[test]
    fn cuts_out_exactly_what_was_asked() {
        let shot = stripes(20, 10);
        let part = shot.cut(rect(3.0, 2.0, 2.0, 3.0));
        assert_eq!((part.width, part.height, part.bytes.len()), (2, 3, 24));
        assert_eq!(part.bytes[..8], [0, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(shot.cut(rect(15.0, 5.0, 100.0, 100.0)).width, 5);
    }

    #[test]
    fn finds_the_window_or_else_the_screen() {
        let shot = stripes(20, 10);
        assert_eq!(shot.window_at((3.0, 3.0)), rect(2.0, 2.0, 5.0, 5.0));
        assert_eq!(shot.window_at((15.0, 3.0)), shot.area());
    }

    #[test]
    fn hidden_parts_dont_show_what_was_there() {
        let squares = stripes(200, 100).squares(0, 0, 13, 7, 16);
        assert_eq!(squares.bytes.len(), 13 * 7 * 4);
        // Black and white stripes all end up around the same gray.
        assert!(squares.bytes.chunks(4).all(|dot| (90..165).contains(&dot[0])), "{:?}", &squares.bytes[..40]);
    }

    #[test]
    fn takes_a_real_picture() {
        let shot = Shot::take(true).unwrap();
        assert_eq!(shot.pixels.bytes.len(), (shot.pixels.width * shot.pixels.height * 4) as usize);
        assert!(!shot.monitors.is_empty() && shot.monitors.iter().all(|m| m.scale >= 1.0));
        assert!(shot.windows.iter().all(|w| w.overlap(&shot.area()) == *w));
    }
}
