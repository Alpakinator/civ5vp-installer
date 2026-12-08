//! A modpack's code leaves the game's language out (owner, 2026-12-08): the same pack built in a
//! game in English and in one in Polish has one code, and a recipe says the language beside it.
//! What the pack does in a game still counts in the code.

mod support;

use std::fs;

use civ5vp_core::{Core, ModpackCode, differing_files, modpack_code};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

/// A game in `language` with a built pack: the gameplay dump, the text dump in that language,
/// and the empty stand-ins of the game's own files - its text file named after the language.
fn game_in(language: &str, own_text_file: &str, text: &str) -> GameFixture {
    let game = GameFixture::new();
    game.plant("config.ini", &format!("[Game]\nLanguage = {language}\nAudioLanguage = en_US\n"));
    game.plant("DLC/VP_MODPACK/VP_MODPACK.Civ5Pkg", "<Civ5Package/>");
    game.plant("DLC/VP_MODPACK/Override/CIV5Units.xml", "<GameData><Units/></GameData>");
    game.plant(
        "DLC/VP_MODPACK/Override/CIV5Units_Mongol.xml",
        &format!("<GameData><Language_{language}>{text}</Language_{language}></GameData>"),
    );
    game.plant("DLC/VP_MODPACK/Override/CIV5GameTextInfos.xml", "");
    game.plant(&format!("DLC/VP_MODPACK/Override/{own_text_file}"), "");
    game
}

fn english() -> GameFixture {
    game_in("en_US", "English.xml", "<Row Tag=\"TXT_KEY_CITY\"><Text>City</Text></Row>")
}

fn polish() -> GameFixture {
    game_in("pl_PL", "Polish.xml", "<Row Tag=\"TXT_KEY_CITY\"><Text>Miasto</Text></Row>")
}

fn code(game: &GameFixture) -> ModpackCode {
    modpack_code(&game.folders()).expect("a pack is built")
}

#[test]
fn a_pack_built_in_two_languages_has_one_code() {
    let (english, polish) = (code(&english()), code(&polish()));
    assert_eq!(english.code, polish.code);
    assert_eq!(english.language.as_deref(), Some("en_US"));
    assert_eq!(polish.language.as_deref(), Some("pl_PL"));
    assert!(differing_files(&english, &polish).is_empty(), "the text is not why codes differ");
    // Every file is still listed, for a recipe and for naming what differs.
    assert!(english.files.iter().any(|(path, _)| path == "Override/CIV5Units_Mongol.xml"));
}

#[test]
fn what_the_pack_does_in_a_game_still_counts() {
    let base = code(&english());

    let other_rules = english();
    other_rules.plant("DLC/VP_MODPACK/Override/CIV5Units.xml", "<GameData><Units><Row/></Units></GameData>");
    let changed = code(&other_rules);
    assert_ne!(base.code, changed.code);
    assert_eq!(differing_files(&base, &changed), vec!["Override/CIV5Units.xml".to_owned()]);

    // Only the empty stand-ins directly in Override are left out: an empty file anywhere else
    // is part of what the pack does.
    let empty_elsewhere = english();
    empty_elsewhere.plant("DLC/VP_MODPACK/UI/Empty.lua", "");
    assert_ne!(base.code, code(&empty_elsewhere).code);

    let filled_override = english();
    filled_override.plant("DLC/VP_MODPACK/Override/English.xml", "<GameData/>");
    assert_ne!(base.code, code(&filled_override).code);
}

/// Open a recipe of `english` in `polish`, its `modpack.txt` ending with `extra` lines.
fn open_in_polish(shared_code: &str, extra: &str) -> civ5vp_core::SharedModpack {
    let (sender, friend) = (english(), polish());
    let shared = friend.work_dir().join("shared");
    fs::create_dir_all(&shared).unwrap();
    fs::write(
        shared.join("modpack.txt"),
        format!(
            "format = 1\ncode = {shared_code}\nsource = upstream-cache\n\
             version = release:Release-5.5\nflavor = own-mods-only\nforty-three-civs = off\n\
             build-configuration = release\ninstall-mode = modpack\nluajit = off\n\
             menu-theme-silent = off\ndll-source = shipped-when-current\npatch64 = off\n{extra}"
        ),
    )
    .unwrap();
    let listing: String =
        code(&sender).files.iter().map(|(path, hash)| format!("{hash}  {path}\n")).collect();
    fs::write(shared.join("files.txt"), listing).unwrap();
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        friend.work_dir(),
    );
    core.take_shared_modpack(&shared, &friend.folders()).unwrap()
}

#[test]
fn a_recipe_from_a_game_in_another_language_expects_this_code_and_says_the_languages() {
    let opened = open_in_polish("0000-0000", "language = en_US\n");
    assert_eq!(opened.expected.code, code(&polish()).code);
    assert_eq!(opened.language_difference, Some(("en_US".to_owned(), "pl_PL".to_owned())));
}

/// A recipe from 1.2.0 has no language line, and its code line counts every file: the code
/// is worked out from its files' list instead, as this launcher works out its own.
#[test]
fn a_recipe_from_an_older_launcher_expects_this_code_too() {
    let opened = open_in_polish("ABCD-1234", "");
    assert_eq!(opened.expected.code, code(&polish()).code);
    assert_eq!(opened.language_difference, None);
}

#[test]
fn a_recipe_from_a_game_in_the_same_language_says_nothing_of_it() {
    let opened = open_in_polish("0000-0000", "language = PL_PL\n");
    assert_eq!(opened.language_difference, None);
}
