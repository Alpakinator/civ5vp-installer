//! What is installed, held against what is chosen: the page's one button - Install, Update,
//! Apply changes or Play - asks the Core this.

mod support;

use civ5vp_core::{
    BuildConfiguration, Core, DeploymentState, DllSource, Flavor, FortyThreeCivs,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, ProgressReporter,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

fn community_patch() -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: miniature_repo(),
        },
        flavor: Flavor::CommunityPatch,
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    }
}

fn core_over(game: &GameFixture) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

fn install(core: &Core, game: &GameFixture, configuration: &InstallConfiguration) {
    let plan = core.plan(configuration, &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent()).unwrap();
}

#[test]
fn nothing_installed_then_installed_then_uninstalled() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let chosen = community_patch();
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::NotInstalled
    );

    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );

    core.uninstall(&game.folders(), &ProgressReporter::silent())
        .unwrap();
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::NotInstalled
    );
}

/// Another choice is "apply changes"; another source is another Version; the player's own
/// mods, ticked at Play in a Mods Deployment, change nothing installed.
#[test]
fn what_differs_is_named() {
    let game = GameFixture::new();
    let core = core_over(&game);
    install(&core, &game, &community_patch());

    let mut more_civs = community_patch();
    more_civs.forty_three_civs = FortyThreeCivs::Enabled;
    assert_eq!(
        core.deployment_state(&more_civs, &game.folders()),
        DeploymentState::OtherChoices
    );

    let mut elsewhere = community_patch();
    elsewhere.source = InstallationSource::LocalRepo {
        path: game.work_dir().join("another-checkout"),
    };
    assert_eq!(
        core.deployment_state(&elsewhere, &game.folders()),
        DeploymentState::OtherVersion {
            installed: "Local".to_owned()
        }
    );

    let mut with_own_mods = community_patch();
    with_own_mods.extra_mods = vec!["My Mod".to_owned()];
    assert_eq!(
        core.deployment_state(&with_own_mods, &game.folders()),
        DeploymentState::Current
    );
}

/// Mods removed by hand are not installed, whatever the record says.
#[test]
fn removed_by_hand_is_not_installed() {
    let game = GameFixture::new();
    let core = core_over(&game);
    install(&core, &game, &community_patch());
    std::fs::remove_dir_all(game.game_root().join("MODS/(1) Community Patch")).unwrap();

    assert_eq!(
        core.deployment_state(&community_patch(), &game.folders()),
        DeploymentState::NotInstalled
    );
}

/// An install that stops partway through writing the game leaves it neither as it was nor as
/// chosen: the page must not go on saying Play over it, whatever was installed before.
#[cfg(unix)]
#[test]
fn an_install_that_fails_partway_is_not_current() {
    use std::os::unix::fs::PermissionsExt as _;
    let game = GameFixture::new();
    let core = core_over(&game);
    let chosen = community_patch();
    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );

    // A folder the Sync cannot empty: the stand-in for a file the game or an antivirus holds.
    let held = std::fs::read_dir(game.folders().mods.join("(1) Community Patch"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("the Community Patch has a folder in it");
    let mode = |bits| std::fs::set_permissions(&held, std::fs::Permissions::from_mode(bits));
    mode(0o555).unwrap();
    let plan = core.plan(&chosen, &game.folders()).unwrap();
    let outcome = core.execute(&plan, &ProgressReporter::silent());
    mode(0o755).unwrap();
    assert!(outcome.is_err(), "the Sync could not empty the held folder");

    assert_ne!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current,
        "a half-written game is not offered for Play"
    );
    // The next install finishes the job.
    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap().path();
        let target = to.join(entry.file_name().unwrap());
        if entry.is_dir() {
            copy_tree(&entry, &target);
        } else {
            std::fs::copy(&entry, &target).unwrap();
        }
    }
}

/// A checkout edited after it was installed is not what is installed (owner, 2026-12-06: "if
/// i change the checkout just after installing it, will the text still wrongly say i
/// installed this checkout?"): a file of a mod folder changed, or one deleted, says so until
/// the next install - and a file the install never reads changes nothing.
#[test]
fn a_checkout_changed_after_its_install_is_said() {
    let game = GameFixture::new();
    let checkout = game.work_dir().join("checkout");
    copy_tree(&miniature_repo(), &checkout);
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(checkout.clone())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    let mut chosen = community_patch();
    chosen.source = InstallationSource::LocalRepo {
        path: checkout.clone(),
    };
    let state = || core.deployment_state(&chosen, &game.folders());
    install(&core, &game, &chosen);
    assert_eq!(state(), DeploymentState::Current);

    std::fs::write(checkout.join("README.md"), "notes").unwrap();
    assert_eq!(state(), DeploymentState::Current, "the install never reads the README");

    let mod_file = std::fs::read_dir(checkout.join("(1) Community Patch"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_file())
        .expect("the Community Patch has a file in it");
    std::fs::write(&mod_file, "edited").unwrap();
    assert_eq!(state(), DeploymentState::CheckoutChanged);

    install(&core, &game, &chosen);
    assert_eq!(state(), DeploymentState::Current, "installed again, it is current");

    std::fs::remove_file(&mod_file).unwrap();
    assert_eq!(state(), DeploymentState::CheckoutChanged, "a deletion is a change too");
}
