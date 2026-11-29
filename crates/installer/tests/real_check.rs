//! A real Check of a Local Repo (ticket 24): the real Modpack merge and the game's own
//! database check over a real checkout, through the wiring the shipped binary uses.
//!
//! `#[ignore]`d. Reads the game's folders and writes nothing into them; the store root is
//! test-owned, so give it a base snapshot to merge onto - the installer's own is a copy of
//! the game's unmodded data:
//!
//! ```bash
//! CIV5VP_CHECK_REPO=/path/to/Community-Patch-DLL \
//! CIV5VP_GAME_FOLDER="/path/to/Sid Meier's Civilization V" \
//! CIV5VP_DOCUMENTS_FOLDER="/path/to/My Games/Sid Meier's Civilization 5" \
//! CIV5VP_BASE_SNAPSHOT=~/.local/share/civ5vp-installer/modpack-base \
//!   cargo test --release -p civ5vp-installer --test real_check -- --ignored --nocapture
//! ```

use std::path::PathBuf;

use civ5vp_core::{
    BuildConfiguration, DataCheck, DllSource, Eui, Flavor, FortyThreeCivs, InstallConfiguration,
    InstallMode, InstallationSource, LuaJitEngine, ProgressReporter, resolve_game_folders,
};
use civ5vp_installer::wiring;

fn env_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("set {name}")))
}

#[test]
#[ignore = "real merge of a real checkout; see the header for the command"]
fn a_real_checkout_is_checked() {
    let repo = env_path("CIV5VP_CHECK_REPO");
    let folders = resolve_game_folders(
        &env_path("CIV5VP_GAME_FOLDER"),
        &env_path("CIV5VP_DOCUMENTS_FOLDER"),
    )
    .expect("game folders");
    let store = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-check-store");
    let base = store.join("modpack-base");
    std::fs::create_dir_all(&base).unwrap();
    if let Ok(snapshot) = std::env::var("CIV5VP_BASE_SNAPSHOT") {
        for name in ["Civ5DebugDatabase.db", "Localization-Merged.db"] {
            std::fs::copy(PathBuf::from(&snapshot).join(name), base.join(name)).unwrap();
        }
    }
    let core = wiring::core_at(&store);
    let configuration = InstallConfiguration {
        source: InstallationSource::LocalRepo { path: repo },
        flavor: Flavor::VoxPopuli { eui: Eui::Disabled },
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        opening_movie: civ5vp_core::OpeningMovie::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    };
    let plan = core.plan(&configuration, &folders).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let started = std::time::Instant::now();
    let report = core
        .check_local_repo(&plan, &ProgressReporter::to_channel(sender))
        .unwrap();
    for event in receiver.try_iter() {
        println!("{:?}: {}", event.stage, event.message);
    }
    println!("checked in {:?}", started.elapsed());
    println!("{report:#?}");
    assert!(matches!(report.data, DataCheck::Checked(_)));
}
