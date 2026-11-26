//! Launch (ticket 25): the mods a Launch can tick, the Mods menu's rules for ticking them, and
//! the ticks written into the game's mods database.
//!
//! The database is faked by [`FixtureModpackAssembler`] as text, one row per line
//! (`<id> <version> <enabled>`); the real SQLite writer has its own tests in the modpack crate.

mod support;

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Flavor, FortyThreeCivs, InstallConfiguration, InstallMode,
    InstallationSource, LaunchList, LuaJitEngine, ModTick, ProgressReporter,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

const CP: &str = "d1b6328c-ff44-4b0d-aad7-c657f83610cd";
const VP: &str = "8411a7a8-dad3-4622-a18e-fcc18324c799";
const EUI: &str = "24923240-e4fb-4bf6-8f0e-6e5b6cf4d3c2";
const QUEST_LOG: &str = "bf32ad27-a978-4551-9f48-65d32d741b70";
const OLD_OVERHAUL: &str = "0c1b4e1d-5e7a-4f0a-9d63-3a2f1b7e9c44";
const BASE: &str = "aaaaaaaa-0000-0000-0000-000000000001";
const ADDON: &str = "aaaaaaaa-0000-0000-0000-000000000002";
const BASE_RIVAL: &str = "aaaaaaaa-0000-0000-0000-000000000003";

/// A `.modinfo` with what Launch reads of one.
fn modinfo(id: &str, version: u32, name: &str, needs: &[&str], blocks: &[&str]) -> String {
    let section = |tag: &str, ids: &[&str]| {
        if ids.is_empty() {
            return String::new();
        }
        let lines: String = ids
            .iter()
            .map(|id| format!("    <Mod id=\"{id}\" title=\"title of {id}\" />\n"))
            .collect();
        format!("  <{tag}>\n{lines}  </{tag}>\n")
    };
    format!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"{id}\" version=\"{version}\">\n  \
         <Properties>\n    <Name>{name}</Name>\n  </Properties>\n{}{}</Mod>\n",
        section("Dependencies", needs),
        section("Blocks", blocks),
    )
}

/// Vox Populi as a Mods Deployment leaves it, and two of the player's own: one plain, one
/// that cannot run beside Vox Populi.
fn game_with_mods() -> GameFixture {
    let game = GameFixture::in_a_proton_prefix();
    for (folder, id, version, name, needs, blocks) in [
        (
            "(1) Community Patch",
            CP,
            152,
            "(1) Community Patch",
            &[][..],
            &[][..],
        ),
        (
            "(2) Vox Populi",
            VP,
            17,
            "(2) Vox Populi",
            &[CP][..],
            &[][..],
        ),
        (
            "(3a) VP - EUI Compatibility Files",
            EUI,
            1,
            "(3a) VP - EUI Compatibility Files",
            &[VP][..],
            &[][..],
        ),
        (
            "Quest Log (v 2.9)",
            QUEST_LOG,
            29,
            "[COLOR_POSITIVE_TEXT]Quest Log[ENDCOLOR]",
            &[][..],
            &[][..],
        ),
        (
            "Old Balance Overhaul",
            OLD_OVERHAUL,
            3,
            "Old Balance Overhaul",
            &[][..],
            &[VP][..],
        ),
        ("Base Mod", BASE, 1, "Base Mod", &[][..], &[][..]),
        ("Addon Mod", ADDON, 1, "Addon Mod", &[BASE][..], &[][..]),
        (
            "Base Rival",
            BASE_RIVAL,
            1,
            "Base Rival",
            &[][..],
            &[BASE][..],
        ),
    ] {
        game.plant(
            &format!("MODS/{folder}/{folder}.modinfo"),
            &modinfo(id, version, name, needs, blocks),
        );
    }
    game
}

fn core_over(game: &GameFixture) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

fn ids(list: &[&str]) -> Vec<String> {
    let mut ids: Vec<String> = list.iter().map(|id| (*id).to_owned()).collect();
    ids.sort();
    ids
}

