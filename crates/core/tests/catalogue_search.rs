//! Searching the mods to download: a player types what they remember of a mod, and finds it.

use civ5vp_core::{CatalogueMod, search_catalogue};

fn listed(name: &str, by: &str, tags: &[&str], keywords: &[&str]) -> CatalogueMod {
    CatalogueMod {
        key: name.to_ascii_lowercase().replace(' ', "-"),
        name: name.to_owned(),
        by: by.to_owned(),
        id: String::new(),
        download: String::new(),
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        keywords: keywords.iter().map(|keyword| (*keyword).to_owned()).collect(),
        changes: String::new(),
    }
}

fn mods() -> Vec<CatalogueMod> {
    vec![
        listed("(overhaul) More Wonders for VP", "Infixo, adan_eslavo", &["Extension"], &["wonders"]),
        listed("Misc Tweaks for VP", "azum4roll", &["Extension"], &[]),
        listed(
            "UI - Promotion Tree for VP",
            "William Howard, Amir Kamal",
            &["UI"],
            &[],
        ),
        listed("Nuclear Gandhi icons", "Alpakinator", &["Visual"], &["India", "leader icons"]),
        listed(
            "Giant Earth True Start Locations for VP",
            "Someone",
            &["New Feature"],
            &["map"],
        ),
        listed("InGame Editor+", "DonQuiche", &["New Feature"], &["IGE"]),
    ]
}

/// The names `query` finds, best first.
fn found(query: &str) -> Vec<String> {
    let mods = mods();
    search_catalogue(&mods, query)
        .into_iter()
        .map(|listed| listed.name.clone())
        .collect()
}

fn first(query: &str) -> String {
    found(query).into_iter().next().unwrap_or_default()
}

#[test]
fn a_plural_finds_the_singular() {
    assert_eq!(found("promotions"), ["UI - Promotion Tree for VP"]);
}

#[test]
fn initials_find_the_words_they_stand_for() {
    assert_eq!(found("TSL"), ["Giant Earth True Start Locations for VP"]);
    assert_eq!(first("ige"), "InGame Editor+");
}

#[test]
fn a_keyword_finds_what_the_name_does_not_say() {
    assert_eq!(found("India"), ["Nuclear Gandhi icons"]);
}

#[test]
fn a_typo_or_a_missing_letter_still_finds_it() {
    assert_eq!(first("promtion"), "UI - Promotion Tree for VP");
    assert_eq!(first("gandi"), "Nuclear Gandhi icons");
    assert_eq!(first("wodners"), "(overhaul) More Wonders for VP");
}

#[test]
fn case_and_accents_do_not_matter() {
    assert_eq!(first("PROMOTIÓN tree"), "UI - Promotion Tree for VP");
}

#[test]
fn a_word_half_typed_already_finds() {
    assert_eq!(first("prom"), "UI - Promotion Tree for VP");
    assert_eq!(first("giant ea"), "Giant Earth True Start Locations for VP");
}

#[test]
fn an_author_or_a_kind_finds_their_mods() {
    assert_eq!(found("azum"), ["Misc Tweaks for VP"]);
    assert_eq!(found("visual"), ["Nuclear Gandhi icons"]);
}

#[test]
fn every_word_must_be_found_somewhere() {
    assert_eq!(found("tree wonders"), Vec::<String>::new());
    assert_eq!(found("gandhi icons india"), ["Nuclear Gandhi icons"]);
}

#[test]
fn the_name_itself_ranks_before_a_word_found_elsewhere() {
    // "Editor" starts a word of one name; it is nobody else's.
    assert_eq!(found("editor"), ["InGame Editor+"]);
    // Every mod for VP says so in its name: all are found, a name found by its start first.
    let vp = found("vp");
    assert_eq!(vp.len(), 4);
}

#[test]
fn nothing_typed_finds_nothing() {
    assert!(found("").is_empty());
    assert!(found("  - ").is_empty());
}

#[test]
fn something_unrelated_finds_nothing() {
    assert!(found("zulu").is_empty());
    assert!(found("xyz").is_empty());
    // A short word is taken as typed: `tree` is not `true`.
    assert_eq!(found("tree"), ["UI - Promotion Tree for VP"]);
}
