//! The Launch ticks in the game's `Civ5ModsDatabase.db` (ticket 25), against real SQLite.
//!
//! The game keeps a tick only on a mod it does not scan again, and scans again any mod whose
//! `ScannedFiles` row does not name its `.modinfo` with its current time (ticket 19). So a mod
//! whose scan the game keeps gets only its tick, and any other is written whole, as the scan
//! writes it. `real_mods_registration.rs` holds the rows against a database the game built.

use std::path::Path;

use civ5vp_core::{
    CacheState, ModRegistration, ModTick, ModpackAssembler, RegisteredEntryPoint, RegisteredFile,
    RegisteredRelationship,
};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;

const CP: &str = "d1b6328c-ff44-4b0d-aad7-c657f83610cd";
const VP: &str = "8411a7a8-dad3-4622-a18e-fcc18324c799";
const ROOT: &str = "C:\\users\\steamuser\\Documents\\My Games\\Sid Meier's Civilization 5\\MODS";
/// A file time, as the game stores it: high and signed low halves of 133 … ticks.
const TIME: u64 = 0x01DD_8A23_CF5A_1B2C;

fn tick(id: &str, version: u32) -> ModTick {
    ModTick {
        id: id.to_owned(),
        version,
    }
}

fn registration(id: &str, version: u32, folder: &str) -> ModRegistration {
    ModRegistration {
        id: id.to_owned(),
        version,
        mods_root: ROOT.to_owned(),
        folder: folder.to_owned(),
        modinfo: format!("{folder} (v {version}).modinfo"),
        modinfo_time: TIME,
        properties: vec![("Name".to_owned(), folder.to_owned())],
        files: vec![
            RegisteredFile {
                path: "Core Files/Core.lua".to_owned(),
                md5: Some("ABC".to_owned()),
                import: 1,
            },
            RegisteredFile {
                path: format!("{folder} (v {version}).modinfo"),
                md5: None,
                import: 0,
            },
        ],
        actions: vec![(
            "OnModActivated".to_owned(),
            "UpdateDatabase".to_owned(),
            "Core Files/Core.sql".to_owned(),
        )],
        entry_points: vec![RegisteredEntryPoint {
            name: "Panel".to_owned(),
            description: "A panel".to_owned(),
            kind: "InGameUIAddin".to_owned(),
            file: Some("UI/Panel.xml".to_owned()),
        }],
        relationships: vec![RegisteredRelationship {
            kind: -1,
            id: "59c70c09-d8ec-4856-b012-33b43b4f98fc".to_owned(),
            min_version: Some("0".to_owned()),
            max_version: Some("999".to_owned()),
            title: Some("Old".to_owned()),
        }],
        dlc_relationships: Vec::new(),
        game_versions: Vec::new(),
    }
}

