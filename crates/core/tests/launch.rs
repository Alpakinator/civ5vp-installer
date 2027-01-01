//! Launch (ticket 25): the mods a Launch can tick, the Mods menu's rules for ticking them, and
//! the ticks written into the game's mods database.
//!
//! The database is faked by [`FixtureModpackAssembler`] as text, one row per line
//! (`<id> <version> <enabled>`); the real SQLite writer has its own tests in the modpack crate.

mod support;

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Flavor, FortyThreeCivs, InstallConfiguration, InstallMode,
    InstallationSource, LaunchList, LuaJitEngine, ModDetails, ModTick, ProgressReporter,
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
/// A mod whose version is no whole number is listed, at the version the game files it under:
/// the whole number it starts with (a player's report, 2026-12-07: "(7a) VP Events Overhaul",
/// `version="4.1"`, was in the Mods menu and not on the page; a test game registered it as 4).
#[test]
fn a_mod_versioned_4_1_is_listed_as_the_game_files_it() {
    let game = game_with_mods();
    game.plant(
        "MODS/7aEventsOverhaul/(7a) VP Events Overhaul (v 4.1).modinfo",
        &modinfo("f3556ed1-01ec-41b2-99a1-967a52783cc3", 4, "(7a) VP Events Overhaul", &[], &[])
            .replacen("version=\"4\"", "version=\"4.1\"", 1),
    );
    let list = LaunchList::of(&game.folders());
    let listed = list
        .mods()
        .iter()
        .find(|listed| listed.id == "f3556ed1-01ec-41b2-99a1-967a52783cc3")
        .expect("the mod is listed");
    assert_eq!(listed.version, 4);
}

/// Two builds of one mod under one ID and version - Even More Resources and its build for
/// Unique City States, both version 15 (a player's report, 2026-12-09): the list shows one, as
/// the game can tell them apart no better, and that one says where the other is. A second copy
/// that is the same mod, and an older version, say nothing.
#[test]
fn a_mod_of_the_same_id_and_version_elsewhere_is_said_under_the_one_listed() {
    let game = game_with_mods();
    let emr = "8e54eb87-31e8-4fcd-aafe-ede055b463d0";
    let plain = modinfo(emr, 15, "Even More Resources for Vox Populi", &[], &[]);
    let ucs = modinfo(emr, 15, "Even More Resources for Vox Populi - UCS", &[], &[]);
    game.plant("MODS/(overhaul) Even More Resources (v 15)/EMR.modinfo", &plain);
    game.plant("MODS/Even More Resources UCS (v 15)/EMR.modinfo", &ucs);
    game.plant("MODS/Even More Resources (v 8)/EMR.modinfo", &modinfo(emr, 8, "Even More Resources for Vox Populi", &[], &[]));
    let copied = modinfo("0c0d7b8e-5f5e-4f0e-9d7e-3f2a1b0c9d8e", 2, "Copied Mod", &[], &[]);
    game.plant("MODS/Copied Mod/Copied Mod.modinfo", &copied);
    game.plant("MODS/Copied Mod (1)/Copied Mod.modinfo", &copied);

    let list = LaunchList::of(&game.folders());

    let listed: Vec<&civ5vp_core::LaunchMod> =
        list.mods().iter().filter(|listed| listed.id == emr).collect();
    assert_eq!(listed.len(), 1);
    let (shown, other) = if listed[0].folder == "Even More Resources UCS (v 15)" {
        ("Even More Resources UCS (v 15)", "(overhaul) Even More Resources (v 15)")
    } else {
        ("(overhaul) Even More Resources (v 15)", "Even More Resources UCS (v 15)")
    };
    assert_eq!(listed[0].folder, shown);
    assert_eq!(
        listed[0].same_id_note().as_deref(),
        Some(
            format!(
                "\"{other}\" has this mod's ID and version 15 too, with other files. The game \
                 knows a mod by these alone and cannot tell them apart, and this list and a \
                 modpack use \"{shown}\". Remove the one you do not want from the MODS folder."
            )
            .as_str()
        )
    );
    assert!(list.mods().iter().filter(|listed| listed.id != emr).all(|listed| listed.same_id_note().is_none()));
}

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
        Some("it cannot run beside (2) Vox Populi")
    );
    let picks = list.tick(&[], BASE);
    assert_eq!(
        list.why_not(&picks, BASE_RIVAL).as_deref(),
        Some("it cannot run beside Base Mod, which is ticked")
    );
    assert_eq!(list.tick(&picks, BASE_RIVAL), picks);
    // Blocking works both ways, and through what a mod needs.
    let picks = list.tick(&[], BASE_RIVAL);
    assert_eq!(
        list.why_not(&picks, ADDON).as_deref(),
        Some("it needs Base Mod, which cannot run beside Base Rival")
    );
}

