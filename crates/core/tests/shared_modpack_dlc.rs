//! A shared modpack names the DLC of the game it was built in, and a friend's launcher says
//! which DLC differ (ADR-0038). A DLC the pack leaves out makes no difference to it (ADR-0039):
//! the Explorer's Map Pack, which Vox Populi blocks.

mod support;

use std::fs;

use civ5vp_core::{Core, DlcDifference};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

/// Open a shared modpack of `flavor` lines, built in a game with only `DLC_SP_Maps_2`, in a game
/// with all three map packs; what the launcher says differs.
fn opened_in_a_game_with_three_map_packs(flavor: &str) -> Option<DlcDifference> {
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
    core.take_shared_modpack(&shared, &game.folders())
        .unwrap()
        .dlc_difference
}

#[test]
fn the_map_pack_vox_populi_blocks_is_no_difference_to_a_vox_populi_pack() {
    assert_eq!(
        opened_in_a_game_with_three_map_packs("flavor = vox-populi\neui = on\n"),
        Some(DlcDifference {
            missing: Vec::new(),
            extra: vec!["DLC_SP_Maps_3".to_owned()],
        })
    );
}

#[test]
fn without_vox_populi_every_map_pack_is_a_difference() {
    assert_eq!(
        opened_in_a_game_with_three_map_packs("flavor = own-mods-only\n"),
        Some(DlcDifference {
            missing: Vec::new(),
            extra: vec!["DLC_SP_Maps".to_owned(), "DLC_SP_Maps_3".to_owned()],
        })
    );
}