fn query<T: rusqlite::types::FromSql>(database: &Path, sql: &str) -> Vec<T> {
    let connection = Connection::open(database).unwrap();
    let mut statement = connection.prepare(sql).unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// From no database - a cleared cache - the game's tables are made and each ticked mod is
/// written whole, as the game's scan would: the version as text, the files under the game's
/// spelling of the folder, the `.modinfo`'s time in `ScannedFiles`.
#[test]
fn from_nothing_each_ticked_mod_is_written_whole() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("cache/Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    assert_eq!(assembler.read_mod_ticks(&database).unwrap(), None);

    let written = assembler
        .write_mod_ticks(&database, &[registration(CP, 152, "(1) Community Patch")])
        .unwrap();

    assert_eq!(written.ticked, [tick(CP, 152)]);
    assert_eq!(written.registered, [tick(CP, 152)]);
    assert_eq!(
        query::<String>(
            &database,
            "SELECT Version || ' ' || typeof(Version) FROM Mods"
        ),
        ["152 text"]
    );
    assert_eq!(
        query::<String>(
            &database,
            "SELECT EvaluatedPath FROM ModFiles ORDER BY Path"
        ),
        [
            format!("{ROOT}\\(1) Community Patch\\(1) Community Patch (v 152).modinfo"),
            format!("{ROOT}\\(1) Community Patch\\Core Files/Core.lua"),
        ]
    );
    assert_eq!(
        query::<String>(
            &database,
            "SELECT FileName || ' ' || HighDateTime || ' ' || LowDateTime FROM ScannedFiles"
        ),
        [format!(
            "{ROOT}\\(1) Community Patch\\(1) Community Patch (v 152).modinfo {} {}",
            TIME >> 32,
            i64::from(TIME as u32 as i32)
        )]
    );
    assert_eq!(
        query::<i64>(&database, "SELECT count(*) FROM ModActions"),
        [1]
    );
    assert_eq!(
        query::<i64>(&database, "SELECT count(*) FROM ModEntryPoints"),
        [1]
    );
    // Without it the game takes the file for a new one and unticks everything (ticket 19, G1).
    assert_eq!(
        query::<String>(
            &database,
            "SELECT Name || '=' || Value FROM ModSystemSettings"
        ),
        ["Version=14"]
    );
    assert_eq!(
        query::<i64>(&database, "SELECT Type FROM ModRelationships"),
        [-1]
    );
}

/// A mod whose scan the game keeps gets only its tick: its rows stay the game's, byte for
/// byte. Every other tick goes.
#[test]
fn a_kept_scan_gets_only_its_tick() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let cp = registration(CP, 152, "(1) Community Patch");
    let vp = registration(VP, 17, "(2) Vox Populi");
    assembler
        .write_mod_ticks(&database, &[cp.clone(), vp])
        .unwrap();
    // The game's own row, worded its way - which the tick must not rewrite.
    let connection = Connection::open(&database).unwrap();
    connection
        .execute(
            "UPDATE ModProperties SET Value = 'as the game wrote it'",
            [],
        )
        .unwrap();
    drop(connection);

    let written = assembler.write_mod_ticks(&database, &[cp]).unwrap();

    assert!(written.registered.is_empty());
    assert_eq!(written.ticked, [tick(CP, 152)]);
    assert_eq!(
        query::<String>(&database, "SELECT DISTINCT Value FROM ModProperties"),
        ["as the game wrote it"]
    );
}

/// A `.modinfo` newer than the game's scan of it - every Deployment rewrites them - is written
/// whole again, and only once: no row twice.
#[test]
fn a_changed_modinfo_is_written_whole_again() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    assembler
        .write_mod_ticks(&database, &[registration(CP, 152, "(1) Community Patch")])
        .unwrap();
    let mut deployed = registration(CP, 152, "(1) Community Patch");
    deployed.modinfo_time += 10_000_000;

    let written = assembler.write_mod_ticks(&database, &[deployed]).unwrap();

    assert_eq!(written.registered, [tick(CP, 152)]);
    assert_eq!(query::<i64>(&database, "SELECT count(*) FROM Mods"), [1]);
    assert_eq!(
        query::<i64>(&database, "SELECT count(*) FROM ModFiles"),
        [2]
    );
    assert_eq!(
        query::<i64>(&database, "SELECT count(*) FROM ModActions"),
        [1]
    );
    assert_eq!(
        query::<i64>(&database, "SELECT count(*) FROM ScannedFiles"),
        [1]
    );
}

/// A mod updated in place - a newer version under the same `.modinfo` - takes the older one's
/// place, as in the game's own scan, which drops what it read from a file before reading it
/// again. Left in, the older version stays in the Mods menu's data beside the newer.
#[test]
fn a_newer_version_under_the_same_modinfo_replaces_the_older() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let older = registration(CP, 152, "(1) Community Patch");
    assembler
        .write_mod_ticks(&database, std::slice::from_ref(&older))
        .unwrap();
    let mut newer = registration(CP, 153, "(1) Community Patch");
    newer.modinfo.clone_from(&older.modinfo);
    newer.files[1].path.clone_from(&older.modinfo);
    newer.modinfo_time += 10_000_000;

    assembler.write_mod_ticks(&database, &[newer]).unwrap();

    assert_eq!(
        query::<String>(&database, "SELECT Version FROM Mods"),
        ["153"]
    );
    assert_eq!(
        query::<i64>(&database, "SELECT count(*) FROM ScannedFiles"),
        [1]
    );
}

