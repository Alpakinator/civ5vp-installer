//! The Mods table in a bug report (ADR-0037), read from a real `Civ5ModsDatabase.db`: each mod
//! the game knows, in the order it reads them, and whether its Mods menu has it ticked - what
//! tells a report of a game with the launcher from one without it.

#[path = "../../core/tests/support/mod.rs"]
mod support;

use civ5vp_core::{
    BUG_REPORT_LIMIT, Core, ModRegistration, ModpackAssembler, RegisteredFile, ReportPart,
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

/// The table as the game left it, a row a line in `RowID` order: the two mods Launch ticked,
/// and one of the game's own scenarios, unticked, whose `.modinfo` lies under its DLC folder.
/// Read while another connection holds the file for writing, as the running game may, and the
/// file is the same after.
#[test]
fn a_report_lists_the_mods_table_as_the_game_left_it() {
    let game = GameFixture::new();
    let database = game.game_root().join("cache/Civ5ModsDatabase.db");
    SqliteModpackAssembler::new()
        .write_mod_ticks(
            &database,
            &[
                registration(VP, 1, "(2) Vox Populi", "(2) Vox Populi"),
                registration(CP, 1, "(1) Community Patch", "(1) Community Patch"),
            ],
        )
        .unwrap();
    let game_running = Connection::open(&database).unwrap();
    game_running
        .execute_batch(
            // The game runs with foreign keys off: its schema's cannot be kept (ticks.rs).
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

    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(SqliteModpackAssembler::new()),
        game.work_dir(),
    );
    let parts = core.bug_report(&game.folders(), "Made by a test.", None, BUG_REPORT_LIMIT);
    let Some(ReportPart::Text { text, .. }) =
        parts.iter().find(|part| part.name() == "mods-table.txt")
    else {
        panic!("no Mods table: {parts:?}");
    };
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
    assert!(text.starts_with("The Mods table of the game's mods database"), "{text}");
    drop(game_running);
    assert_eq!(std::fs::read(&database).unwrap(), before, "read, never written");
}
