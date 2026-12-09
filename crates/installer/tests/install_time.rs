//! How long an install takes, step by step: a real install through the wiring the shipped
//! binary uses, into throwaway folders, with the time each step of the run took - the time
//! between one line of the Details and the next.
//!
//! `#[ignore]`d measurements, not tests. They fetch from GitHub.
//!
//! ```bash
//! # A first install on a new machine, and the same install again over it:
//! cargo test --release -p civ5vp-installer --test install_time first_install -- --ignored --nocapture
//! # The same with the 64-bit patch, compiled (CIV5VP_GAME_ROOT: a Civilization V folder,
//! # read for its DirectX 11 EXE):
//! CIV5VP_GAME_ROOT="/path/to/Sid Meier's Civilization V" \
//!   cargo test --release -p civ5vp-installer --test install_time sixty_four_bit -- --ignored --nocapture
//! ```
//!
//! `CIV5VP_TIMING_KEEP=1` keeps the App Data Store of the run before, so the first install
//! is measured warm too.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Flavor, FortyThreeCivs, GameFolders,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, Patch64Choice,
    ProgressReporter,
};
use civ5vp_installer::wiring;

fn root(name: &str) -> PathBuf {
    std::env::var_os("CIV5VP_TEST_ROOT")
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from)
        .join(name)
}

fn game_folders(game: &Path) -> GameFolders {
    let folders = GameFolders {
        mods: game.join("Documents/MODS"),
        dlc: game.join("Game/Assets/DLC"),
        text: game.join("Documents/Text"),
        game_root: game.join("Game"),
    };
    for dir in [&folders.mods, &folders.dlc, &folders.text] {
        fs::create_dir_all(dir).unwrap();
    }
    folders
}

/// Run `work` with a reporter, and print what it reported with the time each step took: the
/// time until the next line. Then the steps that took longest.
fn timed<T>(title: &str, work: impl FnOnce(&ProgressReporter) -> T) -> T {
    let (sender, receiver) = mpsc::channel::<civ5vp_core::ProgressEvent>();
    let started = Instant::now();
    let collector = std::thread::spawn(move || {
        let mut lines: Vec<(Duration, String)> = Vec::new();
        for event in receiver {
            lines.push((started.elapsed(), format!("[{:?}] {}", event.stage, event.message)));
        }
        lines
    });
    let progress = ProgressReporter::to_channel(sender);
    let result = work(&progress);
    drop(progress);
    let total = started.elapsed();
    let lines = collector.join().unwrap();
    println!("\n==== {title}: {total:.1?} ====");
    let mut steps: Vec<(Duration, &str)> = Vec::new();
    for (at, (when, line)) in lines.iter().enumerate() {
        let until = lines.get(at + 1).map_or(total, |(next, _)| *next);
        let took = until.saturating_sub(*when);
        println!("{:>8.1?} +{:>7.1?}  {}", when, took, line.chars().take(150).collect::<String>());
        steps.push((took, line));
    }
    steps.sort_by_key(|step| std::cmp::Reverse(step.0));
    println!("---- the longest steps of {title} ----");
    for (took, line) in steps.iter().take(10) {
        println!("{:>8.1?}  {}", took, line.chars().take(150).collect::<String>());
    }
    result
}

fn install(core: &Core, configuration: &InstallConfiguration, folders: &GameFolders, title: &str) {
    timed(title, |progress| {
        let plan = core
            .plan(configuration, folders)
            .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()));
        core.execute(&plan, progress)
            .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()));
    });
}

fn newest(core: &Core) -> InstallConfiguration {
    let version = timed("the list of versions", |progress| {
        core.available_versions(progress)
            .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()))
            .newest_release()
            .expect("upstream always has releases")
    });
    InstallConfiguration {
        source: InstallationSource::UpstreamCache { version },
        flavor: Flavor::suggested(),
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: Patch64Choice::ThirtyTwoBit,
    }
}

fn fresh(name: &str) -> (PathBuf, GameFolders) {
    let base = root(name);
    let store = base.join("store");
    if std::env::var_os("CIV5VP_TIMING_KEEP").is_none() {
        let _ = fs::remove_dir_all(&store);
    }
    let _ = fs::remove_dir_all(base.join("game"));
    fs::create_dir_all(&store).unwrap();
    (store, game_folders(&base.join("game")))
}

/// What a player's first install is - the newest Release as it is suggested, through the
/// Mods menu, 32-bit - and the same install again over it.
#[test]
#[ignore = "a measurement: fetches the newest Release from GitHub"]
fn how_long_a_first_install_takes_and_the_same_again() {
    let (store, folders) = fresh("install-time");
    let core = wiring::core_at(&store);
    let configuration = newest(&core);
    install(&core, &configuration, &folders, "the first install");
    install(&core, &configuration, &folders, "the same install again");
}