/// A mod can block some versions of another: the rest run beside it (issue 6, where a mod blocks
/// versions 0 to 5 of a civilization and the player has its version 7). Both limits are blocked.
#[test]
fn a_mod_runs_beside_the_versions_of_another_that_are_not_blocked() {
    for (version, limits, blocked) in [
        (7, r#"minversion="0" maxversion="5""#, false),
        (5, r#"minversion="0" maxversion="5""#, true),
        (4, r#"minversion="5" maxversion="999""#, false),
        (5, r#"minversion="5" maxversion="999""#, true),
        (7, r#"minversion="8""#, false),
        (7, r#"maxversion="5""#, false),
        (7, r#"minversion="" maxversion="any""#, true),
        (1000, "", true),
    ] {
        let game = GameFixture::in_a_proton_prefix();
        game.plant("MODS/Tibet/Tibet.modinfo", &modinfo(BASE, version, "Tibet", &[], &[]));
        let blocker = modinfo(BASE_RIVAL, 1, "Unique Components", &[], &[BASE])
            .replace("title=", &format!("{limits} title="));
        game.plant("MODS/Components/Components.modinfo", &blocker);
        let list = LaunchList::of(&game.folders());

        for (ticked, other) in [(BASE_RIVAL, BASE), (BASE, BASE_RIVAL)] {
            let picks = list.tick(&[], ticked);
            let why_not = list.why_not(&picks, other);
            assert_eq!(why_not.is_some(), blocked, "{version}, {limits}: {why_not:?}");
        }
        let started = list.ticks(&ids(&[BASE, BASE_RIVAL])).ticks.len();
        assert_eq!(started, if blocked { 1 } else { 2 }, "{version}, {limits}");
    }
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
            "it needs title of 99999999-0000-0000-0000-000000000002, which is not in the MODS folder"
        )
    );
}

/// Before the first install Vox Populi is not there yet. A mod that needs it can be ticked, since
/// the install brings it, but not where the install would not.
#[test]
fn a_mod_that_needs_what_the_install_brings_can_be_ticked_before_it() {
    const GLUE: &str = "99999999-0000-0000-0000-000000000001";
    let game = GameFixture::in_a_proton_prefix();
    game.plant("MODS/Glue/Glue.modinfo", &modinfo(GLUE, 1, "Glue", &[VP], &[]));
    let mut list = LaunchList::of(&game.folders());
    assert!(list.why_not(&[], GLUE).is_some());

    let mut chosen = InstallConfiguration {
        source: InstallationSource::unchosen(),
        flavor: Flavor::VoxPopuli { eui: civ5vp_core::Eui::Enabled },
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::newest(),
    };
    list.expect_from(&chosen);
    assert_eq!(list.why_not(&[], GLUE), None);
    assert_eq!(list.tick(&[], GLUE), [GLUE]);

    chosen.flavor = Flavor::CommunityPatch;
    list.expect_from(&chosen);
    assert!(list.why_not(&[], GLUE).is_some());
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

const FOR_VP: &str = "cccccccc-0000-0000-0000-000000000001";

/// [`game_with_mods`] with a Modpack deployed: the Community Patch and Vox Populi in it, and
/// the player's Quest Log baked in. In MODS beside them, a mod that needs Vox Populi.
fn game_with_a_modpack() -> GameFixture {
    let game = game_with_mods();
    for (folder, id, version) in [
        ("(1) Community Patch", CP, 152),
        ("(2) Vox Populi", VP, 17),
        ("Quest Log (v 2.9)", QUEST_LOG, 29),
    ] {
        game.plant(
            &format!("DLC/VP_MODPACK/Mods/{folder}/{folder}.modinfo"),
            &modinfo(id, version, folder, &[], &[]),
        );
    }
    game.plant(
        "MODS/For VP/For VP.modinfo",
        &modinfo(FOR_VP, 1, "For VP", &[VP], &[]),
    );
    game
}

/// With a Modpack, Play unticks in the Mods menu only what the pack holds - ticked as well, it
/// loads twice; every other tick is the player's, made in the game for a mod outside the pack,
/// and stays (a player's report: the launcher "keeps overwriting" Really Advanced Setup, ticked
/// in the Mods menu beside the pack as players advise). That includes a mod that needs one the
/// pack holds: what the game does with it is what it does without the launcher. The mods the
/// installer deploys itself count as held even where the pack has none of them: the EUI files
/// here.
///
/// The mods handed over to be put in folder order are every listed mod the pack does not hold,
/// ticked or not, each by its folder as the game spells it: the write orders those still ticked.
#[test]
fn with_a_modpack_play_unticks_only_what_the_pack_holds() {
    let game = game_with_a_modpack();
    game.plant(
        MODS_DATABASE,
        &format!(
            "{CP} 152 1\n{VP} 17 1\n{EUI} 1 1\n{QUEST_LOG} 29 1\n{BASE} 1 1\n{ADDON} 1 1\n\
             {FOR_VP} 1 1\n{OLD_OVERHAUL} 3 0\n"
        ),
    );
    let assembler = FixtureModpackAssembler::ignored();
    let kept = assembler.kept();
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(assembler),
        game.work_dir(),
    );
    let list = LaunchList::of(&game.folders());
    // Said before Play: what it will leave, by the names the Mods menu shows.
    assert_eq!(
        core.ticked_outside_the_modpack(&game.folders(), &list),
        ["Addon Mod", "Base Mod", "For VP"]
    );

    let outcome = core
        .write_launch_ticks(&game.folders(), &list, &ids(&[QUEST_LOG]))
        .unwrap();

    assert!(outcome.ticks.ticks.is_empty(), "nothing is ticked: the pack loads by itself");
    assert_eq!(outcome.unticked, ids(&[CP, VP, EUI, QUEST_LOG]));
    let tick = |id: &str| ModTick {
        id: id.to_owned(),
        version: 1,
    };
    assert_eq!(outcome.written.ticked, [tick(BASE), tick(ADDON), tick(FOR_VP)]);
    assert!(outcome.written.registered.is_empty());
    // Vox Populi and the baked Quest Log unticked; Base Mod, Addon Mod and For VP as the game
    // had them.
    assert_eq!(
        game.read(MODS_DATABASE),
        format!(
            "{CP} 152 0\n{VP} 17 0\n{EUI} 1 0\n{QUEST_LOG} 29 0\n{BASE} 1 1\n{ADDON} 1 1\n\
             {FOR_VP} 1 1\n{OLD_OVERHAUL} 3 0\n"
        )
    );
    assert_eq!(
        core.ticked_outside_the_modpack(&game.folders(), &list),
        ["Addon Mod", "Base Mod", "For VP"]
    );
    // As the game spells the folder: under Proton the prefix shows it below `C:\`, on Windows it
    // is where it lies.
    let mods = if cfg!(windows) {
        game.game_root().join("MODS").to_string_lossy().replace('/', "\\")
    } else {
        r"C:\users\steamuser\game\MODS".to_owned()
    };
    let in_folder = |id: &str, folder: &str| (id.to_owned(), format!(r"{mods}\{folder}"));
    assert_eq!(
        *kept.lock().unwrap(),
        [
            in_folder(ADDON, "Addon Mod"),
            in_folder(BASE, "Base Mod"),
            in_folder(BASE_RIVAL, "Base Rival"),
            in_folder(FOR_VP, "For VP"),
            in_folder(OLD_OVERHAUL, "Old Balance Overhaul"),
        ]
    );

    // Without the pack, Play is as before: exactly the picks and Vox Populi, every other
    // tick gone.
    std::fs::remove_dir_all(game.game_root().join("DLC/VP_MODPACK")).unwrap();
    let list = LaunchList::of(&game.folders());
    assert!(core.ticked_outside_the_modpack(&game.folders(), &list).is_empty());
    let outcome = core
        .write_launch_ticks(&game.folders(), &list, &ids(&[QUEST_LOG]))
        .unwrap();
    assert!(outcome.unticked.is_empty());
    assert_eq!(
        game.read(MODS_DATABASE),
        format!(
            "{CP} 152 1\n{VP} 17 1\n{EUI} 1 1\n{QUEST_LOG} 29 1\n{BASE} 1 0\n{ADDON} 1 0\n\
             {FOR_VP} 1 0\n{OLD_OVERHAUL} 3 0\n"
        )
    );
    assert_eq!(kept.lock().unwrap().len(), 5, "without a pack nothing is handed to untick_mods");
}

/// With a Modpack and no mods database - a cleared cache - Play has nothing to untick, and
/// makes no database: the game makes its own at its start.
#[test]
fn with_a_modpack_and_no_mods_database_play_writes_nothing() {
    let game = game_with_a_modpack();
    let core = core_over(&game);
    let list = LaunchList::of(&game.folders());

    let outcome = core
        .write_launch_ticks(&game.folders(), &list, &ids(&[QUEST_LOG]))
        .unwrap();

    assert_eq!(outcome, civ5vp_core::LaunchOutcome::default());
    assert!(!game.game_root().join(MODS_DATABASE).exists());
}

/// A mod ticked in the Mods menu beside a Modpack is not taken into the picks: they are what
/// the next pack holds, and it would go in unasked. Nor is it lost: Play leaves it ticked and
/// records that it ticked nothing, so with the pack taken out by hand - the Mods menu what is
/// played, the database the same - the tick is the player's, and joins the picks.
#[test]
fn a_mod_ticked_beside_a_modpack_stays_out_of_the_picks_and_is_not_lost() {
    let game = game_with_a_modpack();
    game.plant(MODS_DATABASE, &format!("{VP} 17 1\n{BASE} 1 1\n"));
    let core = core_over(&game);
    let list = LaunchList::of(&game.folders());
    let picks = ids(&[QUEST_LOG]);
    core.write_launch_ticks(&game.folders(), &list, &picks)
        .unwrap();

    assert_eq!(core.picks_from_the_game(&game.folders(), &list, &picks), None);
    assert_eq!(game.read(MODS_DATABASE), format!("{VP} 17 0\n{BASE} 1 1\n"));

    std::fs::remove_dir_all(game.game_root().join("DLC/VP_MODPACK")).unwrap();
    let list = LaunchList::of(&game.folders());
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        Some(ids(&[BASE, QUEST_LOG]))
    );
}

/// A player who never launched from the installer starts from what the game has ticked - but
/// with a Modpack deployed, from the player's mods it holds: a tick beside it is a mod loaded
/// outside it, and would go into the next pack unasked.
#[test]
fn the_first_picks_beside_a_modpack_are_what_it_holds() {
    let game = game_with_a_modpack();
    game.plant(MODS_DATABASE, &format!("{VP} 17 0\n{BASE} 1 1\n"));
    let core = core_over(&game);

    assert_eq!(core.first_picks(&game.folders()), Some(ids(&[QUEST_LOG])));

    std::fs::remove_dir_all(game.game_root().join("DLC/VP_MODPACK")).unwrap();
    assert_eq!(core.first_picks(&game.folders()), Some(ids(&[BASE])));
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
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    };
    let game = GameFixture::new();
    let core = core_over(&game);
    let plan = core
        .plan(&configuration(InstallMode::Mods), &game.folders())
        .unwrap();
    let outcome = core.execute(&plan, &ProgressReporter::silent()).unwrap();
    assert_eq!(outcome.mods_to_tick(), [CP]);
}

// ── Both ways: the game's Mods menu back into the picks ─────────────────────────────────────

const MODS_DATABASE: &str = "cache/Civ5ModsDatabase.db";

/// The game's Mods menu changed in place, as the game saves a tick or an untick: the same
/// database file, one mod's row rewritten.
fn tick_in_the_game(game: &GameFixture, id: &str, version: u32, ticked: bool) {
    let text = game.read(MODS_DATABASE);
    let row = |enabled: u8| format!("{id} {version} {enabled}");
    let changed = if text.contains(&row(u8::from(!ticked))) {
        text.replace(&row(u8::from(!ticked)), &row(u8::from(ticked)))
    } else {
        format!("{text}{}\n", row(u8::from(ticked)))
    };
    game.plant(MODS_DATABASE, &changed);
}

/// Quest Log picked and written, as a Play leaves it.
fn played_with_quest_log(game: &GameFixture, core: &Core) -> Vec<String> {
    let list = LaunchList::of(&game.folders());
    let picks = list.tick(&[], QUEST_LOG);
    core.write_launch_ticks(&game.folders(), &list, &picks)
        .unwrap();
    picks
}

/// A mod ticked in the game's own Mods menu is ticked here too: the game never ticks one by
/// itself, so a tick there is always the player's.
#[test]
fn a_mod_ticked_in_the_games_menu_is_ticked_here() {
    let game = game_with_mods();
    let core = core_over(&game);
    let picks = played_with_quest_log(&game, &core);
    tick_in_the_game(&game, BASE, 1, true);

    let list = LaunchList::of(&game.folders());
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        Some(ids(&[BASE, QUEST_LOG]))
    );
}

/// A mod unticked there, in the database the installer wrote, is unticked here too.
#[test]
fn a_mod_unticked_in_the_games_menu_is_unticked_here() {
    let game = game_with_mods();
    let core = core_over(&game);
    let picks = played_with_quest_log(&game, &core);
    tick_in_the_game(&game, QUEST_LOG, 29, false);

    let list = LaunchList::of(&game.folders());
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        Some(Vec::new())
    );
}

/// A cleared cache takes the game's ticks with it, and the game starts a new database with
/// nothing ticked. Neither unticks anything here: the picks are the safe copy.
#[test]
fn a_cleared_cache_unticks_nothing_here() {
    let game = game_with_mods();
    let core = core_over(&game);
    let picks = played_with_quest_log(&game, &core);
    let list = LaunchList::of(&game.folders());

    std::fs::remove_file(game.game_root().join(MODS_DATABASE)).unwrap();
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        None
    );

    // The game's fresh scan: every mod there, none ticked - a new file.
    game.plant(
        MODS_DATABASE,
        &format!("{CP} 152 0\n{VP} 17 0\n{EUI} 1 0\n{QUEST_LOG} 29 0\n{BASE} 1 0\n"),
    );
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        None
    );
}

