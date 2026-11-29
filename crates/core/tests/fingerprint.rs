//! The Build Fingerprint, through the Core seam.
//!
//! Everything is observed from outside: the file tree, the progress events, and how many
//! times the toolchain-runner boundary was asked to build - a skipped build is a build the
//! fake runner never saw. The fixture repository is copied into a temp directory first, so a
//! test can edit a source file the way a developer would.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Flavor, FortyThreeCivs, InstallConfiguration, InstallMode,
    InstallationSource, LuaJitEngine, ProgressReporter,
};
use support::{
    CountingToolchainRunner, DLL_MARKER, FixtureModpackAssembler, FixtureSourceProvider,
    GameFixture, miniature_repo,
};

/// A private, editable copy of the miniature repository.
fn editable_repo(into: &Path) -> PathBuf {
    let destination = into.join("editable-repo");
    copy_tree(&miniature_repo(), &destination);
    destination
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn configuration(repo: &Path, forty_three_civs: FortyThreeCivs) -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: repo.to_path_buf(),
        },
        flavor: Flavor::CommunityPatch,
        forty_three_civs,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        opening_movie: civ5vp_core::OpeningMovie::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    }
}

fn core_over(game: &GameFixture, repo: &Path, identity: &str) -> (Core, Arc<AtomicUsize>) {
    let (runner, builds) = CountingToolchainRunner::new(identity);
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(repo.to_path_buf())),
        Box::new(runner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    (core, builds)
}

/// [`core_over`] for a runner that reports an optimisation override, so a test can change
/// the flags without changing anything else about the build.
fn core_over_with_flags(
    game: &GameFixture,
    repo: &Path,
    identity: &str,
    flags: Option<&str>,
) -> (Core, Arc<AtomicUsize>) {
    let (runner, builds) = CountingToolchainRunner::new(identity);
    let runner = match flags {
        Some(flags) => runner.with_flag_override(flags),
        None => runner,
    };
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(repo.to_path_buf())),
        Box::new(runner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    (core, builds)
}

fn install(core: &Core, game: &GameFixture, configuration: &InstallConfiguration) -> Vec<String> {
    let plan = core.plan(configuration, &game.folders()).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    core.execute(&plan, &ProgressReporter::to_channel(sender))
        .unwrap();
    receiver
        .iter()
        .map(|event| format!("{:?}: {}", event.stage, event.message))
        .collect()
}

/// The headline behaviour: same inputs, intact DLL, no second build - and the skip is said
/// out loud.
#[test]
fn an_unchanged_configuration_skips_the_build_and_says_so() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let (core, builds) = core_over(&game, &repo, "fake-toolchain-0");
    let config = configuration(&repo, FortyThreeCivs::Disabled);

    let first = install(&core, &game, &config);
    let second = install(&core, &game, &config);

    assert_eq!(builds.load(Ordering::Relaxed), 1, "one build, one skip");
    assert!(
        second
            .iter()
            .any(|line| line.contains("already up to date")),
        "the skip must be reported: {second:?}"
    );
    assert!(!first.iter().any(|line| line.contains("already up to date")));
    // The Deployment is still complete and exact after a skipped build.
    assert_eq!(
        game.read("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
        DLL_MARKER
    );
}

/// Editing a DLL source forces a rebuild; editing mod content does not, but still deploys -
/// "no false skips, no needless rebuilds", both halves.
#[test]
fn an_edited_source_rebuilds_but_edited_mod_content_only_redeploys() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let (core, builds) = core_over(&game, &repo, "fake-toolchain-0");
    let config = configuration(&repo, FortyThreeCivs::Disabled);
    install(&core, &game, &config);

    // Mod content only: Lua changes, the DLL inputs do not.
    fs::write(
        repo.join("(1) Community Patch/LUA/CityView.lua"),
        "-- hotfixed\n",
    )
    .unwrap();
    install(&core, &game, &config);
    assert_eq!(
        builds.load(Ordering::Relaxed),
        1,
        "a Lua edit must not compile"
    );
    assert_eq!(
        game.read("MODS/(1) Community Patch/LUA/CityView.lua"),
        "-- hotfixed\n",
        "but it must deploy"
    );

    // A DLL source: rebuild.
    fs::write(
        repo.join("CvGameCoreDLL_Expansion2/CvGame.cpp"),
        "// edited\n",
    )
    .unwrap();
    install(&core, &game, &config);
    assert_eq!(
        builds.load(Ordering::Relaxed),
        2,
        "a source edit must rebuild"
    );
}

