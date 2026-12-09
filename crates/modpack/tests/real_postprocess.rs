//! The pack's database against what Vox Populi's DLL really leaves: a database the game loaded
//! from a 43-civ pack built without the post-processing, run through the merge with it, must
//! hold every define and every renumbered ID that the DLL itself produced in the game.
//!
//! Needs the evidence of 2026-12-01 (`menu-cache-from-pack.db`, the pack as the game loaded it,
//! and `live-43civ-postprocessed.db`, the same after VP 5.5's 43-civ DLL ran):
//! `CIV5VP_POSTPROCESS_EVIDENCE=<folder> cargo test -p civ5vp-modpack --test real_postprocess -- --ignored`

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use civ5vp_core::{DllPostProcessing, ModpackAssembler, ModpackDatabaseJob, ProgressReporter};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;

fn defines(db: &Connection) -> BTreeMap<String, String> {
    let mut statement = db.prepare("SELECT Name, CAST(Value AS TEXT) FROM Defines").unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, Option<String>>(1)?.unwrap_or_default())))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Each Remapper table's rows as Type to ID, where it has both.
fn ids(db: &Connection) -> BTreeMap<String, BTreeMap<String, i64>> {
    let tables: Vec<String> = db
        .prepare("SELECT name FROM Remapper")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut all = BTreeMap::new();
    for table in tables {
        let Ok(mut statement) = db.prepare(&format!("SELECT Type, ID FROM \"{table}\"")) else {
            continue;
        };
        let rows: BTreeMap<String, i64> = statement
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        all.insert(table, rows);
    }
    all
}

#[test]
#[ignore = "needs the evidence databases of a real game"]
fn a_43_civ_pack_holds_what_vox_populis_dll_leaves() {
    let evidence = PathBuf::from(
        std::env::var("CIV5VP_POSTPROCESS_EVIDENCE").expect("CIV5VP_POSTPROCESS_EVIDENCE"),
    );
    let dir = tempfile::tempdir().unwrap();
    let text_base = dir.path().join("text.db");
    Connection::open(&text_base)
        .unwrap()
        .execute_batch("CREATE TABLE Language_en_US (Tag TEXT PRIMARY KEY, Text TEXT);")
        .unwrap();
    let job = ModpackDatabaseJob {
        gameplay_base: evidence.join("menu-cache-from-pack.db"),
        text_base,
        updates: Vec::new(),
        owners: Vec::new(),
        withdrawn: Vec::new(),
        post_processing: Some(DllPostProcessing::community_patch(43)),
        gameplay_dump: dir.path().join("CIV5Units.xml"),
        text_dump: dir.path().join("CIV5Units_Mongol.xml"),
        scratch_dir: dir.path().join("scratch"),
        kept: None,
        text_tags: Vec::new(),
        stage: civ5vp_core::Stage::Modpack,
        audio: None,
    };
    SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();

    let built = Connection::open(job.scratch_dir.join("gameplay.db")).unwrap();
    let live = Connection::open(evidence.join("live-43civ-postprocessed.db")).unwrap();
    let (built_defines, live_defines) = (defines(&built), defines(&live));
    let differing: Vec<_> = live_defines
        .iter()
        .filter(|(name, value)| built_defines.get(*name) != Some(*value))
        .map(|(name, value)| (name.clone(), built_defines.get(name).cloned(), value.clone()))
        .collect();
    assert!(differing.is_empty(), "defines (name, built, live): {differing:#?}");
    let extra: Vec<_> = built_defines.keys().filter(|name| !live_defines.contains_key(*name)).collect();
    assert!(extra.is_empty(), "defines only in the build: {extra:?}");
    assert_eq!(built_defines["MAX_MAJOR_CIVS"], "43");

    let (built_ids, live_ids) = (ids(&built), ids(&live));
    for (table, rows) in &live_ids {
        assert_eq!(built_ids.get(table), Some(rows), "IDs of {table}");
    }

    // And every other table, whole: nothing else the DLL does at load is missing. Not the
    // tables the engine fills itself, which no dump carries, nor SQLite's statistics.
    let engine_owned = [
        "DownloadableContent",
        "MapScripts",
        "MapScriptOptions",
        "MapScriptOptionPossibleValues",
        "MapScriptRequiredDLC",
        "ApplicationInfo",
        "ScannedFiles",
        "sqlite_stat1",
    ];
    let tables: Vec<String> = live
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let rows_of = |db: &Connection, table: &str| -> Vec<String> {
        let mut statement = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = statement.column_count();
        let mut rows: Vec<String> = statement
            .query_map([], |row| {
                Ok((0..columns)
                    .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        rows.sort();
        rows
    };
    let mut differing = Vec::new();
    for table in tables.iter().filter(|table| !engine_owned.contains(&table.as_str())) {
        if rows_of(&built, table) != rows_of(&live, table) {
            differing.push(table.clone());
        }
    }
    assert!(differing.is_empty(), "tables that differ from the game's: {differing:?}");
}
