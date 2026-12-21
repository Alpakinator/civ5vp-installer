//! A Mods Deployment from a Local Repo checks its data the way the game would (ticket 23).
//!
//! A Mods Deployment builds no database, so a broken reference in a developer's checkout -
//! upstream's Master Shipwright text, tagged with a stray letter for six weeks - first shows
//! in the game. Here the Core runs the merge a Modpack would, of exactly what goes into MODS,
//! and says what the game's own validation would find. Never a refusal; an Upstream Cache
//! Version, already loaded by everyone, is not checked - unless the player's own mods are
//! ticked beside it, which nobody has loaded it with.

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
            .contains("finds 1 problem from the mods"),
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

/// A file of the checkout that fails is said by the check of a Mods Deployment, as the game
/// loads it, and the Deployment goes on: the merge took it as the game does (ADR-0046). In a
/// checkout the usual cause is a change in it, so no step about the copy of the game data.
#[test]
fn a_file_that_fails_is_said_by_the_check() {
    let (game, checkout) = game_and_checkout();
    let failing = |job: &civ5vp_core::ModpackDatabaseJob| {
        job.updates
            .iter()
            .filter(|path| path.ends_with("BalanceChanges.sql"))
            .map(|path| civ5vp_core::FailedUpdate {
                path: path.clone(),
                owner: None,
                kept_before: false,
                reason: String::new(),
                detail: "what SQLite said".to_owned(),
            })
            .collect()
    };

    let (outcome, events) = deploy(
        &game,
        &checkout,
        FixtureModpackAssembler::failing(failing),
        &local_repo(&checkout, Eui::Disabled),
    );

    let said = "BalanceChanges.sql in \"(2) Vox Populi\" of the checkout failed. The game leaves \
                out the whole file.";
    assert_eq!(outcome.failed_files, [said]);
    assert!(
        events
            .iter()
            .any(|event| event.stage == Stage::Check && event.heads_up && event.message == said),
        "{events:#?}"
    );
    assert!(
        events.iter().any(|event| event.stage == Stage::Check
            && event.message.ends_with("BalanceChanges.sql: what SQLite said")),
        "what SQLite said goes to the log: {events:#?}"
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

/// A mods install activates Vox Populi, and the game then drops the Explorer's Map Pack it
/// blocks: the check leaves the DLC's rows out as the game does (ADR-0039).
#[test]
fn the_check_leaves_out_a_dlc_vox_populi_blocks() {
    let (game, checkout) = game_and_checkout();
    game.plant(
        "DLC/DLC_SP_Maps/DLC_SP_Maps.Civ5Pkg",
        "<Civ5Package><GUID>{3F49DF54-68B6-44d1-A930-A168628FAA59}</GUID>\
         <GameData>Civ5Maps_DLC_SP_Maps.xml</GameData></Civ5Package>",
    );
    game.plant("DLC/DLC_SP_Maps/Civ5Maps_DLC_SP_Maps.xml", "<GameData/>");
    let (assembler, jobs) = FixtureModpackAssembler::new();

    deploy(&game, &checkout, assembler, &local_repo(&checkout, Eui::Disabled));

    let jobs = jobs.lock().unwrap();
    assert_eq!(
        jobs[0].withdrawn,
        [game.game_root().join("DLC/DLC_SP_Maps/Civ5Maps_DLC_SP_Maps.xml")]
    );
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
                .starts_with("Skipped the database check")),
        "{events:#?}"
    );
    assert!(game.game_root().join("MODS/(1) Community Patch").is_dir());
}

/// A published Version has been loaded by every player already; nothing a player could act
/// on would come of checking it alone.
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

