//! Check a Local Repo without installing it (ticket 24).
//!
//! What a developer wants to know before a Release or a push - would the game's own check
//! object, and is each `.modinfo` what ModBuddy would build from its `.civ5proj` - answered
//! from the checkout alone. Nothing is written into the checkout or the game.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    BuildConfiguration, Core, DataCheck, DllSource, Eui, Flavor, FortyThreeCivs,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, ProgressReporter,
    RepoCheck, SourceSpot, Version,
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

/// Every file under `root` and its bytes, for "nothing was written".
fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                found.push((path, bytes));
            }
        }
    }
    found.sort();
    found
}

fn game_and_checkout(with_base: bool) -> (GameFixture, PathBuf) {
    let game = GameFixture::new();
    if with_base {
        game.plant("cache/Civ5DebugDatabase.db", "pristine base");
        game.plant("cache/Localization-Merged.db", "pristine text");
    }
    let checkout = game.work_dir().join("checkout");
    copy_tree(&miniature_repo(), &checkout);
    (game, checkout)
}

fn local_repo(checkout: &Path) -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: checkout.to_path_buf(),
        },
        flavor: Flavor::VoxPopuli { eui: Eui::Disabled },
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

fn check(
    game: &GameFixture,
    checkout: &Path,
    assembler: FixtureModpackAssembler,
    configuration: &InstallConfiguration,
) -> Result<RepoCheck, civ5vp_core::InstallError> {
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(checkout.to_path_buf())),
        Box::new(MarkerToolchainRunner),
        Box::new(assembler),
        game.work_dir(),
    );
    let plan = core.plan(configuration, &game.folders()).unwrap();
    core.check_local_repo(&plan, &ProgressReporter::silent())
}

fn spot(file: &str, line: usize) -> SourceSpot {
    SourceSpot {
        file: file.to_owned(),
        line,
    }
}

/// A file of the checkout that fails is part of what Check says, and a checkout with one is not
/// clean: the game stops that file where it fails (ADR-0046).
#[test]
fn a_file_that_fails_is_said_and_the_checkout_is_not_clean() {
    let (game, checkout) = game_and_checkout(true);
    let failing = |job: &civ5vp_core::ModpackDatabaseJob| {
        job.updates
            .iter()
            .filter(|path| path.ends_with("DefinesChanges.sql"))
            .map(|path| civ5vp_core::FailedUpdate {
                path: path.clone(),
                owner: None,
                kept_before: true,
                reason: "a column it needs is not there".to_owned(),
                detail: "what SQLite said".to_owned(),
            })
            .collect()
    };

    let report = check(
        &game,
        &checkout,
        FixtureModpackAssembler::failing(failing),
        &local_repo(&checkout),
    )
    .unwrap();

    assert_eq!(report.failed_files.len(), 1);
    assert!(
        report.failed_files[0].starts_with(
            "DefinesChanges.sql in \"(1) Community Patch\" failed: a column it needs is not \
             there. The game skips the rest of that file. That file is not from a mod you ticked"
        ),
        "{:?}",
        report.failed_files
    );
    assert!(!report.is_clean());
}

/// Upstream's Master Shipwright: the building asks for a text the text file tags with a stray
/// letter. Check names the line that asks, and the near name with where it is written - the
/// line upstream's fix (`e325e3b5f`) changed.
#[test]
fn a_broken_reference_is_pointed_back_into_the_sources() {
    let (game, checkout) = game_and_checkout(true);
    let sql = "(2) Vox Populi/Balance Changes/BalanceChanges.sql";
    fs::write(
        checkout.join(sql),
        "-- miniature fixture\n\
         UPDATE Buildings SET Description = 'TXT_KEY_BUILDING_MASTER_SHIPWRIGHT' WHERE Type = 'BUILDING_MASTER_SHIPWRIGHT';\n\
         INSERT INTO Language_en_US (Tag, Text) VALUES ('TXT_KEY_BUILDING_MASTER_SHIPWRIGHTE', 'Master Shipwright');\n\
         INSERT INTO Language_en_US (Tag, Text) VALUES ('TXT_KEY_BUILDING_MASTER_SHIPWRIGHT_STRATEGY', 'Build it.');\n",
    )
    .unwrap();

    let report = check(
        &game,
        &checkout,
        FixtureModpackAssembler::finding(&[SHIPWRIGHT]),
        &local_repo(&checkout),
    )
    .unwrap();

    let DataCheck::Checked(findings) = &report.data else {
        panic!("{report:#?}");
    };
    assert_eq!(findings.len(), 1);
    let finding = &findings[0];
    assert_eq!(finding.line, SHIPWRIGHT);
    assert_eq!(finding.written_at, [spot(sql, 2)]);
    assert_eq!(finding.near_misses.len(), 1, "{finding:#?}");
    assert_eq!(
        finding.near_misses[0].name,
        "TXT_KEY_BUILDING_MASTER_SHIPWRIGHTE"
    );
    assert_eq!(finding.near_misses[0].at, [spot(sql, 3)]);
    assert!(!report.is_clean());
}