/// The game compares paths exactly, and on Windows its spelling of the MODS folder can differ
/// in case from the installer's. Where the game has written one, its spelling is used.
#[test]
fn the_games_own_spelling_of_the_mods_folder_wins() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let mut as_the_game_spells = registration(VP, 17, "(2) Vox Populi");
    as_the_game_spells.mods_root = ROOT.replace("users", "Users");
    assembler
        .write_mod_ticks(&database, &[as_the_game_spells])
        .unwrap();

    let written = assembler
        .write_mod_ticks(&database, &[registration(VP, 17, "(2) Vox Populi")])
        .unwrap();

    assert!(written.registered.is_empty(), "the game's scan is kept");
    assert_eq!(
        query::<String>(&database, "SELECT FileName FROM ScannedFiles"),
        [format!(
            "{}\\(2) Vox Populi\\(2) Vox Populi (v 17).modinfo",
            ROOT.replace("users", "Users")
        )]
    );
}

const SQUADS: &str = "3645dbca-bdfb-4d86-bdc5-46cb5a426cc2";
const MORE_WONDERS: &str = "3e151552-1683-4881-b736-8ee89226f599";

/// The ticked mods' rows, by the folder each names, in the order of their `RowID`s.
fn ticked_in_row_order(database: &Path) -> Vec<String> {
    query(
        database,
        "SELECT p.Value FROM Mods m JOIN ModProperties p \
         ON p.ModID = m.ModID AND p.Version = m.Version AND p.Name = 'Name' \
         WHERE m.Enabled = 1 ORDER BY m.RowID",
    )
}

/// The game reads the ticked mods' files in the order of their rows, and of two files of one
/// name the later mod's is used. Its own scan writes the rows in the order Windows lists the
/// MODS folders, so `(2) Vox Populi`'s files replace `(1) Community Patch`'s. In the order of
/// their IDs, which Launch hands over, the Community Patch came last: its CultureOverview
/// (no Optimize buttons), its WorldView (no moving a squad) and its AssignStartingPlots (More
/// Wonders' map hook failed, and no city-state was placed) were the ones loaded (2026-12-20).
#[test]
fn the_rows_are_in_the_order_the_games_scan_writes_them() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("cache/Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    // As Launch hands them over: sorted by ID.
    let by_id = [
        registration(SQUADS, 1, "(4a) Squads for VP"),
        registration(MORE_WONDERS, 24, "(overhaul) More Wonders for VP"),
        registration(VP, 17, "(2) Vox Populi"),
        registration(CP, 152, "(1) Community Patch"),
    ];

    assembler.write_mod_ticks(&database, &by_id).unwrap();

    assert_eq!(
        ticked_in_row_order(&database),
        [
            "(1) Community Patch",
            "(2) Vox Populi",
            "(4a) Squads for VP",
            "(overhaul) More Wonders for VP"
        ]
    );
}

/// A mod written whole again goes in at the end of the table, as the game's scan of a changed
/// `.modinfo` puts it there too. After an update that rewrote only the Community Patch's, it
/// would come after Vox Populi's kept row; the rows are put back in the order of the folders.
#[test]
fn a_mod_written_again_does_not_go_after_the_mods_listed_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let cp = registration(CP, 152, "(1) Community Patch");
    let vp = registration(VP, 17, "(2) Vox Populi");
    assembler
        .write_mod_ticks(&database, &[cp.clone(), vp.clone()])
        .unwrap();
    let mut updated = cp;
    updated.modinfo_time += 10_000_000;

    let written = assembler.write_mod_ticks(&database, &[vp, updated]).unwrap();

    assert_eq!(written.registered, [tick(CP, 152)]);
    assert_eq!(
        ticked_in_row_order(&database),
        ["(1) Community Patch", "(2) Vox Populi"]
    );
}

/// Windows lists a folder's entries by name compared in upper case, where `_` (0x5F) comes
/// after the letters; Wine and byte order put it before the lower-case ones.
#[test]
fn the_folders_are_in_the_order_windows_lists_them() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let mods = [
        registration("00000000-0000-0000-0000-000000000001", 1, "Mod_b"),
        registration("00000000-0000-0000-0000-000000000002", 1, "Mod a"),
        registration("00000000-0000-0000-0000-000000000003", 1, "Modz"),
    ];

    assembler.write_mod_ticks(&database, &mods).unwrap();

    assert_eq!(ticked_in_row_order(&database), ["Mod a", "Modz", "Mod_b"]);
}