/// A database the game emptied without replacing the file - or a new one Windows gave the old
/// one's creation time, as it does for a file made within seconds of one deleted under the same
/// name - looks like the file the installer wrote. What is in it says otherwise: nothing the
/// write ticked is ticked, the installer's own mods included, and a player unticking their
/// mods in the Mods menu leaves those. The picks stand.
#[test]
fn a_database_started_over_in_the_same_file_unticks_nothing_here() {
    let game = game_with_mods();
    let core = core_over(&game);
    let picks = played_with_quest_log(&game, &core);
    let list = LaunchList::of(&game.folders());

    game.plant(
        MODS_DATABASE,
        &format!("{CP} 152 0\n{VP} 17 0\n{EUI} 1 0\n{QUEST_LOG} 29 0\n{BASE} 1 0\n"),
    );
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        None
    );

    // In that new database a tick is still the player's, and joins the picks.
    tick_in_the_game(&game, BASE, 1, true);
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        Some(ids(&[BASE, QUEST_LOG]))
    );
}

/// The game scans a mod again when its files change - an update - and unticks it. That untick
/// is the game's, not the player's, and leaves the pick.
#[test]
fn a_mod_the_game_scanned_again_stays_ticked_here() {
    let game = game_with_mods();
    let core = core_over(&game);
    let picks = played_with_quest_log(&game, &core);
    // The update: Quest Log's files newer than the write.
    std::thread::sleep(std::time::Duration::from_millis(20));
    game.plant(
        "MODS/Quest Log (v 2.9)/Quest Log (v 2.9).modinfo",
        &modinfo(QUEST_LOG, 29, "Quest Log", &[], &[]),
    );
    tick_in_the_game(&game, QUEST_LOG, 29, false);

    let list = LaunchList::of(&game.folders());
    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        None
    );
}