/// Each remaining invalidation, alone, forces a rebuild.
#[test]
fn configuration_toolchain_tamper_and_missing_sidecar_each_force_a_rebuild() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let (core, builds) = core_over(&game, &repo, "fake-toolchain-0");
    install(
        &core,
        &game,
        &configuration(&repo, FortyThreeCivs::Disabled),
    );
    assert_eq!(builds.load(Ordering::Relaxed), 1);

    // A different configuration: the 43-Civs toggle.
    install(&core, &game, &configuration(&repo, FortyThreeCivs::Enabled));
    assert_eq!(builds.load(Ordering::Relaxed), 2, "43-Civs invalidates");

    // A different Toolchain version, same everything else.
    let (newer_toolchain, newer_builds) = core_over(&game, &repo, "fake-toolchain-1");
    install(
        &newer_toolchain,
        &game,
        &configuration(&repo, FortyThreeCivs::Enabled),
    );
    assert_eq!(
        newer_builds.load(Ordering::Relaxed),
        1,
        "toolchain invalidates"
    );

    // A tampered deployed DLL: the sidecar still matches, the bytes do not.
    let deployed = game
        .game_root()
        .join("MODS/(1) Community Patch/CvGameCore_Expansion2.dll");
    fs::write(&deployed, "swapped in by hand").unwrap();
    install(
        &newer_toolchain,
        &game,
        &configuration(&repo, FortyThreeCivs::Enabled),
    );
    assert_eq!(
        newer_builds.load(Ordering::Relaxed),
        2,
        "tampering invalidates"
    );
    assert_eq!(
        game.read("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
        DLL_MARKER
    );

    // A missing sidecar.
    fs::remove_file(
        game.game_root()
            .join("MODS/(1) Community Patch/CvGameCore_Expansion2.dll.fingerprint"),
    )
    .unwrap();
    install(
        &newer_toolchain,
        &game,
        &configuration(&repo, FortyThreeCivs::Enabled),
    );
    assert_eq!(
        newer_builds.load(Ordering::Relaxed),
        3,
        "a missing sidecar invalidates"
    );
}

/// Dev mode's Debug choice: it reaches the toolchain-runner boundary, it is its
/// own fingerprint, and switching back to Release rebuilds again - Debug objects can never
/// be skipped-to as Release ones.
#[test]
fn the_debug_configuration_reaches_the_runner_and_has_its_own_fingerprint() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let (runner, builds) = CountingToolchainRunner::new("fake-toolchain-0");
    let configurations = std::sync::Arc::clone(&runner.configurations);
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(repo.clone())),
        Box::new(runner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    let mut config = configuration(&repo, FortyThreeCivs::Disabled);

    install(&core, &game, &config);
    config.build_configuration = BuildConfiguration::Debug;
    install(&core, &game, &config);
    let repeat_debug = install(&core, &game, &config);

    assert_eq!(builds.load(Ordering::Relaxed), 2, "Debug is its own build");
    assert!(
        repeat_debug
            .iter()
            .any(|line| line.contains("already up to date")),
        "an unchanged Debug configuration skips like Release does: {repeat_debug:?}"
    );
    assert_eq!(
        configurations.lock().unwrap().as_slice(),
        [BuildConfiguration::Release, BuildConfiguration::Debug],
        "the choice crosses the boundary"
    );
}

/// Debug is a Dev-mode tool: with anything but a Local Repo the Core refuses the plan with a
/// sentence, before anything is fetched or built.
#[test]
fn a_debug_build_outside_dev_mode_is_refused() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let (core, builds) = core_over(&game, &repo, "fake-toolchain-0");
    let config = InstallConfiguration {
        source: civ5vp_core::InstallationSource::UpstreamCache {
            version: civ5vp_core::Version::LatestDevelopmentVersion,
        },
        flavor: Flavor::CommunityPatch,
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Debug,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        opening_movie: civ5vp_core::OpeningMovie::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    };

    let refused = core.plan(&config, &game.folders()).unwrap_err();

    assert!(
        refused.user_message().contains("Dev mode"),
        "unexpected message: {}",
        refused.user_message()
    );
    assert_eq!(builds.load(Ordering::Relaxed), 0, "nothing was built");
    assert_eq!(game.files(), Vec::<String>::new(), "nothing was touched");
}

