//! How long an install took, remembered by its choices, and how far the next one of the same
//! has come by it: what the main button's frames turn by (owner, 2026-12-02).

mod support;

use std::path::PathBuf;
use std::time::Duration;

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Flavor, FortyThreeCivs, InstallConfiguration,
    InstallMode, InstallationSource, LuaJitEngine, Stage, install_share,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

fn core_over(game: &GameFixture) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

fn configuration(install_mode: InstallMode) -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: PathBuf::from("/home/player/src/Community-Patch-DLL"),
        },
        flavor: Flavor::CommunityPatch,
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    }
}

#[test]
fn an_install_is_remembered_by_its_choices_and_the_latest_counts() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let mods = configuration(InstallMode::Mods);
    let modpack = configuration(InstallMode::Modpack);
    assert_eq!(core.last_install_time(&mods), None);

    core.record_install_time(&mods, Duration::from_secs(40));
    core.record_install_time(&modpack, Duration::from_secs(300));
    core.record_install_time(&mods, Duration::from_secs(30));

    assert_eq!(core.last_install_time(&mods), Some(Duration::from_secs(30)));
    assert_eq!(core.last_install_time(&modpack), Some(Duration::from_secs(300)));
    // Another Core over the same folder - the next start of the launcher - knows them too.
    assert_eq!(
        core_over(&game).last_install_time(&modpack),
        Some(Duration::from_secs(300))
    );
}

#[test]
fn the_share_follows_last_times_length_and_waits_short_of_the_end() {
    let last = Some(Duration::from_secs(100));
    let share = |seconds: u64| install_share(last, Duration::from_secs(seconds), None);
    assert!((share(0) - 0.0).abs() < 1e-6);
    assert!((share(25) - 0.25).abs() < 1e-6);
    assert!((share(90) - 0.9).abs() < 1e-6);
    assert!((share(100) - 0.95).abs() < 1e-6, "never at the end before it is");
    assert!((share(400) - 0.95).abs() < 1e-6);
}

#[test]
fn with_nothing_remembered_the_share_goes_by_the_step() {
    let at = |stage| install_share(None, Duration::from_secs(10), stage);
    let steps = [
        at(None),
        at(Some(Stage::Fetch)),
        at(Some(Stage::Build)),
        at(Some(Stage::Modpack)),
        at(Some(Stage::Sync)),
    ];
    assert!(steps.windows(2).all(|pair| pair[0] < pair[1]), "{steps:?}");
    assert!(steps[4] < 1.0);
}