/// Every mod the game would list, by the name its Mods menu shows, sorted by it.
#[test]
fn the_list_is_the_mods_menus() {
    let game = game_with_mods();
    // Unpacked into a folder of its own, as downloads are: the game finds it at any depth.
    game.plant(
        "MODS/Trade_Scanner_v25/Trade Scanner (v 25)/Trade Scanner.modinfo",
        &modinfo(
            "1ad825a8-43cd-4dd7-b1a4-46b59627f58d",
            25,
            "Trade Scanner",
            &[],
            &[],
        ),
    );
    // Two versions of one mod: the newest is the one ticked.
    game.plant(
        "MODS/Quest Log (v 2.8)/Quest Log.modinfo",
        &modinfo(QUEST_LOG, 28, "Quest Log", &[], &[]),
    );
    game.plant("MODS/Not a mod/readme.txt", "no modinfo here");

    let list = LaunchList::of(&game.folders());

    let names: Vec<&str> = list
        .mods()
        .iter()
        .map(|listed| listed.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "(1) Community Patch",
            "(2) Vox Populi",
            "(3a) VP - EUI Compatibility Files",
            "Addon Mod",
            "Base Mod",
            "Base Rival",
            "Old Balance Overhaul",
            "Quest Log",
            "Trade Scanner",
        ]
    );
    // The player's own: Vox Populi's folders are the installer's, not a tick of theirs.
    let own: Vec<&str> = list.own_mods().map(|listed| listed.name.as_str()).collect();
    assert_eq!(
        own,
        [
            "Addon Mod",
            "Base Mod",
            "Base Rival",
            "Old Balance Overhaul",
            "Quest Log",
            "Trade Scanner"
        ]
    );
    let quest_log = list
        .mods()
        .iter()
        .find(|listed| listed.id == QUEST_LOG)
        .unwrap();
    assert_eq!(quest_log.version, 29);
    assert_eq!(quest_log.folder, "Quest Log (v 2.9)");
    assert!(!list.modpack_deployed());
}

/// Ticking a mod ticks what it needs; unticking one unticks what needs it. The installer's
/// own mods are never picks: they are ticked while installed.
#[test]
fn a_tick_brings_its_dependencies_and_an_untick_takes_its_dependents() {
    let game = game_with_mods();
    let list = LaunchList::of(&game.folders());

    let picks = list.tick(&[], ADDON);
    assert_eq!(picks, ids(&[BASE, ADDON]));
    let picks = list.tick(&picks, QUEST_LOG);
    assert_eq!(list.untick(&picks, BASE), ids(&[QUEST_LOG]));
    assert_eq!(list.untick(&picks, ADDON), ids(&[BASE, QUEST_LOG]));
}

/// Two mods where either blocks the other are never ticked together, and the one that cannot
/// be ticked says why. Vox Populi, installed, counts as ticked.
#[test]
fn a_blocked_mod_cannot_be_ticked_and_says_why() {
    let game = game_with_mods();
    let list = LaunchList::of(&game.folders());

    assert_eq!(
        list.why_not(&[], OLD_OVERHAUL).as_deref(),
        Some("cannot run beside (2) Vox Populi")
    );
    let picks = list.tick(&[], BASE);
    assert_eq!(
        list.why_not(&picks, BASE_RIVAL).as_deref(),
        Some("cannot run beside Base Mod, which is ticked")
    );
    assert_eq!(list.tick(&picks, BASE_RIVAL), picks);
    // Blocking works both ways, and through what a mod needs.
    let picks = list.tick(&[], BASE_RIVAL);
    assert_eq!(
        list.why_not(&picks, ADDON).as_deref(),
        Some("needs Base Mod, which cannot run beside Base Rival")
    );
}

/// A mod whose dependency is not in the MODS folder cannot be ticked.
#[test]
fn a_mod_whose_dependency_is_missing_cannot_be_ticked() {
    let game = game_with_mods();
    game.plant(
        "MODS/Needs Something/Needs Something.modinfo",
        &modinfo(
            "99999999-0000-0000-0000-000000000001",
            1,
            "Needs Something",
            &["99999999-0000-0000-0000-000000000002"],
            &[],
        ),
    );
    let list = LaunchList::of(&game.folders());

    assert_eq!(
        list.why_not(&[], "99999999-0000-0000-0000-000000000001")
            .as_deref(),
        Some(
            "needs title of 99999999-0000-0000-0000-000000000002, which is not in your MODS folder"
        )
    );
}