/// Before the installer has written anything - a first start, or picks from an older
/// installer - nothing vouches for an untick, so only ticks are taken.
#[test]
fn without_a_write_only_ticks_are_taken() {
    let game = game_with_mods();
    game.plant(MODS_DATABASE, &format!("{QUEST_LOG} 29 0\n{BASE} 1 1\n"));
    let core = core_over(&game);
    let list = LaunchList::of(&game.folders());

    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &ids(&[QUEST_LOG])),
        Some(ids(&[BASE, QUEST_LOG]))
    );
}

/// The installer's own mods are ticked whatever the menu says, and a pick the write itself
/// left unticked - one that cannot run beside Vox Populi - is not the player's untick.
#[test]
fn the_installers_mods_and_refused_picks_are_left_alone() {
    let game = game_with_mods();
    let core = core_over(&game);
    let list = LaunchList::of(&game.folders());
    let picks = ids(&[OLD_OVERHAUL, QUEST_LOG]);
    core.write_launch_ticks(&game.folders(), &list, &picks)
        .unwrap();
    tick_in_the_game(&game, VP, 17, false);

    assert_eq!(
        core.picks_from_the_game(&game.folders(), &list, &picks),
        None
    );
}

/// With a Modpack deployed the Mods menu is not what is played: nothing is taken from it.
#[test]
fn with_a_modpack_nothing_is_taken_from_the_menu() {
    let game = game_with_mods();
    game.plant(
        "DLC/VP_MODPACK/Mods/Quest Log/Quest Log.modinfo",
        &modinfo(QUEST_LOG, 29, "Quest Log", &[], &[]),
    );
    game.plant(MODS_DATABASE, &format!("{BASE} 1 1\n"));
    let core = core_over(&game);
    let list = LaunchList::of(&game.folders());

    assert_eq!(core.picks_from_the_game(&game.folders(), &list, &[]), None);
}

