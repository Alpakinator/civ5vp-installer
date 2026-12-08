//! The window opens whole on the desktop: inside the work area with its frame, never under the
//! taskbar - on the screens Windows players have.

use civ5vp_installer::cli::{DEFAULT_SIZE, MIN_SIZE};
use civ5vp_installer::window::{Desktop, Opening, opening};
use egui::{Pos2, Rect, Vec2};

/// Windows 11's frame at 100%: 8 points of resize border each side, a 31-point title bar.
const FRAME: Vec2 = Vec2::new(16.0, 39.0);

/// A screen in points with a 48-point taskbar along the bottom.
fn screen(width: f32, height: f32) -> Desktop {
    Desktop {
        work_area: Rect::from_min_max(Pos2::ZERO, Pos2::new(width, height - 48.0)),
        frame: FRAME,
    }
}

fn outer(opened: Opening) -> Rect {
    Rect::from_min_size(opened.position.expect("Windows places the window"), opened.size + FRAME)
}

#[test]
fn every_common_screen_holds_the_whole_window() {
    // 1080p at 100% (and 4K at 200%), 125%, 150% and 175%; 1440p at 100% and 150%; a 768-pixel
    // laptop.
    for (width, height) in [
        (1920.0, 1080.0),
        (1536.0, 864.0),
        (1280.0, 720.0),
        (1097.0, 617.0),
        (2560.0, 1440.0),
        (1707.0, 960.0),
        (1366.0, 768.0),
    ] {
        let desktop = screen(width, height);
        let opened = opening(Some(desktop));
        assert!(
            desktop.work_area.contains_rect(outer(opened)),
            "{width}x{height}: {:?} is not within {:?}",
            outer(opened),
            desktop.work_area,
        );
        assert!(opened.min_size.x <= opened.size.x && opened.min_size.y <= opened.size.y);
    }
}

#[test]
fn a_tall_screen_gets_the_default_size_centred() {
    let desktop = screen(2560.0, 1440.0);
    let opened = opening(Some(desktop));
    assert_eq!(opened.size, Vec2::from(DEFAULT_SIZE));
    assert_eq!(opened.min_size, Vec2::from(MIN_SIZE));
    let window = outer(opened);
    assert!((window.center() - desktop.work_area.center()).length() <= 1.0);
}

#[test]
fn a_short_screen_gets_a_shorter_window_from_the_top() {
    // 1080p at 125%: 816 points above the taskbar, 777 of them inside the frame.
    let opened = opening(Some(screen(1536.0, 864.0)));
    assert_eq!(opened.size, Vec2::new(900.0, 777.0));
    assert_eq!(opened.position.map(|corner| corner.y), Some(0.0));
}

#[test]
fn a_taskbar_on_the_left_or_top_moves_the_window_off_it() {
    let desktop = Desktop {
        work_area: Rect::from_min_max(Pos2::new(48.0, 40.0), Pos2::new(1366.0, 768.0)),
        frame: FRAME,
    };
    let window = outer(opening(Some(desktop)));
    assert!(desktop.work_area.contains_rect(window), "{window:?}");
}

#[test]
fn a_screen_smaller_than_the_minimum_still_holds_the_whole_window() {
    let desktop = screen(800.0, 600.0);
    let opened = opening(Some(desktop));
    assert!(desktop.work_area.contains_rect(outer(opened)));
    assert_eq!(opened.min_size, opened.size);
}

#[test]
fn elsewhere_the_window_manager_places_it() {
    assert_eq!(
        opening(None),
        Opening { position: None, size: Vec2::from(DEFAULT_SIZE), min_size: Vec2::from(MIN_SIZE) }
    );
}

/// What Windows answers here - under wine on the developer's machine, on Windows in the release
/// workflow: a desktop with room, a frame with a title bar, and a window opening whole on it.
#[cfg(windows)]
#[test]
fn windows_tells_the_desktop() {
    let desktop = civ5vp_installer::window::desktop().expect("Windows tells its work area");
    assert!(desktop.work_area.width() > 0.0 && desktop.work_area.height() > 0.0);
    assert!(desktop.frame.y > desktop.frame.x && desktop.frame.y >= 20.0, "{:?}", desktop.frame);
    let opened = opening(Some(desktop));
    let window =
        Rect::from_min_size(opened.position.expect("placed"), opened.size + desktop.frame);
    assert!(desktop.work_area.contains_rect(window), "{window:?} in {desktop:?}");
    println!("{desktop:?} -> {opened:?}");
}
