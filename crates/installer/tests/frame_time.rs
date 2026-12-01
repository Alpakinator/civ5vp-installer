//! How long a frame of the page takes on the CPU: laying it out, and turning its shapes into
//! triangles. What the graphics card then does with them is not in here.
//!
//! `#[ignore]`d: a measurement, not a check. Run in release, alone:
//!
//! ```bash
//! [CIV5VP_GAME_ART=<Civ V folder>] \
//!   cargo test --release -p civ5vp-installer --test frame_time -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::time::{Duration, Instant};

use civ5vp_installer::{InstallerApp, Screen};
use egui_kittest::Harness;

const FRAMES: u32 = 300;

fn millis(total: Duration) -> f64 {
    total.as_secs_f64() * 1000.0 / f64::from(FRAMES)
}

#[test]
#[ignore = "a measurement: prints the time a frame takes, screen by screen"]
fn how_long_a_frame_takes() {
    for (screen, height) in [
        (Screen::Ready, 990.0),
        (Screen::Installing, 990.0),
        (Screen::Installed, 990.0),
        (Screen::MoreOptions, 2300.0),
        (Screen::Patch64Options, 2300.0),
    ] {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, height))
            .build_ui_state(
                |ui, app: &mut InstallerApp| app.show(ui),
                InstallerApp::preview(screen),
            );
        // With the game's pictures, as a real window has them: `CIV5VP_GAME_ART=<Civ V folder>`.
        if let Some(game) = std::env::var_os("CIV5VP_GAME_ART") {
            civ5vp_installer::deco::install_art(
                &harness.ctx,
                civ5vp_installer::game_art::GameArt::read(std::path::Path::new(&game)),
            );
        }
        harness.run();
        let (mut layout, mut triangles) = (Duration::ZERO, Duration::ZERO);
        let (mut shapes, mut vertices) = (0, 0);
        for _ in 0..FRAMES {
            let started = Instant::now();
            harness.step();
            layout += started.elapsed();
            let output = harness.output();
            let started = Instant::now();
            let meshes = harness
                .ctx
                .tessellate(output.shapes.clone(), output.pixels_per_point);
            triangles += started.elapsed();
            shapes = output.shapes.len();
            vertices = meshes
                .iter()
                .map(|clipped| match &clipped.primitive {
                    egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
                    egui::epaint::Primitive::Callback(_) => 0,
                })
                .sum();
        }
        println!(
            "{screen:?} at 900x{height}: layout {:.2} ms, triangles {:.2} ms; {shapes} shapes, \
             {vertices} vertices",
            millis(layout),
            millis(triangles),
        );
    }
}

/// The page over this machine's own game for ten seconds, a frame every sixtieth of one: how
/// long the slowest frames take. What is re-read on a timer - the game's process, the MODS
/// folder - shows here as a frame that takes many times the others. The installer's own
/// folder is a temporary one; the game is looked at as an opened installer looks at it.
#[test]
#[ignore = "a measurement over this machine's own game: prints the slowest frames"]
fn how_long_the_slowest_frames_take_over_the_real_game() {
    let store_dir = tempfile::tempdir().unwrap();
    let core = std::sync::Arc::new(civ5vp_installer::wiring::core_at(store_dir.path()));
    let store = civ5vp_core::AppDataStore::at(store_dir.path().to_path_buf());
    let locations = civ5vp_core::SearchLocations::for_this_platform();
    let app = InstallerApp::launch(core, store, &locations).with_notices_settled();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 990.0))
        .build_ui_state(|ui, app: &mut InstallerApp| app.show(ui), app);
    let started = Instant::now();
    harness.step();
    println!("the first frame: {:.1?}", started.elapsed());
    for _ in 0..30 {
        harness.step();
    }

    let mut frames: Vec<Duration> = Vec::new();
    // Frames that ask to be drawn again at once: a page nobody touches should ask for few.
    let mut restless = 0;
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        let started = Instant::now();
        harness.step();
        let took = started.elapsed();
        frames.push(took);
        let again = harness
            .output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay);
        if again == Some(Duration::ZERO) {
            restless += 1;
        }
        std::thread::sleep(Duration::from_millis(16).saturating_sub(took));
    }
    let mut sorted = frames.clone();
    sorted.sort();
    let over = |limit: u64| {
        frames
            .iter()
            .filter(|frame| **frame > Duration::from_millis(limit))
            .count()
    };
    println!(
        "{} frames: median {:.2?}, slowest {:.1?}; {} over 8 ms, {} over 16 ms, {} over 33 ms",
        frames.len(),
        sorted[sorted.len() / 2],
        sorted[sorted.len() - 1],
        over(8),
        over(16),
        over(33),
    );
    let mut slowest: Vec<String> = sorted
        .iter()
        .rev()
        .take(8)
        .map(|frame| format!("{frame:.1?}"))
        .collect();
    slowest.reverse();
    println!("the slowest eight: {}", slowest.join(", "));
    println!("{restless} of them asked to be drawn again at once");
}