/// Outside Play the ticked rows are put in the order the game loads them too (ADR-0019), from
/// the database in the cache of the game - but not with a Modpack deployed, where the Mods menu
/// is not what is played. The order itself is the SQLite writer's, tested in the modpack crate.
#[test]
fn the_ticks_are_put_in_order_but_not_beside_a_modpack() {
    let game = game_with_mods();
    let core = core_over(&game);
    assert!(
        !core
            .order_the_game_ticks(&game.folders(), &LaunchList::of(&game.folders()))
            .unwrap()
    );
    game.plant(MODS_DATABASE, &format!("{BASE} 1 1\n"));
    assert!(
        core.order_the_game_ticks(&game.folders(), &LaunchList::of(&game.folders()))
            .unwrap()
    );

    game.plant(
        "DLC/VP_MODPACK/Mods/Quest Log/Quest Log.modinfo",
        &modinfo(QUEST_LOG, 29, "Quest Log", &[], &[]),
    );

    assert!(
        !core
            .order_the_game_ticks(&game.folders(), &LaunchList::of(&game.folders()))
            .unwrap()
    );
}

/// What the Mods menu shows beside a mod comes with it: its line, its description as the mod
/// wrote it, who made it, what it does to saves, and the mods it names.
#[test]
fn a_mod_brings_what_its_modinfo_says_of_it() {
    let game = GameFixture::in_a_proton_prefix();
    game.plant(
        "MODS/Squads/Squads.modinfo",
        &format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"{ADDON}\" version=\"1\">\n\
             <Properties>\n<Name>Squads</Name>\n\
             <Teaser>Control groups &amp; group movement</Teaser>\n\
             <Description>Moves groups.[NEWLINE][COLOR_GREEN]Management[ENDCOLOR] mode.</Description>\n\
             <Authors>Vern</Authors>\n<SpecialThanks>Gwennog</SpecialThanks>\n\
             <AffectsSavedGames>0</AffectsSavedGames>\n\
             <SupportsMultiplayer>1</SupportsMultiplayer>\n</Properties>\n\
             <Dependencies><Mod id=\"{CP}\" title=\"(1) Community Patch\" /></Dependencies>\n\
             <References><Mod id=\"{VP}\" title=\"(2) Vox Populi\" /></References>\n\
             <Blocks><Mod id=\"{BASE}\" title=\"Old Squads \" /></Blocks>\n</Mod>\n"
        ),
    );
    game.plant(
        "MODS/Plain/Plain.modinfo",
        &modinfo(BASE_RIVAL, 1, "Plain", &[], &[]),
    );

    let list = LaunchList::of(&game.folders());
    let details = |name: &str| {
        list.mods()
            .iter()
            .find(|listed| listed.name == name)
            .map(|listed| listed.details.clone())
    };

    assert_eq!(
        details("Squads"),
        Some(ModDetails {
            teaser: "Control groups & group movement".to_owned(),
            description: "Moves groups.[NEWLINE][COLOR_GREEN]Management[ENDCOLOR] mode."
                .to_owned(),
            authors: "Vern".to_owned(),
            special_thanks: "Gwennog".to_owned(),
            affects_saved_games: Some(false),
            supports_multiplayer: Some(true),
            needs: vec!["(1) Community Patch".to_owned()],
            works_with: vec!["(2) Vox Populi".to_owned()],
            blocks: vec!["Old Squads".to_owned()],
        })
    );
    // A mod that says nothing of itself has nothing to show.
    assert_eq!(details("Plain"), Some(ModDetails::default()));
}