/// A deleted deployed DLL cannot be "skipped to" however fresh the sidecar looks.
#[test]
fn a_missing_deployed_dll_forces_a_rebuild() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let (core, builds) = core_over(&game, &repo, "fake-toolchain-0");
    let config = configuration(&repo, FortyThreeCivs::Disabled);
    install(&core, &game, &config);
    fs::remove_file(
        game.game_root()
            .join("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
    )
    .unwrap();

    install(&core, &game, &config);

    assert_eq!(builds.load(Ordering::Relaxed), 2);
    assert_eq!(
        game.read("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
        DLL_MARKER
    );
}

/// Changing the optimisation flags must rebuild, and going back to none must rebuild again.
///
/// This is the whole point of the `dll-flags.txt` knob: a maintainer measuring a dozen flag
/// sets gets a dozen DLLs. The flags are the one build input the fingerprint cannot derive
/// from the configuration, so if they are not folded in explicitly, every run after the first
/// silently redeploys the first run's DLL and the campaign measures nothing.
#[test]
fn changing_the_optimisation_flags_forces_a_rebuild() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let config = configuration(&repo, FortyThreeCivs::Disabled);

    // Run one: the default, no override.
    let (core, builds) = core_over_with_flags(&game, &repo, "fake-toolchain-0", None);
    install(&core, &game, &config);
    assert_eq!(builds.load(Ordering::Relaxed), 1);

    // Run two: the same flags again - still a skip, so the flags line has not made every
    // build unconditional.
    let (core, builds) = core_over_with_flags(&game, &repo, "fake-toolchain-0", None);
    install(&core, &game, &config);
    assert_eq!(builds.load(Ordering::Relaxed), 0, "same flags, no rebuild");

    // Run three: a different flag set - must rebuild.
    let (core, builds) =
        core_over_with_flags(&game, &repo, "fake-toolchain-0", Some("compiler /O2 /Ob0"));
    install(&core, &game, &config);
    assert_eq!(builds.load(Ordering::Relaxed), 1, "new flags, new build");

    // Run four: a third flag set - must rebuild again, not settle into a skip.
    let (core, builds) =
        core_over_with_flags(&game, &repo, "fake-toolchain-0", Some("compiler /O2 /Ob2"));
    install(&core, &game, &config);
    assert_eq!(
        builds.load(Ordering::Relaxed),
        1,
        "changed flags, new build"
    );

    // Run five: back to no override - the default is a flag set like any other, and the
    // DLL sitting in the game folder is the /O2 /Ob2 one, so this must rebuild too.
    let (core, builds) = core_over_with_flags(&game, &repo, "fake-toolchain-0", None);
    install(&core, &game, &config);
    assert_eq!(
        builds.load(Ordering::Relaxed),
        1,
        "removing the override must rebuild, not keep the overridden DLL"
    );
}

/// A Core whose Local Repo git names as `description` (or cannot name, for `None`), with the
/// version strings its runner was asked to compile in.
fn core_named(
    game: &GameFixture,
    repo: &Path,
    description: Option<&str>,
) -> (Core, Arc<AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>) {
    let (runner, builds) = CountingToolchainRunner::new("fake-toolchain-0");
    let version_strings = Arc::clone(&runner.version_strings);
    let provider = FixtureSourceProvider::new(repo.to_path_buf());
    let provider = match description {
        Some(description) => provider.with_git_description(description),
        None => provider,
    };
    let core = Core::new(
        Box::new(provider),
        Box::new(runner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    (core, builds, version_strings)
}

/// A Local Repo's DLL is named by git, the way upstream's own build names it, so a crash
/// report says which commit crashed. The name is compiled in, so a new one rebuilds even
/// when no DLL source changed: committing the work turns "Dirty" into a lie otherwise.
#[test]
fn a_local_repo_dll_carries_its_git_description_and_a_new_one_rebuilds() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let config = configuration(&repo, FortyThreeCivs::Disabled);

    let (core, builds, names) = core_named(&game, &repo, Some("Release-2.0-3-gabc1234 Dirty"));
    install(&core, &game, &config);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(
        *names.lock().unwrap(),
        ["Release-2.0-3-gabc1234 Dirty"],
        "the runner must be asked for git's name, not the label"
    );

    let (core, builds, _) = core_named(&game, &repo, Some("Release-2.0-3-gabc1234 Dirty"));
    install(&core, &game, &config);
    assert_eq!(builds.load(Ordering::Relaxed), 0, "same name, no rebuild");

    let (core, builds, names) = core_named(&game, &repo, Some("Release-2.0-4-gdef5678 Clean"));
    install(&core, &game, &config);
    assert_eq!(builds.load(Ordering::Relaxed), 1, "a new name must rebuild");
    assert_eq!(*names.lock().unwrap(), ["Release-2.0-4-gdef5678 Clean"]);
}

/// A tree git cannot name - a Local Repo that is not a checkout - is named by its label, as
/// before git was asked at all.
#[test]
fn a_local_repo_git_cannot_name_is_named_by_its_label() {
    let game = GameFixture::new();
    let repo = editable_repo(game.work_dir().as_path());
    let config = configuration(&repo, FortyThreeCivs::Disabled);

    let (core, _, names) = core_named(&game, &repo, None);
    install(&core, &game, &config);

    assert_eq!(*names.lock().unwrap(), ["Local"]);
}