/// A deployed Modpack loads its mods without the Mods menu, so with one installed a Launch
/// ticks nothing there: ticked as well, they would load twice.
#[test]
fn with_a_modpack_launch_ticks_nothing() {
    let game = game_with_mods();
    for (folder, id, version) in [("(1) Community Patch", CP, 152), ("(2) Vox Populi", VP, 17)] {
        game.plant(
            &format!("DLC/VP_MODPACK/Mods/{folder}/{folder}.modinfo"),
            &modinfo(id, version, folder, &[], &[]),
        );
    }
    let list = LaunchList::of(&game.folders());

    assert!(list.modpack_deployed());
    assert!(list.ticks(&ids(&[QUEST_LOG])).ticks.is_empty());
}

/// Launch writes exactly the picks and the installed Vox Populi, with the versions in MODS,
/// into the game's mods database: ticked rows the game wrote keep their row, a mod it has not
/// registered gets one, and every other tick goes.
#[test]
fn launch_ticks_exactly_the_picks() {
    let game = game_with_mods();
    game.plant(
        "cache/Civ5ModsDatabase.db",
        &format!("{CP} 152 0\n{VP} 16 1\n{QUEST_LOG} 29 0\n{OLD_OVERHAUL} 3 1\n"),
    );
    let core = core_over(&game);
    let list = LaunchList::of(&game.folders());
    let picks = list.tick(&[], QUEST_LOG);

    let outcome = core
        .write_launch_ticks(&game.folders(), &list, &picks)
        .unwrap();

    let tick = |id: &str, version| ModTick {
        id: id.to_owned(),
        version,
    };
    assert_eq!(
        outcome.written.ticked,
        [
            tick(VP, 17),
            tick(QUEST_LOG, 29),
            tick(CP, 152),
            tick(EUI, 1)
        ]
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
    );
    // Vox Populi's new version and the EUI files are not registered yet; the old version's
    // row is unticked.
    assert_eq!(outcome.written.registered, [tick(EUI, 1), tick(VP, 17)]);
    assert_eq!(
        game.read("cache/Civ5ModsDatabase.db"),
        format!(
            "{CP} 152 1\n{VP} 16 0\n{QUEST_LOG} 29 1\n{OLD_OVERHAUL} 3 0\n{EUI} 1 1\n{VP} 17 1\n"
        )
    );
    assert_eq!(
        core.game_ticks(&game.folders()),
        Some(ids(&[CP, VP, EUI, QUEST_LOG]))
    );
}

/// Picks go stale between runs: a ticked mod deleted, or one whose need went. Launch ticks
/// what still holds together and says what it left out.
#[test]
fn stale_picks_are_left_out_and_named() {
    let game = game_with_mods();
    let list = LaunchList::of(&game.folders());
    let picks = list.tick(&[], ADDON);
    std::fs::remove_dir_all(game.game_root().join("MODS/Base Mod")).unwrap();
    let list = LaunchList::of(&game.folders());

    let ticks = list.ticks(&picks);

    assert!(
        ticks.ticks.iter().all(|tick| tick.id != ADDON),
        "{ticks:#?}"
    );
    assert_eq!(
        ticks.dropped,
        ["Addon Mod: needs title of aaaaaaaa-0000-0000-0000-000000000001, which is not ticked"]
    );
}

/// With no mods database - a cleared cache - the game has nothing ticked to start from.
#[test]
fn without_a_mods_database_the_game_has_no_ticks() {
    let game = game_with_mods();
    assert_eq!(core_over(&game).game_ticks(&game.folders()), None);
}

/// A Mods Deployment names the mods it put in MODS, for the Launch Picks. (A Modpack
/// Deployment puts none there: its mods are inside the pack.)
#[test]
fn a_mods_deployment_names_what_to_tick() {
    let configuration = |install_mode: InstallMode| InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: miniature_repo(),
        },
        flavor: Flavor::CommunityPatch,
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        opening_movie: civ5vp_core::OpeningMovie::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
    };
    let game = GameFixture::new();
    let core = core_over(&game);
    let plan = core
        .plan(&configuration(InstallMode::Mods), &game.folders())
        .unwrap();
    let outcome = core.execute(&plan, &ProgressReporter::silent()).unwrap();
    assert_eq!(outcome.mods_to_tick(), [CP]);
}
