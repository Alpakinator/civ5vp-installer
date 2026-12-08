//! Startup wiring only. Everything else lives in the library half of this crate.

// A window, not a console program, on Windows: a released build opened a console beside the
// window, and on a failed start the console was all a player saw, closing with the program
// (2026-12-02). A failed start is said in a message box instead (`startup_failure.rs`). Debug
// builds keep the console for the developer's own runs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#![deny(
    unsafe_code,
    clippy::undocumented_unsafe_blocks,
    reason = "rule 18: `unsafe` only in a platform adapter, under #[expect(unsafe_code)] and a // SAFETY: comment"
)]

use std::process::ExitCode;
use std::sync::Arc;

use civ5vp_core::{AppDataStore, SearchLocations};
use civ5vp_installer::cli::{self, Command};
use civ5vp_installer::{InstallerApp, screenshot, wiring};

fn main() -> ExitCode {
    civ5vp_installer::startup_failure::catch_panics();
    let command = match cli::parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(problem) => {
            eprintln!("{problem}\n\n{}", cli::USAGE);
            return ExitCode::FAILURE;
        }
    };

    let outcome = match command {
        Command::Help => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Command::Screenshot(options) => screenshot::run(&options),
        Command::RunApp => run_app().inspect_err(|problem| {
            civ5vp_installer::startup_failure::say(problem);
        }),
    };

    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

/// `app` with the Menu Entry attached, where this machine has a menu to add to.
fn with_menu_entry(
    app: InstallerApp,
    menu: Option<(civ5vp_core::MenuPlaces, std::path::PathBuf)>,
) -> InstallerApp {
    match menu {
        Some((places, running)) => app.with_menu_entry(places, running),
        None => app,
    }
}

fn run_app() -> Result<(), String> {
    // The App Data Store is the installer's one directory: the Core works in it, and the
    // Upstream Cache, Toolchain Cache and settings all live inside it. The executable itself
    // stores nothing beside itself.
    let store = AppDataStore::for_this_platform().map_err(|problem| {
        civ5vp_installer::log_detail(&problem.log_detail());
        problem.user_message()
    })?;
    // From here on, everything `log_detail` receives is on disk as well as stderr.
    civ5vp_installer::init_log_file(store.root().join("installer.log"));
    let core = Arc::new(wiring::core(&store));
    let locations = SearchLocations::for_this_platform();
    // The Menu Entry (ADR-0026): where it goes on this machine, and this very file. With the
    // entry in the menu, a newer installer run from anywhere becomes the copy it opens.
    let menu = std::env::current_exe().ok().and_then(|running| {
        let places = civ5vp_core::MenuPlaces::for_this_machine(&store)?;
        if let Some(line) = civ5vp_core::refresh_menu_entry(
            &places,
            &running,
            civ5vp_installer::update::CURRENT_VERSION,
        ) {
            civ5vp_installer::log_detail(&line);
        }
        Some((places, running))
    });
    // The installer's own releases (ADR-0030): asked for a later version off the thread that
    // draws - launch never waits on it - and downloaded only when the player presses Update.
    // What an update left beside this program - the version before, on Windows - goes now.
    if let Ok(running) = std::env::current_exe() {
        civ5vp_installer::update::remove_leftovers(&running);
    }
    let releases: Arc<dyn civ5vp_installer::update::SelfUpdate> =
        Arc::new(civ5vp_installer::update::Published::for_this_run());
    // The system's trash, for a mod the player removes - on Linux. On Windows Remove shows the
    // folder in Explorer instead (ADR-0031).
    #[cfg(unix)]
    let trash: civ5vp_installer::trash::Trash =
        Arc::new(civ5vp_installer::trash::move_to_trash);
    // The window icon, by the two routes desktops actually use. `with_icon` carries the logo
    // on Windows and on X11; Wayland has no protocol for a client to set its own icon, so
    // there the compositor matches `app_id` against an installed desktop entry -
    // `packaging/civ5vp-installer.desktop`, whose file name this must keep matching.
    let mut viewport = egui::ViewportBuilder::default().with_app_id("civ5vp-installer");
    if let Some(icon) = civ5vp_installer::theme::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    // Whole on the desktop, never under the taskbar (`window`).
    let opening = civ5vp_installer::window::opening(civ5vp_installer::window::desktop());
    viewport = viewport
        .with_title("Vox Populi Launcher")
        .with_inner_size(opening.size)
        .with_min_inner_size(opening.min_size);
    if let Some(position) = opening.position {
        viewport = viewport.with_position(position);
    }
    let native_options = civ5vp_installer::native_options(viewport);
    eframe::run_native(
        "civ5vp-installer",
        native_options,
        Box::new(move |_cc| {
            Ok(Box::new(
                with_menu_entry(
                    {
                        let app = InstallerApp::launch(core, store, &locations)
                            .with_self_update(releases)
                            .with_catalogue_feed(std::sync::Arc::new(
                                civ5vp_installer::update::fetch_catalogue,
                            ))
                            .with_game_launcher(civ5vp_installer::app::GameLauncher::real());
                        #[cfg(unix)]
                        let app = app.with_trash(trash);
                        app
                    },
                    menu,
                ),
            ))
        }),
    )
    .map_err(|err| format!("Could not open the installer window: {err}"))
}
