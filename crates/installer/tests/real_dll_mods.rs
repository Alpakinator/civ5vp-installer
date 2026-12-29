//! Mods that change the game's DLL through the real Core (ADR-0048): their source merged over
//! the 64-bit patch's, the DLL compiled, and all of it installed into the game folders named.
//!
//! `#[ignore]`d: it compiles the DLL, about 8 minutes. It installs into the folders it is given,
//! so give it those of a test copy of the game, never the player's own.
//!
//! ```bash
//! CIV5VP_STORE=<an App Data Store> CIV5VP_TEST_GAME=<copy of the game> \
//! CIV5VP_TEST_DOCUMENTS=<its Documents folder> CIV5VP_DLL_MODS="Mod A|Mod B" \
//!   cargo test -p civ5vp-installer --test real_dll_mods -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::sync::mpsc;

use civ5vp_core::{
    BuildConfiguration, DeploymentState, DllSource, Flavor, FortyThreeCivs, GameFolders,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, Patch64Choice,
    ProgressReporter, Version,
};
use civ5vp_installer::wiring;

fn from_env(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {name}: see the top of this file"))
}

#[test]
#[ignore = "compiles the 64-bit DLL and installs into the game folders named in the environment"]
fn dll_mods_are_built_and_installed() {
    let game_root = from_env("CIV5VP_TEST_GAME");
    let documents = from_env("CIV5VP_TEST_DOCUMENTS");
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: game_root.join("Assets/DLC"),
        text: documents.join("Text"),
        game_root,
    };
    let core = wiring::core_at(&from_env("CIV5VP_STORE"));
    let (sender, receiver) = mpsc::channel::<civ5vp_core::ProgressEvent>();
    let printer = std::thread::spawn(move || {
        for event in receiver {
            println!("[{:?}] {}", event.stage, event.message);
        }
    });
    let progress = ProgressReporter::to_channel(sender);
    let mods = std::env::var("CIV5VP_DLL_MODS").unwrap_or_default();
    let configuration = InstallConfiguration {
        source: InstallationSource::UpstreamCache {
            version: Version::Release(
                std::env::var("CIV5VP_RELEASE").unwrap_or_else(|_| "Release-5.5.1".to_owned()),
            ),
        },
        flavor: Flavor::VoxPopuli {
            eui: civ5vp_core::Eui::Disabled,
        },
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: mods
            .split('|')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: Patch64Choice::newest(),
    };
    let installed = core
        .plan(&configuration, &folders)
        .and_then(|plan| core.execute(&plan, &progress));
    drop(progress);
    let _ = printer.join();
    if let Err(error) = installed {
        panic!("{}\n  {}", error.user_message(), error.log_detail());
    }
    assert_eq!(
        core.deployment_state(&configuration, &folders),
        DeploymentState::Current
    );
}