/// Numbers the ticked rows as 2.1.7 wrote them: in the order of the mod IDs, Squads
/// (`3645…`), Vox Populi (`8411…`), then the Community Patch (`d1b6…`).
fn in_the_order_of_the_ids(database: &Path) {
    let connection = Connection::open(database).unwrap();
    connection.pragma_update(None, "foreign_keys", false).unwrap();
    connection
        .execute("UPDATE Mods SET RowID = -RowID WHERE Enabled = 1", [])
        .unwrap();
    for (number, id) in [(1, SQUADS), (2, VP), (3, CP)] {
        connection
            .execute(
                "UPDATE Mods SET RowID = ?1 WHERE ModID = ?2",
                rusqlite::params![number, id],
            )
            .unwrap();
    }
}

/// Play has written the ticked rows in the order of the folders since 2.1.8, but a database
/// 2.1.7 wrote holds them in the order of the mod IDs, the Community Patch after Vox Populi, and
/// a game started from Steam loads them so. Outside Play the rows are put in order, and nothing
/// else changes: not a tick, not a row of another table, not the number of a mod not ticked.
#[test]
fn rows_in_the_order_of_the_ids_are_put_in_the_order_of_the_folders() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let cp = registration(CP, 152, "(1) Community Patch");
    let vp = registration(VP, 17, "(2) Vox Populi");
    let squads = registration(SQUADS, 1, "(4a) Squads for VP");
    let more_wonders = registration(MORE_WONDERS, 24, "(overhaul) More Wonders for VP");
    assembler
        .write_mod_ticks(&database, &[cp.clone(), vp.clone(), squads.clone(), more_wonders])
        .unwrap();
    assembler.write_mod_ticks(&database, &[cp, vp, squads]).unwrap();
    in_the_order_of_the_ids(&database);
    let ticks = assembler.read_mod_ticks(&database).unwrap();
    let mods = "SELECT ModID || ' ' || Version || ' ' || Enabled || ' ' || Activated FROM Mods \
                ORDER BY ModID";
    let rows = query::<String>(&database, mods);
    let not_mods = |digests: Vec<(String, String)>| -> Vec<(String, String)> {
        digests.into_iter().filter(|(table, _)| table != "Mods").collect()
    };
    let tables = not_mods(assembler.table_digests(&database).unwrap());
    assert_eq!(
        ticked_in_row_order(&database),
        ["(4a) Squads for VP", "(2) Vox Populi", "(1) Community Patch"]
    );

    assert!(assembler.order_mod_ticks(&database).unwrap());

    assert_eq!(
        ticked_in_row_order(&database),
        ["(1) Community Patch", "(2) Vox Populi", "(4a) Squads for VP"]
    );
    assert_eq!(assembler.read_mod_ticks(&database).unwrap(), ticks);
    assert_eq!(query::<String>(&database, mods), rows);
    assert_eq!(not_mods(assembler.table_digests(&database).unwrap()), tables);
    assert_eq!(
        query::<i64>(
            &database,
            &format!("SELECT RowID FROM Mods WHERE ModID = '{MORE_WONDERS}'")
        ),
        [4]
    );
}

/// Rows already in the order of the folders are left as they are: the file is not written at
/// all, and no database is made where there is none.
#[test]
fn rows_in_order_are_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    assert!(!assembler.order_mod_ticks(&database).unwrap());
    assert!(!database.exists());
    assembler
        .write_mod_ticks(
            &database,
            &[
                registration(CP, 152, "(1) Community Patch"),
                registration(VP, 17, "(2) Vox Populi"),
            ],
        )
        .unwrap();
    let bytes = std::fs::read(&database).unwrap();
    let written = std::fs::metadata(&database).unwrap().modified().unwrap();

    assert!(!assembler.order_mod_ticks(&database).unwrap());

    assert_eq!(std::fs::read(&database).unwrap(), bytes);
    assert_eq!(
        std::fs::metadata(&database).unwrap().modified().unwrap(),
        written
    );
}

