//! The Mods table in a bug report (ADR-0037), read from a real `Civ5ModsDatabase.db`: each mod
//! the game knows, in the order it reads them, and whether the Mods menu has it ticked - what
//! tells a report of a game with the launcher from one without it. The database is never
//! written: not while the game holds it, and not when the game left it mid-write.

#[path = "../../core/tests/support/mod.rs"]
mod support;

use std::path::Path;

use civ5vp_core::{
    BUG_REPORT_LIMIT, Core, ModRegistration, ModpackAssembler, Packed, RegisteredFile, ReportPart,
};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;
use support::{FixtureSourceProvider, GameFixture, MarkerToolchainRunner, miniature_repo};

const CP: &str = "d1b6328c-ff44-4b0d-aad7-c657f83610cd";
const VP: &str = "8411a7a8-dad3-4622-a18e-fcc18324c799";
const ROOT: &str = "C:\\users\\steamuser\\Documents\\My Games\\Sid Meier's Civilization 5\\MODS";

fn registration(id: &str, version: u32, folder: &str, name: &str) -> ModRegistration {
    let modinfo = format!("{folder}.modinfo");
    ModRegistration {
        id: id.to_owned(),
        version,
        mods_root: ROOT.to_owned(),
        folder: folder.to_owned(),
        modinfo: modinfo.clone(),
        modinfo_time: 0x01DD_8A23_CF5A_1B2C,
        properties: vec![("Name".to_owned(), name.to_owned())],
        files: vec![
            RegisteredFile {
                path: "Core Files/Core.lua".to_owned(),
                md5: Some("ABC".to_owned()),
                import: 1,
            },
            RegisteredFile {
                path: modinfo,
                md5: None,
                import: 0,
            },
        ],
        actions: Vec::new(),
        entry_points: Vec::new(),
        relationships: Vec::new(),
        dlc_relationships: Vec::new(),
        game_versions: Vec::new(),
    }
}

/// The two tests take turns. SQLite on Unix keeps the locks of one process in a table by device
/// and inode number, and a temporary folder can give a new file the inode number of one another
/// test still holds: the write lock of the other test then reads as a lock on this database, and
/// its journal as not hot. The game is another process, which this cannot happen to; it failed
/// one run in 30 with the two tests side by side (2026-12-21).
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The text of `mods-table.txt` in a report made of `game`, as the shell makes one.
fn mods_table_text(game: &GameFixture) -> String {
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(SqliteModpackAssembler::new()),
        game.work_dir(),
    );
    let mut table = None;
    core.pack_bug_report(&game.folders(), "Made by a test.", None, BUG_REPORT_LIMIT, &mut |parts| {
        table = parts.iter().find_map(|part| match part {
            ReportPart::Text { name, text } if name == "mods-table.txt" => Some(text.clone()),
            _ => None,
        });
        Ok(Packed {
            size: BUG_REPORT_LIMIT,
            unreadable: Vec::new(),
        })
    })
    .unwrap();
    table.unwrap_or_else(|| panic!("no Mods table"))
}

/// A mods database with the two mods Launch ticks, as Launch writes it.
fn write_ticked(database: &Path) {
    SqliteModpackAssembler::new()
        .write_mod_ticks(
            database,
            &[
                registration(VP, 1, "(2) Vox Populi", "(2) Vox Populi"),
                registration(CP, 1, "(1) Community Patch", "(1) Community Patch"),
            ],
        )
        .unwrap();
}