/// A mod kept as a link in MODS - a developer's checkout, a mod on another drive - is a mod
/// like any other: the game follows the link, so the list does too, and a Play does not
/// untick it for not being seen.
#[cfg(unix)]
#[test]
fn a_linked_mod_folder_is_listed_and_ticked() {
    let game = game_with_mods();
    let elsewhere = tempfile::tempdir().unwrap();
    let linked = elsewhere.path().join("Linked Mod");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(
        linked.join("Linked Mod.modinfo"),
        modinfo(BASE_RIVAL, 7, "Linked Mod", &[], &[]),
    )
    .unwrap();
    std::fs::remove_dir_all(game.game_root().join("MODS/Base Rival")).unwrap();
    std::os::unix::fs::symlink(&linked, game.game_root().join("MODS/Linked Mod")).unwrap();
    // A link back up the tree must not send the scan round for ever.
    std::os::unix::fs::symlink(
        game.game_root().join("MODS"),
        linked.join("back to MODS"),
    )
    .unwrap();

    let list = LaunchList::of(&game.folders());
    let found = list.mods().iter().find(|listed| listed.name == "Linked Mod");
    assert_eq!(found.map(|listed| listed.folder.as_str()), Some("Linked Mod"));
}

/// A `.modinfo` that is no mod - without an ID or a version - is left out of the list, as the
/// game leaves it out of its Mods menu, and said with its path and why, for the log (owner,
/// 2026-12-09: a mod that does not show up should leave a clue).
#[test]
fn a_modinfo_that_is_no_mod_is_left_out_and_said() {
    let game = game_with_mods();
    game.plant(
        "MODS/No ID/No ID (v 1).modinfo",
        "<?xml version=\"1.0\"?>\n<Mod version=\"1\"><Properties><Name>No ID</Name></Properties></Mod>\n",
    );
    game.plant(
        "MODS/Packed/Inner/No Version.modinfo",
        "<Mod id=\"bbbbbbbb-0000-0000-0000-000000000001\"><Properties><Name>No Version</Name></Properties></Mod>\n",
    );
    let list = LaunchList::of(&game.folders());
    assert_eq!(
        list.skipped(),
        [
            "No ID/No ID (v 1).modinfo: it gives no mod ID (<Mod id=\"...\">)",
            "Packed/Inner/No Version.modinfo: it gives no version (<Mod version=\"...\">)",
        ]
    );
    assert!(list.mods().iter().any(|listed| listed.id == VP), "the rest is listed as before");
}