/// On rows the game wrote itself - `fixtures/mods-database`, the database Civilization V built
/// from the MODS folder of the test copy, where `Mods.Version` is text and `ModFiles.Version` a
/// number - with the Community Patch and Vox Populi ticked and numbered the other way round,
/// and the Mongol scenario that comes with the game ticked too. The two mods are put back in
/// the order of their folders; the scenario, outside MODS, keeps its number.
#[test]
fn rows_the_game_wrote_are_put_in_order_too() {
    const MONGOL_SCENARIO: &str = "d565342c-f7b5-495e-9c1d-c05c2d55c8a3";
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/mods-database/Civ5ModsDatabase.db"),
        &database,
    )
    .unwrap();
    let connection = Connection::open(&database).unwrap();
    connection.pragma_update(None, "foreign_keys", false).unwrap();
    connection
        .execute_batch(&format!(
            "UPDATE Mods SET Enabled = 1 WHERE ModID IN ('{CP}', '{VP}', '{MONGOL_SCENARIO}');
             UPDATE Mods SET RowID = 100 WHERE ModID = '{CP}';"
        ))
        .unwrap();
    drop(connection);
    assert_eq!(
        ticked_in_row_order(&database),
        ["(2) Vox Populi", "Mongol Scenario", "(1) Community Patch"]
    );

    assert!(SqliteModpackAssembler::new().order_mod_ticks(&database).unwrap());

    assert_eq!(
        query::<String>(
            &database,
            "SELECT RowID || ' ' || ModID FROM Mods WHERE Enabled = 1 ORDER BY RowID"
        ),
        [
            format!("2 {CP}"),
            format!("17 {MONGOL_SCENARIO}"),
            format!("100 {VP}")
        ]
    );
}

/// Putting the rows in order changes no tick and no `Activated`, so it leaves the time the
/// database was last written as it was: ADR-0011 rule 3, a mods database written after the
/// gameplay database is a modded cache, still holds for a cache the game left clean. Without
/// that, a player who quit the game for a clean cache, as a refused Modpack snapshot tells
/// them to, was refused again: the order was written as the game closed (ADR-0019).
#[test]
fn rows_put_in_order_leave_the_cache_clean() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let gameplay = dir.path().join("Civ5DebugDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    assembler
        .write_mod_ticks(
            &database,
            &[
                registration(CP, 152, "(1) Community Patch"),
                registration(VP, 17, "(2) Vox Populi"),
                registration(SQUADS, 1, "(4a) Squads for VP"),
            ],
        )
        .unwrap();
    in_the_order_of_the_ids(&database);
    let gameplay_db = Connection::open(&gameplay).unwrap();
    gameplay_db
        .execute_batch(
            "CREATE TABLE Civilizations (Type text); \
             INSERT INTO Civilizations VALUES ('CIVILIZATION_ROME');",
        )
        .unwrap();
    drop(gameplay_db);
    // As the game leaves them at a start: the mods database first, the gameplay one after.
    let then = std::fs::metadata(&gameplay).unwrap().modified().unwrap();
    let written = then - std::time::Duration::from_secs(10);
    std::fs::File::options()
        .write(true)
        .open(&database)
        .unwrap()
        .set_modified(written)
        .unwrap();
    assert_eq!(assembler.cache_state(&gameplay).unwrap(), CacheState::Pristine);

    assert!(assembler.order_mod_ticks(&database).unwrap());

    assert_eq!(
        ticked_in_row_order(&database),
        ["(1) Community Patch", "(2) Vox Populi", "(4a) Squads for VP"]
    );
    assert_eq!(
        std::fs::metadata(&database).unwrap().modified().unwrap(),
        written
    );
    assert_eq!(assembler.cache_state(&gameplay).unwrap(), CacheState::Pristine);
}

const OUTSIDE: &str = "bbbbbbbb-0000-0000-0000-000000000001";
/// A mod the pack holds that the database has no row for.
const NO_ROW: &str = "cccccccc-0000-0000-0000-000000000001";

