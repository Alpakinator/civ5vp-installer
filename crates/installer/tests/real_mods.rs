//! A real download of every mod of the catalogue (ADR-0028), through the wiring the shipped
//! binary uses, into a MODS folder of the test's own - never the player's.
//!
//! `#[ignore]`d: it downloads every mod twice. It proves what the fast suite cannot: that a
//! real download lands in MODS as a mod the game would list, under the name and version its
//! `.modinfo` gives, and that asked again with nothing new at its author's the installer says
//! so - two downloads of the same files compare as the same.
//!
//! ```bash
//! cargo test --release -p civ5vp-installer --test real_mods -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;

use civ5vp_core::{
    CatalogueOutcome, CatalogueStanding, GameFolders, LaunchList, ProgressReporter,
};
use civ5vp_installer::wiring;

#[test]
#[ignore = "downloads every mod of the catalogue, twice"]
fn every_mod_of_the_catalogue_lands_in_mods_and_is_then_the_newest() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-mods");
    let _ = std::fs::remove_dir_all(&root);
    let game = root.join("game");
    let documents = root.join("documents");
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: game.join("Assets/DLC"),
        text: documents.join("Text"),
        game_root: game,
    };
    for folder in [&folders.mods, &folders.dlc, &folders.text] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let core = wiring::core_at(&root.join("store"));

    for listed in civ5vp_core::catalogue() {
        let outcome = core
            .download_catalogue_mod(&listed.key, &folders, &ProgressReporter::silent())
            .unwrap_or_else(|error| panic!("{}: {}", listed.key, error.log_detail()));
        let CatalogueOutcome::Downloaded { name, version } = &outcome else {
            panic!("{}: {outcome:?}", listed.key);
        };
        println!("{}: {name}, version {version}", listed.key);

        let again = core
            .download_catalogue_mod(&listed.key, &folders, &ProgressReporter::silent())
            .unwrap_or_else(|error| panic!("{} again: {}", listed.key, error.log_detail()));
        assert_eq!(
            again,
            CatalogueOutcome::AlreadyNewest {
                name: name.clone(),
                version: *version
            },
            "{}: the same files, downloaded twice, are not an update",
            listed.key
        );
    }

    let standing = core.catalogue_mods(&folders, &LaunchList::of(&folders));
    for entry in &standing {
        assert!(
            matches!(entry.standing, CatalogueStanding::Downloaded { previous: None, .. }),
            "{}: {:?}",
            entry.listed.key,
            entry.standing
        );
    }
    let mut in_mods: Vec<String> = std::fs::read_dir(&folders.mods)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    in_mods.sort();
    println!("MODS: {in_mods:#?}");
    assert_eq!(in_mods.len(), standing.len());
}
