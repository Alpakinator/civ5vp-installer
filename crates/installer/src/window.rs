//! Where the window opens and how large: whole on the desktop, never under the taskbar or past
//! the screen's edge (owner, 2026-12-08: "a window should never ever extend away from the
//! desktop"). On Windows the launcher places itself - eframe only cuts the window to the whole
//! screen, so 990 points opened under the taskbar of a 1080p screen at 125% or 150%, with the
//! bottom edge out of reach. Elsewhere the window manager places windows (Wayland lets no
//! program do it), and the size and minimum are the defaults.

use egui::{Pos2, Rect, Vec2};

use crate::cli::{DEFAULT_SIZE, MIN_SIZE};

/// The room the window has, in points: the desktop without the taskbar, and how much the title
/// bar and borders add to the window's inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Desktop {
    pub work_area: Rect,
    pub frame: Vec2,
}

/// How the window opens, in points. `size` and `min_size` are its inside; `position` is the
/// top-left corner of its frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    pub position: Option<Pos2>,
    pub size: Vec2,
    pub min_size: Vec2,
}

/// The default size, cut to the desktop with its frame, and centred on it. The minimum is cut
/// the same way, so even a screen smaller than it gets a whole window.
pub fn opening(desktop: Option<Desktop>) -> Opening {
    let default = Vec2::from(DEFAULT_SIZE);
    let min = Vec2::from(MIN_SIZE);
    let Some(desktop) = desktop else {
        return Opening { position: None, size: default, min_size: min };
    };
    let room = (desktop.work_area.size() - desktop.frame).max(Vec2::ZERO).floor();
    let size = default.min(room);
    let outer = size + desktop.frame;
    let margin = ((desktop.work_area.size() - outer) / 2.0).max(Vec2::ZERO);
    Opening {
        position: Some((desktop.work_area.min + margin).floor()),
        size,
        min_size: min.min(room),
    }
}

/// The primary screen's desktop above the taskbar, from Windows. Asked before the window
/// exists, so it is the screen the window opens on; Windows answers in the program's DPI
/// context, and dividing by that context's DPI turns either answer into points. The platform
/// adapter (rule 4).
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "rule 18: the platform adapter for Windows' work area and window frame, C functions"
)]
pub fn desktop() -> Option<Desktop> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETWORKAREA, SystemParametersInfoW, WS_OVERLAPPEDWINDOW,
    };

    let mut work = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: SPI_GETWORKAREA writes one RECT to the pointer, which points at one.
    let found = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0) };
    // SAFETY: no arguments; it reads the calling thread's DPI context.
    let dpi = unsafe { GetDpiForSystem() };
    if found == 0 || dpi == 0 || work.right <= work.left || work.bottom <= work.top {
        return None;
    }
    // The frame of a window with a title bar and resizable borders - winit's - round an empty
    // inside.
    let mut frame = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: it adjusts the one RECT the pointer points at.
    if unsafe { AdjustWindowRectExForDpi(&raw mut frame, WS_OVERLAPPEDWINDOW, 0, 0, dpi) } == 0 {
        return None;
    }
    let points = 96.0 / dpi as f32;
    let rect = |r: RECT| {
        Rect::from_min_max(
            Pos2::new(r.left as f32, r.top as f32) * points,
            Pos2::new(r.right as f32, r.bottom as f32) * points,
        )
    };
    Some(Desktop { work_area: rect(work), frame: rect(frame).size().ceil() })
}

/// Off Windows the window manager places the window.
#[cfg(not(windows))]
pub fn desktop() -> Option<Desktop> {
    None
}
