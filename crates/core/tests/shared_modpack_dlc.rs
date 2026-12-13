//! A shared modpack names the DLC of the game it was built in, and a friend's launcher says
//! which DLC differ (ADR-0038). The map packs make no difference to it (ADR-0045).

mod support;

use std::fs;

use civ5vp_core::{Core, DlcDifference};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

/// Open a shared modpack of `flavor` lines, built in a game with only `DLC_SP_Maps_2`, in a game
/// with all three map packs; what the launcher says differs.
fn opened_in_a_game_with_three_map_packs(flavor: &str) -> civ5vp_core::SharedModpack {
    let game = GameFixture::new();
    for map_pack in ["DLC_SP_Maps", "DLC_SP_Maps_2", "DLC_SP_Maps_3"] {
        game.plant(&format!("DLC/{map_pack}/{map_pack}.Civ5Pkg"), "<Civ5Package/>");
    }
    let shared = game.work_dir().join("shared");
    fs::create_dir_all(&shared).unwrap();
    fs::write(
        shared.join("modpack.txt"),
        format!(
            "format = 1\ncode = 1234-ABCD\nsource = upstream-cache\nversion = release:Release-5.5\n\
             {flavor}forty-three-civs = off\nbuild-configuration = release\n\
             install-mode = modpack\nluajit = off\nmenu-theme-silent = off\n\
             dll-source = shipped-when-current\npatch64 = off\ndlc = DLC_SP_Maps_2\n"
        ),
    )
    .unwrap();
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    core.take_shared_modpack(&shared, &game.folders()).unwrap()
}

/// No map pack makes a difference to the code, Vox Populi or not (ADR-0045): they are said
/// apart, for the maps only some players have.
#[test]
fn no_map_pack_is_a_dlc_difference() {
    for flavor in ["flavor = vox-populi\neui = on\n", "flavor = own-mods-only\n"] {
        let shared = opened_in_a_game_with_three_map_packs(flavor);
        assert_eq!(shared.dlc_difference, None, "{flavor}");
        assert_eq!(
            shared.map_pack_difference,
            Some(DlcDifference {
                missing: Vec::new(),
                extra: vec!["DLC_SP_Maps".to_owned(), "DLC_SP_Maps_3".to_owned()],
            }),
            "{flavor}"
        );
    }
}

fn a_modinfo(id: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"{id}\" version=\"2\">\n\
         <Properties><Name>Quest Log</Name></Properties>\n</Mod>\n"
    )
}

/// A shared mod the friend has under another folder's name is refused, naming that folder:
/// the page keeps one folder per mod, and where it kept the friend's the pack was built from
/// that one - not the shared, and not the same pack (found 2026-12-05). Nothing is copied.
#[test]
fn a_shared_mod_held_under_another_name_is_refused() {
    let game = GameFixture::new();
    let id = "aaaaaaaa-0000-0000-0000-00000000000b";
    let shared = game.work_dir().join("shared");
    fs::create_dir_all(shared.join("MODS/Quest Log (v 2)")).unwrap();
    fs::write(shared.join("MODS/Quest Log (v 2)/Quest Log.modinfo"), a_modinfo(id)).unwrap();
    fs::write(
        shared.join("modpack.txt"),
        "format = 1\ncode = 1234-ABCD\nsource = upstream-cache\nversion = release:Release-5.5\n\
         flavor = own-mods-only\nforty-three-civs = off\nbuild-configuration = release\n\
         install-mode = modpack\nluajit = off\nmenu-theme-silent = off\n\
         dll-source = shipped-when-current\npatch64 = off\nextra-mods = Quest Log (v 2)\n",
    )
    .unwrap();
    let folders = game.folders();
    let theirs = folders.mods.join("QuestLog");
    fs::create_dir_all(&theirs).unwrap();
    fs::write(theirs.join("Quest Log.modinfo"), a_modinfo(id)).unwrap();
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    let refused = core.take_shared_modpack(&shared, &folders).unwrap_err();
    assert!(refused.contains("\"QuestLog\""), "{refused}");
    assert!(!folders.mods.join("Quest Log (v 2)").exists(), "nothing copied");
}