/// With a Modpack deployed, Play unticks every version of what the pack holds and leaves every
/// other tick as the game has it: a mod outside the pack, ticked in the Mods menu to load
/// through it, keeps its tick and its rows, and nothing is written whole. What it says it
/// unticked is what was ticked of what it was given: not the mod with no row.
#[test]
fn with_a_modpack_only_what_it_holds_is_unticked() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let outside = registration(OUTSIDE, 3, "Outside the Pack");
    assembler
        .write_mod_ticks(
            &database,
            &[
                registration(CP, 152, "(1) Community Patch"),
                registration(VP, 17, "(2) Vox Populi"),
                outside.clone(),
            ],
        )
        .unwrap();
    // An older version of Vox Populi the game still has ticked, and the rows of the mod outside
    // the pack as the game wrote them, which an untick must not rewrite.
    let connection = Connection::open(&database).unwrap();
    connection
        .execute(
            &format!(
                "INSERT INTO Mods (ModID, Version, Type, Installed, Enabled, Activated) \
                 VALUES ('{}', '16', 1, 1, 1, 0)",
                VP.to_uppercase()
            ),
            [],
        )
        .unwrap();
    connection
        .execute(
            "UPDATE ModProperties SET Value = 'as the game wrote it' WHERE ModID = ?1",
            [OUTSIDE],
        )
        .unwrap();
    drop(connection);

    let written = assembler
        .untick_mods(
            &database,
            &[CP.to_owned(), VP.to_owned(), NO_ROW.to_owned()],
            std::slice::from_ref(&outside),
        )
        .unwrap();

    assert_eq!(written.ticked, [tick(OUTSIDE, 3)]);
    assert_eq!(written.unticked, [VP, CP]);
    assert_eq!(
        query::<String>(
            &database,
            &format!("SELECT DISTINCT Value FROM ModProperties WHERE ModID = '{OUTSIDE}'")
        ),
        ["as the game wrote it"]
    );
    assert_eq!(
        query::<i64>(&database, "SELECT count(*) FROM Mods WHERE Enabled = 1"),
        [1]
    );
}

/// The ticks left are put in the order of their folders, as a Launch without a Modpack puts
/// its own: a mod the game scanned after the cache was made - added or changed since - sits at
/// the end of the table, and would otherwise load after the mods listed after it. The rows of
/// the mods not given keep their numbers.
#[test]
fn with_a_modpack_the_ticks_left_are_in_folder_order() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();
    let first = registration("00000000-0000-0000-0000-000000000001", 1, "Mod a");
    let second = registration("00000000-0000-0000-0000-000000000002", 1, "Mod b");
    assembler
        .write_mod_ticks(
            &database,
            &[registration(VP, 17, "(2) Vox Populi"), first.clone(), second.clone()],
        )
        .unwrap();
    // As the game's scan of a changed `.modinfo` leaves it: "Mod a" last.
    let connection = Connection::open(&database).unwrap();
    connection
        .execute(
            "UPDATE Mods SET RowID = 10 WHERE ModID = '00000000-0000-0000-0000-000000000001'",
            [],
        )
        .unwrap();
    drop(connection);
    assert_eq!(ticked_in_row_order(&database), ["(2) Vox Populi", "Mod b", "Mod a"]);

    assembler
        .untick_mods(&database, &[VP.to_owned()], &[second, first])
        .unwrap();

    assert_eq!(ticked_in_row_order(&database), ["Mod a", "Mod b"]);
    assert_eq!(
        query::<i64>(
            &database,
            &format!("SELECT RowID FROM Mods WHERE ModID = '{VP}'")
        ),
        [1]
    );
}

/// No database - a cleared cache - has nothing ticked: none is made, and the game makes its
/// own at its start.
#[test]
fn with_a_modpack_and_no_database_none_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("cache/Civ5ModsDatabase.db");
    let assembler = SqliteModpackAssembler::new();

    let written = assembler
        .untick_mods(&database, &[VP.to_owned()], &[])
        .unwrap();

    assert_eq!(written, civ5vp_core::ModsUnticked::default());
    assert!(!database.exists());
}
