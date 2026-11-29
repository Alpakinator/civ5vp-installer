//! A Mods Deployment from a Local Repo checks its data the way the game would (ticket 23).
//!
//! A Mods Deployment builds no database, so a broken reference in a developer's checkout -
//! upstream's Master Shipwright text, tagged with a stray letter for six weeks - first shows
//! in the game. Here the Core runs the merge a Modpack would, of exactly what goes into MODS,
//! and says what the game's own validation would find. Never a refusal; an Upstream Cache
//! Version, already loaded by everyone, is not checked.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Eui, Flavor, FortyThreeCivs, InstallConfiguration,
    InstallMode, InstallOutcome, InstallationSource, LuaJitEngine, ProgressEvent, ProgressReporter,
    Stage, Version,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

const SHIPWRIGHT: &str = "Invalid Reference on Buildings.Description - \
     \"TXT_KEY_BUILDING_MASTER_SHIPWRIGHT\" does not exist in Language_en_US";

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap().path();
        let target = to.join(entry.file_name().unwrap());
        if entry.is_dir() {
            copy_tree(&entry, &target);
        } else {
            fs::copy(&entry, &target).unwrap();
        }
    }
}

/// A game whose cache holds the game's own data, and an editable checkout beside it.
fn game_and_checkout() -> (GameFixture, PathBuf) {
    let game = GameFixture::new();
    game.plant("cache/Civ5DebugDatabase.db", "pristine base");
    game.plant("cache/Localization-Merged.db", "pristine text");
    let checkout = game.work_dir().join("checkout");
    copy_tree(&miniature_repo(), &checkout);
    (game, checkout)
}

fn local_repo(checkout: &Path, eui: Eui) -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: checkout.to_path_buf(),
        },
        flavor: Flavor::VoxPopuli { eui },
        forty_three_civs: FortyThreeCivs::Disabled,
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

fn deploy(
    game: &GameFixture,
    checkout: &Path,
    assembler: FixtureModpackAssembler,
    configuration: &InstallConfiguration,
) -> (InstallOutcome, Vec<ProgressEvent>) {
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(checkout.to_path_buf())),
        Box::new(MarkerToolchainRunner),
        Box::new(assembler),
        game.work_dir(),
    );
    let (sender, receiver) = std::sync::mpsc::channel();
    let plan = core.plan(configuration, &game.folders()).unwrap();
    let outcome = core
        .execute(&plan, &ProgressReporter::to_channel(sender))
        .expect("the data check never stops a Deployment");
    (outcome, receiver.try_iter().collect())
}

fn relative_updates(updates: &[PathBuf], checkout: &Path) -> Vec<String> {
    updates
        .iter()
        .filter_map(|path| path.strip_prefix(checkout).ok())
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect()
}

#[test]
fn a_local_repo_deployment_says_what_the_games_check_would_find() {
    let (game, checkout) = game_and_checkout();

    let (outcome, events) = deploy(
        &game,
        &checkout,
        FixtureModpackAssembler::finding(&[SHIPWRIGHT]),
        &local_repo(&checkout, Eui::Disabled),
    );

    let checks: Vec<&ProgressEvent> = events
        .iter()
        .filter(|event| event.stage == Stage::Check && event.heads_up)
        .collect();
    assert!(
        checks[0]
            .message
            .contains("finds 1 problem the mods brought"),
        "{checks:#?}"
    );
    assert_eq!(checks[1].message, format!("  {SHIPWRIGHT}"));
    // And the outcome carries it, for the shell to show where the result is.
    assert_eq!(outcome.validation, [SHIPWRIGHT]);
    // And the mods are in the game all the same.
    assert!(
        game.game_root()
            .join("MODS/(2) Vox Populi/Balance Changes/BalanceChanges.sql")
            .is_file()
    );
}