/// The player's mods ticked for the Mods menu were never loaded beside this Version by
/// anyone: a published Version is checked with them, each mod's database updates merged after
/// the install's and named by its MODS folder, and values two of them both change come back
/// with the outcome. MODS is only read.
#[test]
fn a_published_version_is_checked_with_the_players_ticked_mods() {
    let (game, checkout) = game_and_checkout();
    for (folder, file) in [("Alpha", "alpha.sql"), ("Beta", "Beta/beta.xml")] {
        game.plant(
            &format!("MODS/{folder}/{folder}.modinfo"),
            &format!(
                "<Mod id=\"{folder}\" version=\"1\"><Actions><OnModActivated>\
                 <UpdateDatabase>{file}</UpdateDatabase></OnModActivated></Actions></Mod>"
            ),
        );
        game.plant(&format!("MODS/{folder}/{file}"), "UPDATE Units SET Combat = 1;");
    }
    let value = civ5vp_core::OverwrittenValue {
        earlier: "Alpha".to_owned(),
        later: "Beta".to_owned(),
        table: "Units".to_owned(),
        row: "UNIT_SWORDSMAN".to_owned(),
        column: "Combat".to_owned(),
    };
    let (assembler, jobs) = FixtureModpackAssembler::new();
    let assembler = assembler.with_overwritten(vec![value]);
    let mut configuration = local_repo(&checkout, Eui::Disabled);
    configuration.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-2.0".to_owned()),
    };
    configuration.extra_mods = vec!["Alpha".to_owned(), "Beta".to_owned()];

    let (outcome, _) = deploy(&game, &checkout, assembler, &configuration);

    let jobs = jobs.lock().unwrap();
    assert_eq!(jobs.len(), 1, "checked once");
    let job = &jobs[0];
    let named: Vec<(String, Option<String>)> = job
        .updates
        .iter()
        .zip(&job.owners)
        .filter(|(_, owner)| owner.is_some())
        .map(|(path, owner)| (path.file_name().unwrap().to_string_lossy().into_owned(), owner.clone()))
        .collect();
    assert_eq!(
        named,
        [
            ("alpha.sql".to_owned(), Some("Alpha".to_owned())),
            ("beta.xml".to_owned(), Some("Beta".to_owned())),
        ]
    );
    assert!(
        job.owners.len() == job.updates.len() && job.owners[0].is_none(),
        "the install's own updates come first, unnamed"
    );
    assert_eq!(
        outcome.overwritten,
        ["Alpha and Beta both change the same value: the game gets the value from only one of them - \
          Combat of UNIT_SWORDSMAN (Units)."]
    );
    assert!(game.game_root().join("MODS/Alpha/alpha.sql").is_file());
}

/// A file of a published Version that fails, checked beside the ticked mods of the player, is
/// not from anything the player ticked: the usual cause is the copy of the game data the check
/// starts from, so the sentence gives the step that takes a new one (ADR-0046).
#[test]
fn a_failing_file_of_a_published_version_comes_with_the_step_for_the_copy() {
    let (game, checkout) = game_and_checkout();
    game.plant(
        "MODS/Alpha/Alpha.modinfo",
        "<Mod id=\"Alpha\" version=\"1\"><Actions><OnModActivated>\
         <UpdateDatabase>alpha.sql</UpdateDatabase></OnModActivated></Actions></Mod>",
    );
    game.plant("MODS/Alpha/alpha.sql", "UPDATE Units SET Combat = 1;");
    let failing = |job: &civ5vp_core::ModpackDatabaseJob| {
        job.updates
            .iter()
            .filter(|path| path.ends_with("BalanceChanges.sql"))
            .map(|path| civ5vp_core::FailedUpdate {
                path: path.clone(),
                owner: None,
                kept_before: false,
                reason: "it adds rows that are already there".to_owned(),
                detail: "what SQLite said".to_owned(),
            })
            .collect()
    };
    let mut configuration = local_repo(&checkout, Eui::Disabled);
    configuration.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-2.0".to_owned()),
    };
    configuration.extra_mods = vec!["Alpha".to_owned()];

    let (outcome, _) = deploy(
        &game,
        &checkout,
        FixtureModpackAssembler::failing(failing),
        &configuration,
    );

    assert_eq!(
        outcome.failed_files,
        ["BalanceChanges.sql in \"(2) Vox Populi\" failed: it adds rows that are already there. \
          The game leaves out the whole file. That file is not from a mod you ticked: most often \
          this means the copy of the game data the check starts from is not clean. Press 'Clear \
          stored data' under 'More options', 'Storage', then try again. If the file fails again, \
          it fails in the game too."]
    );
}

