//! The Launch registration (ticket 25) held row for row against the game's own scan.
//!
//! `fixtures/mods-database/Civ5ModsDatabase.db` is what Civilization V wrote after scanning the
//! test copy's MODS folder from no database (ticket 19). This reads the same MODS folder the
//! way Launch does, writes every mod ticked into a fresh database, and compares every table the
//! scan fills - except the tick itself, which the game's scan always leaves off.
//!
//! `#[ignore]`d: it needs that MODS folder, untouched since the fixture was made:
//!
//! ```bash
//! CIV5VP_FIXTURE_MODS="/data/chest/civ5-test/steamapps/compatdata/8930/pfx/drive_c/users/steamuser/Documents/My Games/Sid Meier's Civilization 5/MODS" \
//!   cargo test -p civ5vp-modpack --test real_mods_registration -- --ignored --nocapture
//! ```

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use civ5vp_core::{GameFolders, LaunchList, ModpackAssembler, registrations_for_every_mod};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;

const TABLES: [(&str, &str); 9] = [
    (
        "Mods",
        "ModID, Version, typeof(Version), Type, Installed, Activated, LastRetrieved",
    ),
    ("ModProperties", "ModID, Version, Name, Value"),
    (
        "ModFiles",
        "ModID, Version, Path, md5, EvaluatedPath, Import",
    ),
    ("ModActions", "ModID, Version, Location, Action, Param1"),
    (
        "ModEntryPoints",
        "ModID, Version, Name, Description, Type, File",
    ),
    (
        "ModRelationships",
        "ModID, Version, Type, RelModId, MinVersion, MaxVersion, RelModTitle",
    ),
    (
        "DlcRelationships",
        "ModID, Version, Type, PackageId, MinVersion, MaxVersion",
    ),
    (
        "GameVersionRelationships",
        "ModID, Version, Type, MinVersion, MaxVersion",
    ),
    ("ScannedFiles", "FileName, HighDateTime, LowDateTime"),
];

/// Every row of `table` for the mods in `ids` (all rows of `ScannedFiles` under MODS), each
/// value with its SQLite type, as a multiset in a fixed order.
fn rows(
    connection: &Connection,
    table: &str,
    columns: &str,
    ids: &BTreeSet<String>,
) -> Vec<String> {
    let mut statement = connection
        .prepare(&format!("SELECT {columns} FROM {table}"))
        .unwrap();
    let count = statement.column_count();
    let mut found = Vec::new();
    let mut query = statement.query([]).unwrap();
    while let Some(row) = query.next().unwrap() {
        let values: Vec<String> = (0..count)
            .map(|at| format!("{:?}", row.get_ref(at).unwrap()))
            .collect();
        let keep = if table == "ScannedFiles" {
            let name: String = row.get(0).unwrap();
            name.to_ascii_lowercase().contains("\\mods\\")
        } else {
            let id: String = row.get(0).unwrap();
            ids.contains(&id.to_ascii_lowercase())
        };
        if keep {
            found.push(values.join(" | "));
        }
    }
    found.sort();
    found
}

#[test]
#[ignore = "needs the MODS folder the game-built fixture was scanned from; see the header"]
fn the_registration_is_the_games_own_scan() {
    let mods =
        PathBuf::from(std::env::var("CIV5VP_FIXTURE_MODS").expect("set CIV5VP_FIXTURE_MODS"));
    let documents = mods.parent().unwrap();
    let folders = GameFolders {
        mods: mods.clone(),
        dlc: documents.join("no-dlc-here"),
        text: documents.join("Text"),
        game_root: documents.join("no-game-here"),
    };
    let list = LaunchList::of(&folders);
    let registrations = registrations_for_every_mod(&folders, &list);
    assert_eq!(registrations.len(), list.mods().len(), "every mod reads");
    let ids: BTreeSet<String> = registrations
        .iter()
        .map(|mod_| mod_.id.to_ascii_lowercase())
        .collect();

    let dir = tempfile::tempdir().unwrap();
    let written = dir.path().join("Civ5ModsDatabase.db");
    SqliteModpackAssembler::new()
        .write_mod_ticks(&written, &registrations)
        .unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mods-database/Civ5ModsDatabase.db");

    let ours = Connection::open(&written).unwrap();
    let games = Connection::open(&fixture).unwrap();
    let mut differences = 0;
    for (table, columns) in TABLES {
        let ours = rows(&ours, table, columns, &ids);
        let games = rows(&games, table, columns, &ids);
        let only_ours: Vec<&String> = ours.iter().filter(|row| !games.contains(row)).collect();
        let only_games: Vec<&String> = games.iter().filter(|row| !ours.contains(row)).collect();
        println!(
            "{table}: {} rows ours, {} the game's, {} only ours, {} only the game's",
            ours.len(),
            games.len(),
            only_ours.len(),
            only_games.len()
        );
        for row in only_ours.iter().take(5) {
            println!("  ours:  {row}");
        }
        for row in only_games.iter().take(5) {
            println!("  game:  {row}");
        }
        differences += only_ours.len() + only_games.len() + ours.len().abs_diff(games.len());
    }
    assert_eq!(
        differences, 0,
        "the registration differs from the game's scan"
    );
}

/// Write Launch ticks into a real mods database, for trying them in the game: every mod of
/// `CIV5VP_MODS` whose ID is in `CIV5VP_TICK` (comma-separated) ticked, the rest unticked, into
/// `CIV5VP_DATABASE` (created when missing). Prints which were only ticked and which written
/// whole.
#[test]
#[ignore = "writes into a database you name; for the test copy of the game"]
fn write_launch_ticks_into_a_database() {
    let mods = PathBuf::from(std::env::var("CIV5VP_MODS").expect("set CIV5VP_MODS"));
    let database = PathBuf::from(std::env::var("CIV5VP_DATABASE").expect("set CIV5VP_DATABASE"));
    let wanted: BTreeSet<String> = std::env::var("CIV5VP_TICK")
        .expect("set CIV5VP_TICK")
        .split(',')
        .map(|id| id.trim().to_ascii_lowercase())
        .filter(|id| !id.is_empty())
        .collect();
    let documents = mods.parent().unwrap();
    let folders = GameFolders {
        mods: mods.clone(),
        dlc: documents.join("no-dlc-here"),
        text: documents.join("Text"),
        game_root: documents.join("no-game-here"),
    };
    let list = LaunchList::of(&folders);
    let ticked: Vec<_> = registrations_for_every_mod(&folders, &list)
        .into_iter()
        .filter(|mod_| wanted.contains(&mod_.id.to_ascii_lowercase()))
        .collect();
    assert_eq!(ticked.len(), wanted.len(), "every ID to tick is in MODS");
    let written = SqliteModpackAssembler::new()
        .write_mod_ticks(&database, &ticked)
        .unwrap();
    println!("ticked: {:?}", written.ticked);
    println!("written whole: {:?}", written.registered);
}