/// The table as the game left it, a row a line in `RowID` order: the two mods Launch ticked,
/// and one of the scenarios of the game, unticked, whose `.modinfo` lies under its DLC folder.
/// Read while another connection holds the file for writing, as the running game may, and the
/// file is the same after.
#[test]
fn a_report_lists_the_mods_table_as_the_game_left_it() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let game = GameFixture::new();
    let database = game.game_root().join("cache/Civ5ModsDatabase.db");
    write_ticked(&database);
    let game_running = Connection::open(&database).unwrap();
    game_running
        .execute_batch(
            // The game runs with foreign keys off: those of its schema cannot be kept (ticks.rs).
            "PRAGMA foreign_keys = OFF;
             INSERT INTO Mods (ModID, Version, Type, Installed, Enabled, Activated) \
             VALUES ('d565342c-f7b5-495e-9c1d-c05c2d55c8a3', '1', 1, 1, 0, 0);
             INSERT INTO ModProperties (ModID, Version, Name, Value) \
             VALUES ('d565342c-f7b5-495e-9c1d-c05c2d55c8a3', 1, 'Name', 'Mongol Scenario');
             INSERT INTO ModFiles (ModID, Version, Path, EvaluatedPath) \
             VALUES ('d565342c-f7b5-495e-9c1d-c05c2d55c8a3', 1, 'Mongol Scenario.modinfo', \
             'Assets\\DLC\\DLC_01\\Scenarios\\Mongol Scenario\\Mongol Scenario.modinfo');
             BEGIN IMMEDIATE;",
        )
        .unwrap();
    let before = std::fs::read(&database).unwrap();

    let text = mods_table_text(&game);
    let table: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("RowID"))
        .collect();
    assert_eq!(
        table,
        [
            "RowID  Enabled Version ModID                                 Name - folder",
            "1      1       1       d1b6328c-ff44-4b0d-aad7-c657f83610cd  (1) Community Patch - \
             (1) Community Patch",
            "2      1       1       8411a7a8-dad3-4622-a18e-fcc18324c799  (2) Vox Populi - \
             (2) Vox Populi",
            "3      0       1       d565342c-f7b5-495e-9c1d-c05c2d55c8a3  Mongol Scenario - \
             Assets\\DLC\\DLC_01\\Scenarios\\Mongol Scenario",
        ],
        "{text}"
    );
    assert!(text.starts_with("The Mods table in the mods database of the game"), "{text}");
    drop(game_running);
    assert_eq!(std::fs::read(&database).unwrap(), before, "read, never written");
}

/// A game that crashed, or still writes, mid-write leaves a `-journal` beside the database
/// that only the game may finish or undo. A connection that may write rolls it back on its
/// first read - it writes the database of the game and deletes the journal - so the report
/// opens it read-only, and says the table could not be read, and why. Made here as the game
/// would: a write that spilled pages into the file before it was done, the database and its
/// journal copied while it was so, and no lock on the copies.
#[test]
fn a_database_left_mid_write_is_not_read_and_not_touched() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let elsewhere = tempfile::tempdir().unwrap();
    let writing = elsewhere.path().join("Civ5ModsDatabase.db");
    write_ticked(&writing);
    let game_writing = Connection::open(&writing).unwrap();
    game_writing
        .execute_batch(
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE Padding (Text TEXT);
             INSERT INTO Padding WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
             WHERE i < 400) SELECT printf('%.500d', i) FROM n;",
        )
        .unwrap();
    game_writing
        .execute_batch(
            "PRAGMA cache_size = 2;
             BEGIN;
             UPDATE Mods SET Enabled = 1 - Enabled;
             UPDATE Padding SET Text = Text || 'x';",
        )
        .unwrap();

    let game = GameFixture::new();
    let database = game.game_root().join("cache/Civ5ModsDatabase.db");
    let journal = game.game_root().join("cache/Civ5ModsDatabase.db-journal");
    std::fs::create_dir_all(database.parent().unwrap()).unwrap();
    std::fs::copy(&writing, &database).unwrap();
    std::fs::copy(elsewhere.path().join("Civ5ModsDatabase.db-journal"), &journal).unwrap();
    drop(game_writing);
    let (database_before, journal_before) =
        (std::fs::read(&database).unwrap(), std::fs::read(&journal).unwrap());
    assert!(!journal_before.is_empty(), "the write spilled: its journal holds the pages");

    let text = mods_table_text(&game);
    assert!(text.contains("It could not be read: "), "{text}");
    assert!(text.contains("Civ5ModsDatabase.db-journal lies beside it"), "{text}");
    assert!(!text.contains("RowID  Enabled"), "no table: {text}");
    assert_eq!(std::fs::read(&database).unwrap(), database_before, "the database untouched");
    assert_eq!(std::fs::read(&journal).unwrap(), journal_before, "the journal kept");
}