/// Through the Mods menu the causes speak of what is ticked: a ticked mod wrote the broken row,
/// and a mod in MODS that is not ticked adds what it points at.
#[test]
fn the_causes_of_a_ticked_mods_findings_speak_of_what_is_ticked() {
    let (game, checkout) = game_and_checkout();
    for (folder, sql) in [
        ("Alpha", "INSERT INTO Building_Flavors (BuildingType) VALUES ('BUILDING_GAMMA');"),
        ("Gamma", "INSERT INTO Buildings (Type, Description) VALUES ('BUILDING_GAMMA', 'TXT_KEY_GAMMA');"),
    ] {
        game.plant(
            &format!("MODS/{folder}/{folder}.modinfo"),
            &format!(
                "<Mod id=\"{folder}\" version=\"1\"><Actions><OnModActivated>\
                 <UpdateDatabase>data.sql</UpdateDatabase></OnModActivated></Actions></Mod>"
            ),
        );
        game.plant(&format!("MODS/{folder}/data.sql"), sql);
    }
    let line = "Invalid Reference on Building_Flavors.BuildingType - \"BUILDING_GAMMA\" does not \
                exist in Buildings";
    let mut configuration = local_repo(&checkout, Eui::Disabled);
    configuration.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-2.0".to_owned()),
    };
    configuration.extra_mods = vec!["Alpha".to_owned()];

    let (outcome, _) = deploy(
        &game,
        &checkout,
        FixtureModpackAssembler::finding_by(&[(line, &["Alpha"])]),
        &configuration,
    );

    assert_eq!(outcome.validation, [line]);
    assert_eq!(
        outcome.validation_causes,
        [
            "Alpha writes rows of Building_Flavors for BUILDING_GAMMA, and nothing ticked adds it \
             to Buildings.",
            "BUILDING_GAMMA is added to Buildings by Gamma, which is in the MODS folder but not \
             ticked.",
        ]
    );
}

/// Through the Mods menu the game activates each ticked mod after the mods it names under
/// `<Dependencies>` or `<References>` (ADR-0042), and the check merges them in that order: here
/// "Alpha" needs "Beta", so Beta's update runs first.
#[test]
fn the_check_merges_each_ticked_mod_after_the_mods_it_names() {
    let (game, checkout) = game_and_checkout();
    for (folder, names) in [
        ("Alpha", "<Dependencies><Mod id=\"beta\" title=\"Beta\"/></Dependencies>"),
        ("Beta", ""),
    ] {
        game.plant(
            &format!("MODS/{folder}/{folder}.modinfo"),
            &format!(
                "<Mod id=\"{folder}\" version=\"1\">{names}<Actions><OnModActivated>\
                 <UpdateDatabase>{folder}.sql</UpdateDatabase></OnModActivated></Actions></Mod>"
            ),
        );
        game.plant(&format!("MODS/{folder}/{folder}.sql"), "UPDATE Units SET Combat = 1;");
    }
    let (assembler, jobs) = FixtureModpackAssembler::new();
    let mut configuration = local_repo(&checkout, Eui::Disabled);
    configuration.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-2.0".to_owned()),
    };
    configuration.extra_mods = vec!["Alpha".to_owned(), "Beta".to_owned()];

    deploy(&game, &checkout, assembler, &configuration);

    let jobs = jobs.lock().unwrap();
    let named: Vec<String> = jobs[0]
        .updates
        .iter()
        .zip(&jobs[0].owners)
        .filter(|(_, owner)| owner.is_some())
        .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(named, ["Beta.sql", "Alpha.sql"]);
}

/// The game starts from every folder by name, the install's too (ADR-0042): a ticked mod whose
/// folder sorts between the Community Patch's and Vox Populi's, and names neither, runs between
/// them.
#[test]
fn the_check_merges_a_ticked_mod_among_the_installs_by_folder_name() {
    let (game, checkout) = game_and_checkout();
    game.plant(
        "MODS/(1b) Early/(1b) Early.modinfo",
        "<Mod id=\"early\" version=\"1\"><Actions><OnModActivated>\
         <UpdateDatabase>Early.sql</UpdateDatabase></OnModActivated></Actions></Mod>",
    );
    game.plant("MODS/(1b) Early/Early.sql", "UPDATE Units SET Combat = 1;");
    let (assembler, jobs) = FixtureModpackAssembler::new();
    let mut configuration = local_repo(&checkout, Eui::Disabled);
    configuration.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-2.0".to_owned()),
    };
    configuration.extra_mods = vec!["(1b) Early".to_owned()];

    deploy(&game, &checkout, assembler, &configuration);

    let jobs = jobs.lock().unwrap();
    let names: Vec<String> = jobs[0]
        .updates
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let at = |name: &str| {
        names
            .iter()
            .position(|found| found == name)
            .unwrap_or_else(|| panic!("{name}: {names:#?}"))
    };
    assert!(at("DefinesChanges.sql") < at("Early.sql"), "{names:#?}");
    assert!(at("Early.sql") < at("BalanceChanges.sql"), "{names:#?}");
    let owner = &jobs[0].owners[at("Early.sql")];
    assert_eq!(owner.as_deref(), Some("(1b) Early"));
}