/// ModBuddy's view of each mod: what the project lists that the modinfo lacks, what the
/// modinfo lists that the project lacks (lost on a rebuild), and stale md5s.
#[test]
fn each_modinfo_is_held_against_its_project() {
    let (game, checkout) = game_and_checkout(true);
    let project = checkout.join("(1) Community Patch/(1) Community Patch.civ5proj");
    let text = fs::read_to_string(&project).unwrap().replace(
        "  </ItemGroup>",
        "    <Content Include=\"Core Files\\NewInProject.lua\">\n      \
         <SubType>Lua</SubType>\n      <ImportIntoVFS>True</ImportIntoVFS>\n    </Content>\n  \
         </ItemGroup>",
    );
    fs::write(&project, text).unwrap();
    fs::write(
        checkout.join("(1) Community Patch/Core Files/NewInProject.lua"),
        "-- new",
    )
    .unwrap();

    let (assembler, _) = FixtureModpackAssembler::new();
    let report = check(&game, &checkout, assembler, &local_repo(&checkout)).unwrap();

    assert_eq!(report.data, DataCheck::Checked(Vec::new()));
    let cp = report
        .modinfos
        .iter()
        .find(|drift| drift.folder == "(1) Community Patch")
        .unwrap_or_else(|| panic!("{report:#?}"));
    assert_eq!(cp.missing, ["file Core Files/NewInProject.lua"]);
    assert!(
        cp.only_in_modinfo
            .contains(&"file Core Files/LUA/CoreHelper.lua".to_owned()),
        "{cp:#?}"
    );
    assert!(
        cp.only_in_modinfo
            .contains(&"action Core Files/Text/RenamedLongAgo.xml".to_owned()),
        "{cp:#?}"
    );
    // The fixture's md5s are all zeros.
    assert!(cp.stale_md5s > 0);
    assert!(!report.is_clean());
}

/// Check writes nothing: not into the checkout, not into the game.
#[test]
fn checking_writes_nothing() {
    let (game, checkout) = game_and_checkout(true);
    let before = snapshot(&checkout);
    let game_before = snapshot(&game.game_root());

    let (assembler, jobs) = FixtureModpackAssembler::new();
    check(&game, &checkout, assembler, &local_repo(&checkout)).unwrap();

    assert_eq!(snapshot(&checkout), before);
    assert_eq!(snapshot(&game.game_root()), game_before);
    // Its merge's working copies are gone once read.
    assert!(!jobs.lock().unwrap()[0].scratch_dir.exists());
}

/// Without the game's own data the database check cannot run, and says so; the modinfos are
/// compared all the same.
#[test]
fn without_the_games_own_data_the_rest_is_still_checked() {
    let (game, checkout) = game_and_checkout(false);
    let (assembler, jobs) = FixtureModpackAssembler::new();

    let report = check(&game, &checkout, assembler, &local_repo(&checkout)).unwrap();

    assert!(jobs.lock().unwrap().is_empty());
    assert!(
        matches!(&report.data, DataCheck::Skipped(why) if why.starts_with("Skipped the database check")),
        "{report:#?}"
    );
    assert!(!report.modinfos.is_empty());
}

#[test]
fn only_a_local_repo_is_checked() {
    let (game, checkout) = game_and_checkout(true);
    let mut configuration = local_repo(&checkout);
    configuration.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-2.0".to_owned()),
    };
    let (assembler, _) = FixtureModpackAssembler::new();

    assert!(check(&game, &checkout, assembler, &configuration).is_err());
}