/// A Mod Group ticks its mods at once, each with what it needs, by the Mods menu's rules; one
/// that cannot be ticked is named with why. Unticking it leaves another ticked group whole,
/// what that one needs included (owner, 2026-12-11).
#[test]
fn a_mod_group_ticks_its_mods_and_unticking_it_leaves_the_others() {
    use civ5vp_core::{ModGroup, ModGroupMember};
    let game = game_with_mods();
    let list = LaunchList::of(&game.folders());
    let member = |id: &str| ModGroupMember {
        id: id.to_owned(),
        name: format!("name of {id}"),
    };
    let group = |name: &str, members: &[&str]| ModGroup {
        name: name.to_owned(),
        members: members.iter().map(|id| member(id)).collect(),
    };

    // Saved from the ticks: the player's own mods only, in the list's order.
    let picks = list.tick(&list.tick(&[], ADDON), QUEST_LOG);
    let saved = ModGroup::of_ticked("  Big | games ", &list, &picks);
    assert_eq!(saved.name, "Big games");
    assert_eq!(
        saved.members.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().len(),
        3
    );
    assert!(saved.is_on(&list, &picks));

    let quests = group("Quests", &[QUEST_LOG]);
    let addon = group("Addon", &[ADDON]);
    let (picks, refused) = addon.tick(&list, &[], false);
    assert_eq!(picks, ids(&[BASE, ADDON]), "what it needs comes with it");
    assert!(refused.is_empty());
    assert!(addon.is_on(&list, &picks));
    assert!(!quests.is_on(&list, &picks));

    // Two groups ticked, and one unticked: the other stays whole.
    let base = group("Base", &[BASE, QUEST_LOG]);
    let (picks, _) = quests.tick(&list, &picks, false);
    let groups = [quests.clone(), addon.clone(), base.clone()];
    assert!(base.is_on(&list, &picks));
    assert_eq!(
        base.untick(&list, &picks, &groups),
        ids(&[BASE, ADDON, QUEST_LOG]),
        "Base is what Addon needs, Quest Log is in Quests: both ticked groups stay whole"
    );
    assert_eq!(addon.untick(&list, &picks, &groups), ids(&[BASE, QUEST_LOG]));
    let alone = [base.clone()];
    assert_eq!(
        base.untick(&list, &picks, &alone),
        Vec::<String>::new(),
        "alone, it unticks its mods and what needs them"
    );

    // A member that cannot run beside what is ticked is named, the rest ticked.
    let rival = group("Rival", &[BASE_RIVAL, QUEST_LOG]);
    let (picks, refused) = rival.tick(&list, &ids(&[BASE]), false);
    assert_eq!(picks, ids(&[BASE, QUEST_LOG]));
    assert_eq!(
        refused,
        [(
            "Base Rival".to_owned(),
            "it cannot run beside Base Mod, which is ticked".to_owned()
        )]
    );
    assert!(!rival.is_on(&list, &picks));
    // For a Modpack, the pack's rules decide: everything is ticked.
    let (picks, refused) = rival.tick(&list, &ids(&[BASE]), true);
    assert_eq!(picks, ids(&[BASE, BASE_RIVAL, QUEST_LOG]));
    assert!(refused.is_empty());

    // A member not in the MODS folder is named, and does not keep the group unticked.
    let gone = group("Gone", &[QUEST_LOG, "99999999-0000-0000-0000-000000000009"]);
    assert_eq!(gone.missing(&list).len(), 1);
    assert!(gone.is_on(&list, &ids(&[QUEST_LOG])));
    let nothing = group("Nothing", &["99999999-0000-0000-0000-000000000009"]);
    assert!(!nothing.is_on(&list, &[]), "a group with nothing here is not ticked");
}