/// The newest Release with the 64-bit patch, its DLL compiled here.
#[test]
#[ignore = "a measurement: fetches Vox Populi, the 64-bit patch and its build tools"]
fn how_long_a_sixty_four_bit_install_takes() {
    let real_game = PathBuf::from(std::env::var_os("CIV5VP_GAME_ROOT").expect("set CIV5VP_GAME_ROOT"));
    let (store, folders) = fresh("install-time-64");
    fs::copy(
        real_game.join("CivilizationV_DX11.exe"),
        folders.game_root.join("CivilizationV_DX11.exe"),
    )
    .unwrap();
    let core = wiring::core_at(&store);
    let mut configuration = newest(&core);
    let catalog = timed("the list of the patch's releases", |progress| {
        core.patch64_releases(progress)
            .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()))
    });
    configuration.patch64 = Patch64Choice::newest();
    configuration.patch64 =
        core.settled_patch64(&configuration, civ5vp_core::Patch64Lookup::Ready(&catalog));
    assert!(configuration.patch64.is_sixty_four_bit());
    install(&core, &configuration, &folders, "the first 64-bit install");
    install(&core, &configuration, &folders, "the same 64-bit install again");
}

/// The newest Release with "Compile the DLL myself" and the 64-bit patch: both DLLs compiled
/// here, the build tools of both downloaded first - the longest an install gets.
///
/// ```bash
/// CIV5VP_GAME_ROOT="/path/to/Sid Meier's Civilization V" \
///   cargo test --release -p civ5vp-installer --test install_time compiled -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement: downloads the build tools and compiles both DLLs"]
fn how_long_a_compiled_install_takes() {
    let real_game = PathBuf::from(std::env::var_os("CIV5VP_GAME_ROOT").expect("set CIV5VP_GAME_ROOT"));
    let (store, folders) = fresh("install-time-compiled");
    fs::copy(
        real_game.join("CivilizationV_DX11.exe"),
        folders.game_root.join("CivilizationV_DX11.exe"),
    )
    .unwrap();
    let core = wiring::core_at(&store);
    let mut configuration = newest(&core);
    configuration.dll_source = DllSource::AlwaysCompile;
    let catalog = core
        .patch64_releases(&ProgressReporter::silent())
        .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()));
    configuration.patch64 = Patch64Choice::newest();
    configuration.patch64 =
        core.settled_patch64(&configuration, civ5vp_core::Patch64Lookup::Ready(&catalog));
    assert!(configuration.patch64.is_sixty_four_bit());
    install(&core, &configuration, &folders, "the first compiled install");
    install(&core, &configuration, &folders, "the same compiled install again");
}

/// The newest Release with "Compile the DLL myself", 32-bit: the build tools of the 32-bit DLL
/// downloaded - a part of the Windows SDK's disc image from archive.org, and LLVM - and the
/// DLL of Vox Populi compiled here.
///
/// ```bash
/// cargo test --release -p civ5vp-installer --test install_time thirty_two_bit -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement: downloads the 32-bit build tools and compiles the DLL"]
fn how_long_a_compiled_thirty_two_bit_install_takes() {
    let (store, folders) = fresh("install-time-compiled-32");
    let core = wiring::core_at(&store);
    let mut configuration = newest(&core);
    configuration.dll_source = DllSource::AlwaysCompile;
    install(&core, &configuration, &folders, "the first compiled 32-bit install");
    install(&core, &configuration, &folders, "the same compiled 32-bit install again");
}

/// A modpack install as a player makes it: the configuration their launcher remembers,
/// against copies of their game, Documents and App Data Store (reflinked, so a run costs no
/// disk and touches nothing real). Then the same install again.
///
/// ```bash
/// CIV5VP_TIMING_GAME=<copy of the game> CIV5VP_TIMING_DOCS=<copy of Documents> \
///   CIV5VP_TIMING_STORE=<copy of the App Data Store> \
///   cargo test --release -p civ5vp-installer --test install_time modpack -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement: needs copies of a real game, Documents and App Data Store"]
fn how_long_a_modpack_install_takes() {
    let variable = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")));
    let game = variable("CIV5VP_TIMING_GAME");
    let documents = variable("CIV5VP_TIMING_DOCS");
    let store = variable("CIV5VP_TIMING_STORE");
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: game.join("Assets/DLC"),
        text: documents.join("Text"),
        game_root: game,
    };
    let configuration = civ5vp_core::AppDataStore::at(store.clone())
        .load()
        .unwrap()
        .configuration
        .expect("the store remembers a configuration");
    assert_eq!(configuration.install_mode, InstallMode::Modpack);
    let core = wiring::core_at(&store);
    install(&core, &configuration, &folders, "the modpack install");
    install(&core, &configuration, &folders, "the same modpack install again");
}
