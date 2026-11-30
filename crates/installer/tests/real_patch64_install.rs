//! The real 64-bit patch through the real Core: the newest Vox Populi Release from GitHub, the
//! newest patch for it, into throwaway game folders - never the developer's game (ADR-0022).
//!
//! `#[ignore]`d. The game's DirectX 11 EXE is copied from `CIV5VP_GAME_ROOT` (read only), so the
//! patch's check of the EXE build is the real one. `CIV5VP_UPSTREAM_CACHE`, when set, is copied
//! into the store first (reflinked where the file system can), sparing the ~600 MB fetch.
//!
//! ```bash
//! CIV5VP_GAME_ROOT="/path/to/Sid Meier's Civilization V" \
//! CIV5VP_UPSTREAM_CACHE=~/.local/share/civ5vp-installer/upstream-cache \
//!   cargo test -p civ5vp-installer --test real_patch64_install -- --ignored --nocapture
//! ```

#![allow(
    clippy::disallowed_methods,
    reason = "a test copies a 781 MB checkout with cp --reflink, which costs no disk on btrfs"
)]

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;

use civ5vp_core::{
    BuildConfiguration, DllSource, Flavor, FortyThreeCivs, GameFolders, InstallConfiguration,
    InstallMode, InstallationSource, LuaJitEngine, Patch64Choice, Patch64Status, ProgressReporter,
};
use civ5vp_installer::wiring;

/// Where this file's throwaway stores and game folders go: the build's own temporary folder,
/// or `CIV5VP_TEST_ROOT` when set - for a test built on one system and run on another (a
/// Windows build under Wine), where the folder cargo compiled in is not a path of that system.
fn test_root() -> PathBuf {
    std::env::var_os("CIV5VP_TEST_ROOT")
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from)
}

fn printing_progress() -> (ProgressReporter, std::thread::JoinHandle<()>) {
    let (sender, receiver) = mpsc::channel::<civ5vp_core::ProgressEvent>();
    let printer = std::thread::spawn(move || {
        for event in receiver {
            println!("[{:?}] {}", event.stage, event.message);
        }
    });
    (ProgressReporter::to_channel(sender), printer)
}

#[test]
#[ignore = "fetches Vox Populi and the 64-bit patch from GitHub; needs CIV5VP_GAME_ROOT"]
fn the_newest_release_installs_with_the_64_bit_patch_and_leaves_without_it() {
    let Some(real_game) = std::env::var_os("CIV5VP_GAME_ROOT").map(PathBuf::from) else {
        panic!("set CIV5VP_GAME_ROOT to a Civilization V folder to copy the DX11 EXE from");
    };
    let base = test_root().join("real-patch64");
    let store_root = base.join("store");
    let game = base.join("game");
    let _ = fs::remove_dir_all(&game);
    fs::create_dir_all(&store_root).unwrap();
    if let Some(cache) = std::env::var_os("CIV5VP_UPSTREAM_CACHE")
        && !store_root.join("upstream-cache").exists()
    {
        let copied = std::process::Command::new("cp")
            .args(["-a", "--reflink=auto"])
            .arg(&cache)
            .arg(store_root.join("upstream-cache"))
            .status()
            .unwrap();
        assert!(copied.success());
    }
    let documents = game.join("Documents");
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: game.join("Game/Assets/DLC"),
        text: documents.join("Text"),
        game_root: game.join("Game"),
    };
    for dir in [&folders.mods, &folders.dlc, &folders.text] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::copy(
        real_game.join("CivilizationV_DX11.exe"),
        folders.game_root.join("CivilizationV_DX11.exe"),
    )
    .unwrap();

    let core = wiring::core_at(&store_root);
    let (progress, printer) = printing_progress();
    let newest = core
        .available_versions(&progress)
        .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()))
        .newest_release()
        .expect("upstream always has releases");
    let catalog = core
        .patch64_releases(&progress)
        .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()));
    println!(
        "newest release: {newest:?}; patch releases: {}",
        catalog.releases().len()
    );

    let mut configuration = InstallConfiguration {
        source: InstallationSource::UpstreamCache { version: newest },
        flavor: Flavor::suggested(),
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        opening_movie: civ5vp_core::OpeningMovie::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: Patch64Choice::newest(),
    };
    configuration.patch64 =
        core.settled_patch64(&configuration, civ5vp_core::Patch64Lookup::Ready(&catalog));
    assert!(
        configuration.patch64.is_sixty_four_bit(),
        "the newest Release should have a patch"
    );
    let plan = core
        .plan(&configuration, &folders)
        .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()));
    core.execute(&plan, &progress)
        .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()));

    let home = folders.mods.join("(1) Community Patch");
    for file in [
        "CvGameCore_Expansion2.dll",
        "CvGameCore_Expansion2_x86.dll",
        "vpproxy.ini",
        "vp64helper.exe",
        "VP64-NOTICE.txt",
        "VP64/manifest.json",
    ] {
        assert!(home.join(file).is_file(), "{file} missing beside the DLL");
    }
    let shipped = store_root.join("upstream-cache/(1) Community Patch/CvGameCore_Expansion2.dll");
    assert_eq!(
        fs::read(home.join("CvGameCore_Expansion2_x86.dll")).unwrap(),
        fs::read(&shipped).unwrap(),
        "Vox Populi's own DLL is the proxy's fallback"
    );
    assert_ne!(
        fs::read(home.join("CvGameCore_Expansion2.dll")).unwrap(),
        fs::read(&shipped).unwrap(),
        "the proxy has the DLL's name"
    );
    let label = catalog
        .releases()
        .first()
        .map(|release| release.label.clone());
    assert_eq!(
        core.patch64_status(&folders),
        Patch64Status::WaitingForTheGame {
            label: label.clone()
        },
        "no config.ini until the game's first start"
    );
    assert!(
        documents.join("VP64Options.ini").is_file(),
        "the release's option set is written"
    );
    assert_eq!(
        core.deployment_state_with(&configuration, &folders, Some(&catalog)),
        civ5vp_core::DeploymentState::Current
    );

    // The game's first start makes config.ini; the switch is settled before the next Launch.
    let config_ini = documents.join("config.ini");
    fs::write(
        &config_ini,
        "[DisableSystems]\r\nForest = 0\r\n\r\n[PlayerValues]\r\n",
    )
    .unwrap();
    assert!(core.settle_patch64_switch(&folders).is_some());
    assert_eq!(core.patch64_status(&folders), Patch64Status::On { label });
    let switched = fs::read_to_string(&config_ini).unwrap();
    println!("config.ini switched on:\n{switched}");
    assert!(switched.contains("Forest = 1") || switched.contains("Forest=1"));

    // 32-bit: the switch goes off first, the patch leaves with the next Sync.
    configuration.patch64 = Patch64Choice::ThirtyTwoBit;
    let plan = core.plan(&configuration, &folders).unwrap();
    core.execute(&plan, &progress)
        .unwrap_or_else(|error| panic!("{}\n  {}", error.user_message(), error.log_detail()));
    drop(progress);
    let _ = printer.join();
    assert!(!home.join("vpproxy.ini").exists());
    assert!(!home.join("CvGameCore_Expansion2_x86.dll").exists());
    assert_eq!(
        fs::read(home.join("CvGameCore_Expansion2.dll")).unwrap(),
        fs::read(&shipped).unwrap()
    );
    assert_eq!(core.patch64_status(&folders), Patch64Status::NotInstalled);
    let restored = fs::read_to_string(&config_ini).unwrap();
    println!("config.ini switched off:\n{restored}");
    assert!(restored.contains("Forest = 0") || restored.contains("Forest=0"));
}