/// What is merged is what goes into MODS: the Text Folder's files first, then each mod's
/// database updates in modinfo order, read from the checkout. A dangling entry is skipped,
/// as the game skips it. The merge's lines are the check's, not a Modpack's.
#[test]
fn the_check_merges_exactly_what_the_deployment_puts_in_mods() {
    let (game, checkout) = game_and_checkout();
    let (assembler, jobs) = FixtureModpackAssembler::new();

    let (_, events) = deploy(
        &game,
        &checkout,
        assembler,
        &local_repo(&checkout, Eui::Disabled),
    );

    let jobs = jobs.lock().unwrap();
    assert_eq!(jobs.len(), 1, "one merge, for the check");
    let job = &jobs[0];
    assert_eq!(job.stage, Stage::Check);
    let updates = relative_updates(&job.updates, &checkout);
    let cp = updates
        .iter()
        .position(|path| path == "(1) Community Patch/Core Files/Core Values/DefinesChanges.sql")
        .unwrap_or_else(|| panic!("{updates:#?}"));
    let vp = updates
        .iter()
        .position(|path| path == "(2) Vox Populi/Balance Changes/BalanceChanges.sql")
        .unwrap_or_else(|| panic!("{updates:#?}"));
    assert!(cp < vp, "activation order: {updates:#?}");
    assert!(!updates.iter().any(|path| path.contains("RenamedLongAgo")));
    // Its working copies are gone once read.
    assert!(!job.scratch_dir.exists());
    assert!(!events.iter().any(|event| event.stage == Stage::Modpack));
}

/// EUI strips `LUA/` from `(1)`: a database update in there never reaches the game, so it
/// is not checked either. Without EUI it is.
#[test]
fn an_update_the_selection_leaves_out_is_not_checked() {
    let checked = |eui: Eui| {
        let (game, checkout) = game_and_checkout();
        let modinfo = checkout.join("(1) Community Patch/(1) Community Patch.modinfo");
        let text = fs::read_to_string(&modinfo).unwrap().replace(
            "    </OnModActivated>",
            "      <UpdateDatabase>LUA/Stripped.sql</UpdateDatabase>\n    </OnModActivated>",
        );
        fs::write(&modinfo, text).unwrap();
        fs::write(
            checkout.join("(1) Community Patch/LUA/Stripped.sql"),
            "SELECT 1;",
        )
        .unwrap();
        let (assembler, jobs) = FixtureModpackAssembler::new();
        let _ = deploy(&game, &checkout, assembler, &local_repo(&checkout, eui));
        let jobs = jobs.lock().unwrap();
        relative_updates(&jobs[0].updates, &checkout)
            .iter()
            .any(|path| path == "(1) Community Patch/LUA/Stripped.sql")
    };

    assert!(checked(Eui::Disabled));
    assert!(!checked(Eui::Enabled));
}

/// Without the game's own data to merge onto, the check is skipped out loud and the
/// Deployment goes ahead.
#[test]
fn without_the_games_own_data_the_check_is_skipped_and_said() {
    let game = GameFixture::new();
    let checkout = game.work_dir().join("checkout");
    copy_tree(&miniature_repo(), &checkout);
    let (assembler, jobs) = FixtureModpackAssembler::new();

    let (_, events) = deploy(
        &game,
        &checkout,
        assembler,
        &local_repo(&checkout, Eui::Disabled),
    );

    assert!(jobs.lock().unwrap().is_empty());
    assert!(
        events.iter().any(|event| event.heads_up
            && event.stage == Stage::Check
            && event
                .message
                .starts_with("Skipped the game's database check")),
        "{events:#?}"
    );
    assert!(game.game_root().join("MODS/(1) Community Patch").is_dir());
}

/// A published Version has been loaded by every player already; nothing a player could act
/// on would come of checking it.
#[test]
fn an_upstream_version_is_not_checked() {
    let (game, checkout) = game_and_checkout();
    let (assembler, jobs) = FixtureModpackAssembler::new();
    let mut configuration = local_repo(&checkout, Eui::Disabled);
    configuration.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-2.0".to_owned()),
    };

    let (_, events) = deploy(&game, &checkout, assembler, &configuration);

    assert!(jobs.lock().unwrap().is_empty());
    assert!(!events.iter().any(|event| event.stage == Stage::Check));
}
