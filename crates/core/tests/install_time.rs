//! How long an install took, remembered by its choices, and how far the next one of the same
//! has come by it: what the main button's frames turn by (owner, 2026-12-02).

mod support;

use std::path::PathBuf;
use std::time::Duration;

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Flavor, FortyThreeCivs, InstallConfiguration,
    InstallMode, InstallationSource, LuaJitEngine, install_share,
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

/// The frames turn by time alone, at the expected pace until most of the way, then easing off:
/// never backwards, never in a jump, never at the end before it is. They went by the step the
/// install reported where no length was remembered, and the steps come back round, so the frames
/// turned forward, back and forward again (found 2026-12-05).
#[test]
fn the_share_moves_smoothly_forward_and_never_reaches_the_end_early() {
    let expected = Duration::from_secs(100);
    let share = |tenths: u64| install_share(expected, Duration::from_millis(100 * tenths));
    assert!((share(0) - 0.0).abs() < 1e-6);
    assert!((share(250) - 0.25).abs() < 1e-6, "at the expected pace");
    assert!((share(800) - 0.8).abs() < 1e-6);
    assert!(share(1000) > 0.9 && share(1000) < 0.97, "{}", share(1000));
    let mut before = share(0);
    for tenths in 1..=100_000 {
        let now = share(tenths);
        assert!(now >= before, "backwards at {tenths}");
        assert!(now - before <= 0.001 + 1e-6, "a jump at {tenths}");
        assert!(now < 1.0, "at the end before it is, at {tenths}");
        before = now;
    }
}

/// An install never timed is measured by the others: the middle of their lengths, or half a
/// minute with none. It went by the steps then, the one way that jumped (found 2026-12-05).
#[test]
fn choices_never_timed_are_measured_by_the_other_installs() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let mods = configuration(InstallMode::Mods);
    let modpack = configuration(InstallMode::Modpack);
    assert_eq!(core.expected_install_time(&mods), Duration::from_secs(30));
    core.record_install_time(&modpack, Duration::from_secs(20));
    assert_eq!(core.expected_install_time(&mods), Duration::from_secs(20));
    core.record_install_time(&mods, Duration::from_secs(50));
    assert_eq!(core.expected_install_time(&mods), Duration::from_secs(50), "its own first");
    let mut other = configuration(InstallMode::Mods);
    other.extra_mods = vec!["Quest Log".to_owned()];
    // 20 and 50 remembered: the middle one of the sorted lengths.
    assert_eq!(core.expected_install_time(&other), Duration::from_secs(50));
}
