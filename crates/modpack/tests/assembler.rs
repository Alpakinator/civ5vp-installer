//! The `ModpackAssembler` boundary, exercised the way the Core will use it: build fixture
//! bases with rusqlite, hand `SqliteModpackAssembler` a job, assert on the dumps and the
//! progress lines. No game data, no network - this is the fast suite.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use civ5vp_core::{
    BoundaryError, CacheState, FailedUpdate, ModpackAssembler, ModpackDatabaseJob, ProgressEvent,
    ProgressReporter,
};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;

/// Create a fixture database. The trailing pragma forces the header to disk so even an
/// "empty" base is a real SQLite file.
fn create_db(path: &Path, sql: &str) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(sql).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
}

#[derive(Debug)]
struct Merged {
    gameplay: String,
    text: String,
    progress: Vec<String>,
    validation: Vec<String>,
    /// Each file that failed, by name: whether what it did before stays, and the reason.
    failed: Vec<(String, bool, String)>,
}

/// What the merge says of each file that failed, by its name.
fn failures(failed: &[FailedUpdate]) -> Vec<(String, bool, String)> {
    failed
        .iter()
        .map(|update| {
            let name = update.path.file_name().unwrap().to_string_lossy().into_owned();
            (name, update.kept_before, update.reason.clone())
        })
        .collect()
}

fn run_merge(
    gameplay_sql: &str,
    text_sql: &str,
    updates: &[(&str, &str)],
) -> Result<Merged, BoundaryError> {
    let updates: Vec<(&str, &[u8])> = updates
        .iter()
        .map(|(name, content)| (*name, content.as_bytes()))
        .collect();
    run_merge_bytes(gameplay_sql, text_sql, &updates)
}

fn run_merge_bytes(
    gameplay_sql: &str,
    text_sql: &str,
    updates: &[(&str, &[u8])],
) -> Result<Merged, BoundaryError> {
    let dir = tempfile::tempdir().unwrap();
    let named: Vec<(&str, &str)> = updates.iter().map(|(name, _)| (*name, "")).collect();
    let job = job_in(dir.path(), &named);
    create_db(&job.gameplay_base, gameplay_sql);
    create_db(&job.text_base, text_sql);
    for ((name, content), path) in updates.iter().zip(job.updates.iter()) {
        assert_eq!(path.file_name().unwrap().to_str().unwrap(), *name);
        fs::write(path, content).unwrap();
    }

    let (sender, receiver) = mpsc::channel::<ProgressEvent>();
    let report = SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::to_channel(sender))?;

    Ok(Merged {
        gameplay: fs::read_to_string(&job.gameplay_dump).unwrap(),
        text: fs::read_to_string(&job.text_dump).unwrap(),
        progress: receiver.try_iter().map(|event| event.message).collect(),
        validation: report.validation,
        failed: failures(&report.failed),
    })
}

fn job_in(dir: &Path, updates: &[(&str, &str)]) -> ModpackDatabaseJob {
    ModpackDatabaseJob {
        gameplay_base: dir.join("gameplay-base.db"),
        text_base: dir.join("text-base.db"),
        updates: updates
            .iter()
            .map(|(name, _)| dir.join(name))
            .collect::<Vec<PathBuf>>(),
        gameplay_dump: dir.join("gameplay-dump.xml"),
        text_dump: dir.join("text-dump.xml"),
        scratch_dir: dir.join("scratch"),
        kept: None,
        text_tags: Vec::new(),
        owners: Vec::new(),
        withdrawn: Vec::new(),
        post_processing: None,
        stage: civ5vp_core::Stage::Modpack,
        audio: None,
    }
}

// ---------------------------------------------------------------- cache_state

const POPULATED_GAMEPLAY: &str = "CREATE TABLE Civilizations (Type text); \
     INSERT INTO Civilizations VALUES ('CIVILIZATION_ROME');";

/// The game's mod database beside the gameplay one, with one row per `(enabled, activated)`
/// and the columns the game gives that table.
fn plant_mods_database(cache: &Path, mods: &[(i64, i64)]) -> PathBuf {
    let path = cache.join("Civ5ModsDatabase.db");
    let rows: String = mods
        .iter()
        .map(|(enabled, activated)| {
            format!(
                "INSERT INTO Mods (ModID, Enabled, Activated) VALUES ('m', {enabled}, {activated});"
            )
        })
        .collect();
    create_db(
        &path,
        &format!(
            "CREATE TABLE Mods(RowID INTEGER PRIMARY KEY, ModID TEXT NOT NULL, \
             Enabled BOOL DEFAULT 0, Activated BOOL DEFAULT 0); {rows}"
        ),
    );
    path
}

/// The order the game writes them in on a launch: the mod database, then the gameplay one.
fn write_the_gameplay_database_last(mods_database: &Path, gameplay: &Path) {
    let then = fs::metadata(gameplay).unwrap().modified().unwrap();
    fs::File::options()
        .write(true)
        .open(mods_database)
        .unwrap()
        .set_modified(then - std::time::Duration::from_secs(10))
        .unwrap();
}

#[test]
fn a_pristine_cache_offers_itself_as_the_modpack_base() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("Civ5DebugDatabase.db");
    create_db(&db, POPULATED_GAMEPLAY);
    // Ticked in the Mods menu in some earlier session, which is not the same as activated:
    // every real pristine cache looked at had Enabled rows and no Activated ones.
    let mods = plant_mods_database(dir.path(), &[(1, 0), (1, 0), (0, 0)]);
    write_the_gameplay_database_last(&mods, &db);

    let state = SqliteModpackAssembler::new().cache_state(&db).unwrap();

    assert_eq!(state, CacheState::Pristine);
}

/// No Community Patch in sight: this is the modded cache the old tell called pristine, and
/// that then served as the base of every Modpack after it.
#[test]
fn a_cache_written_with_any_mod_activated_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("Civ5DebugDatabase.db");
    create_db(&db, POPULATED_GAMEPLAY);
    let mods = plant_mods_database(dir.path(), &[(1, 0), (1, 1)]);
    write_the_gameplay_database_last(&mods, &db);

    let state = SqliteModpackAssembler::new().cache_state(&db).unwrap();

    assert_eq!(state, CacheState::Modded);
}

/// The mod database moved after the gameplay one was written, so its `Activated` column no
/// longer speaks for that file: a real cache was caught with most rows flipped back to 0 and
/// the gameplay database still modded.
#[test]
fn a_cache_older_than_the_mod_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("Civ5DebugDatabase.db");
    create_db(&db, POPULATED_GAMEPLAY);
    let mods = plant_mods_database(dir.path(), &[(1, 0)]);
    write_the_gameplay_database_last(&db, &mods);

    let state = SqliteModpackAssembler::new().cache_state(&db).unwrap();

    assert_eq!(state, CacheState::Modded);
}

/// Without the mod database nothing vouches for the file, and the game writes one on every
/// launch, so the way out is the same sentence as for an unreadable cache.
#[test]
fn a_cache_with_no_usable_mod_database_tells_the_user_to_launch_the_game() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("Civ5DebugDatabase.db");
    create_db(&db, POPULATED_GAMEPLAY);
    let assembler = SqliteModpackAssembler::new();

    let missing = assembler.cache_state(&db).unwrap_err();
    assert!(missing.message().contains("Start Civilization V"));

    let mods = dir.path().join("Civ5ModsDatabase.db");
    fs::write(&mods, "this is not a database").unwrap();
    let garbled = assembler.cache_state(&db).unwrap_err();
    assert!(garbled.message().contains("Start Civilization V"));

    fs::remove_file(&mods).unwrap();
    create_db(&mods, "CREATE TABLE Mods (ModID text);");
    let unknown = assembler.cache_state(&db).unwrap_err();
    assert!(unknown.message().contains("Start Civilization V"));
}

#[test]
fn a_cache_from_a_modded_session_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("Civ5DebugDatabase.db");
    create_db(
        &db,
        "CREATE TABLE Civilizations (Type text); \
         INSERT INTO Civilizations VALUES ('CIVILIZATION_ROME'); \
         CREATE TABLE CustomModOptions (Name text);",
    );

    let state = SqliteModpackAssembler::new().cache_state(&db).unwrap();

    assert_eq!(state, CacheState::Modded);
}

#[test]
fn an_unreadable_cache_tells_the_user_to_launch_the_game() {
    let dir = tempfile::tempdir().unwrap();
    let not_a_db = dir.path().join("Civ5DebugDatabase.db");
    fs::write(&not_a_db, "this is not a database").unwrap();

    let error = SqliteModpackAssembler::new()
        .cache_state(&not_a_db)
        .unwrap_err();

    assert!(
        error.message().contains("Start Civilization V"),
        "the message must tell the user the fix: {}",
        error.message()
    );
}

#[test]
fn an_empty_civilizations_table_is_not_a_usable_base() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("Civ5DebugDatabase.db");
    create_db(&db, "CREATE TABLE Civilizations (Type text);");

    let error = SqliteModpackAssembler::new().cache_state(&db).unwrap_err();

    assert!(error.message().contains("Start Civilization V"));
}

// ---------------------------------------------------------------- applying updates

/// `<DeleteMissingReferences table="…" column="…"/>`, as Giant Earth and Firaxis's own New
/// World scenario ship it: rows that refer through a declared foreign key to a value no
/// longer in `table.column` go; rows whose reference is still there, or NULL, stay; tables
/// referring elsewhere are untouched.
#[test]
fn delete_missing_references_drops_rows_left_pointing_at_deleted_values() {
    let merged = run_merge(
        "PRAGMA foreign_keys = OFF; \
         CREATE TABLE Civilizations (Type text not null unique); \
         CREATE TABLE Leaders (Type text not null unique); \
         CREATE TABLE Civilization_Leaders (CivilizationType text, LeaderheadType text, \
             foreign key (CivilizationType) references Civilizations(Type), \
             foreign key (LeaderheadType) references Leaders(Type)); \
         CREATE TABLE Civilization_Notes (CivilizationType text, Note text, \
             foreign key (CivilizationType) references Civilizations(Type)); \
         INSERT INTO Civilizations VALUES ('CIVILIZATION_ROME'), ('CIVILIZATION_GONE'); \
         INSERT INTO Leaders VALUES ('LEADER_AUGUSTUS'); \
         INSERT INTO Civilization_Leaders VALUES \
             ('CIVILIZATION_ROME', 'LEADER_AUGUSTUS'), \
             ('CIVILIZATION_GONE', 'LEADER_AUGUSTUS'), \
             ('CIVILIZATION_ROME', 'LEADER_NOBODY'); \
         INSERT INTO Civilization_Notes VALUES (NULL, 'unattached'), ('CIVILIZATION_GONE', 'x');",
        "",
        &[(
            "DeleteMissingReferences.xml",
            "<GameData>\
               <Civilizations><Delete Type=\"CIVILIZATION_GONE\"/></Civilizations>\
               <DeleteMissingReferences table=\"Civilizations\" column=\"Type\"/>\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("CIVILIZATION_ROME"));
    assert!(
        !merged.gameplay.contains("CIVILIZATION_GONE"),
        "{}",
        merged.gameplay
    );
    assert!(
        merged.gameplay.contains("LEADER_NOBODY"),
        "a reference into Leaders is not this call's business"
    );
    assert!(
        merged.gameplay.contains("unattached"),
        "a NULL reference stays"
    );
}

#[test]
fn sql_updates_run_against_the_gameplay_database() {
    let merged = run_merge(
        "CREATE TABLE Beliefs (Type text, Cost integer);",
        "",
        &[(
            "changes.sql",
            "INSERT INTO Beliefs (Type, Cost) VALUES ('BELIEF_X', 1);\n\
             UPDATE Beliefs SET Cost = 5 WHERE Type = 'BELIEF_X';",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Type>BELIEF_X</Type>"));
    assert!(merged.gameplay.contains("<Cost>5</Cost>"));
    assert!(
        merged
            .progress
            .contains(&"Applying changes.sql.".to_string())
    );
}

/// The game hands a `.sql` to SQLite as the bytes it holds, so a mod saved in the Windows
/// code page runs as well as one in UTF-8: More Wonders for VP's NaturalWondersCivilopediaTexts.sql
/// has Windows-1252 dashes, and its pack failed to build ("stream did not contain valid UTF-8").
/// The bytes that are not UTF-8 are read as Windows-1252, and the rest of the file as UTF-8.
#[test]
fn a_sql_update_in_the_windows_code_page_runs() {
    let dir = tempfile::tempdir().unwrap();
    let job = job_in(dir.path(), &[("texts.sql", "")]);
    create_db(&job.gameplay_base, "CREATE TABLE Beliefs (Type text, Description text);");
    create_db(&job.text_base, "");
    fs::write(
        &job.updates[0],
        b"INSERT INTO Beliefs VALUES ('BELIEF_X', 'nickel\x96iron, 1779\x961783 \x97 caf\xc3\xa9');",
    )
    .unwrap();

    SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::to_channel(mpsc::channel().0))
        .unwrap();

    let gameplay = fs::read_to_string(&job.gameplay_dump).unwrap();
    assert!(
        gameplay.contains("<Description>nickel\u{2013}iron, 1779\u{2013}1783 \u{2014} café</Description>"),
        "{gameplay}"
    );
}

/// The Community Patch's FixTypeConstraints.sql rebuilds tables via CREATE `_FIX` /
/// DROP / ALTER RENAME, and the rebuilt tables carry `REFERENCES Language_en_US` clauses
/// that dangle by design - text lives in the other database and the game never enforces
/// foreign keys. Modern SQLite re-validates the whole schema on a rename and would abort;
/// the merge must run with the game's legacy rename semantics instead.
#[test]
fn a_rebuild_with_dangling_language_references_merges_like_the_games_own_sqlite() {
    let merged = run_merge(
        "CREATE TABLE Calendars (Type text, Description text);
         INSERT INTO Calendars VALUES ('CALENDAR_DEFAULT', 'TXT_KEY_DEFAULT');",
        "",
        &[(
            "FixTypeConstraints.sql",
            "CREATE TABLE Calendars_FIX (
                 Type text NOT NULL UNIQUE,
                 Description text REFERENCES Language_en_US (Tag)
             );
             INSERT INTO Calendars_FIX SELECT * FROM Calendars;
             DROP TABLE Calendars;
             ALTER TABLE Calendars_FIX RENAME TO Calendars;",
        )],
    )
    .expect("the game's own SQL must merge");

    assert!(merged.gameplay.contains("<Type>CALENDAR_DEFAULT</Type>"));
    assert!(
        merged
            .gameplay
            .contains("<Description>TXT_KEY_DEFAULT</Description>")
    );
}

/// Mods ship translations for every language; the merged localization database only holds
/// the installed ones (`IGE_ZH_CN.xml` of InGame Editor was the first real hit). Measured in the
/// loader of the game (civ5-headless `builddb`, 2026-12-21): a file with `Language_zh_CN` text,
/// `Language_en_US` text and a `Defines` row fails on "no such table: Language_zh_CN", and
/// neither its English text nor its row is there. The next file loads.
#[test]
fn text_for_a_language_this_game_does_not_have_fails_its_file() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "CREATE TABLE Language_en_US (Tag text, Text text);",
        &[
            (
                "IGE_ZH_CN.xml",
                "<GameData>\n\
                 \t<Language_zh_CN>\n\
                 \t\t<Row Tag=\"TXT_KEY_IGE\"><Text>\u{7f16}\u{8f91}\u{5668}</Text></Row>\n\
                 \t</Language_zh_CN>\n\
                 \t<Language_en_US>\n\
                 \t\t<Row Tag=\"TXT_KEY_IGE\"><Text>Editor</Text></Row>\n\
                 \t</Language_en_US>\n\
                 \t<Defines><Row Name=\"IGE_LANG\" Value=\"1\"/></Defines>\n\
                 </GameData>",
            ),
            ("next.sql", "INSERT INTO Defines (Name, Value) VALUES ('NEXT_SQL', 1);"),
        ],
    )
    .unwrap();

    assert!(!merged.text.contains("TXT_KEY_IGE"), "{}", merged.text);
    assert!(!merged.gameplay.contains("IGE_LANG"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Name>NEXT_SQL</Name>"), "{}", merged.gameplay);
    assert_eq!(
        merged.failed,
        vec![(
            "IGE_ZH_CN.xml".to_owned(),
            false,
            "it has text for a language this game does not have".to_owned()
        )]
    );
}

/// An empty block of a table that is not there asks nothing of it: measured, a file with
/// `<Language_zh_CN/>` and a `Defines` row loads.
#[test]
fn an_empty_block_of_a_table_not_there_is_no_failure() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "CREATE TABLE Language_en_US (Tag text, Text text);",
        &[(
            "empty.xml",
            "<GameData><Language_zh_CN/><NoSuchTable></NoSuchTable>\
             <Defines><Row Name=\"EMPTY_LANG\" Value=\"1\"/></Defines></GameData>",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Name>EMPTY_LANG</Name>"), "{}", merged.gameplay);
    assert_eq!(merged.failed, Vec::new());
}

#[test]
fn a_table_element_creates_the_table_with_its_constraints() {
    let merged = run_merge(
        "",
        "",
        &[(
            "schema.xml",
            "<GameData>\n\
             \t<Table name=\"MyPairs\">\n\
             \t\t<Column name=\"A\" type=\"text\" primarykey=\"true\"/>\n\
             \t\t<Column name=\"B\" type=\"integer\" primarykey=\"true\"/>\n\
             \t</Table>\n\
             \t<Table name=\"MyFlags\">\n\
             \t\t<Column name=\"ID\" type=\"integer\" primarykey=\"true\" autoincrement=\"true\"/>\n\
             \t\t<Column name=\"Enabled\" type=\"boolean\" default=\"true\"/>\n\
             \t</Table>\n\
             </GameData>",
        )],
    )
    .unwrap();

    // The composite primary key marks both columns; autoincrement and the boolean default
    // survive the round trip through the created table's real schema. Standard type names
    // come back uppercase: the bundled SQLite interns them at parse time (the game's 2010
    // SQLite preserves the declared case; the game reads both).
    assert!(
        merged
            .gameplay
            .contains("<Column name=\"A\" type=\"TEXT\" primarykey=\"true\"/>")
    );
    assert!(
        merged
            .gameplay
            .contains("<Column name=\"B\" type=\"INTEGER\" primarykey=\"true\"/>")
    );
    assert!(merged.gameplay.contains(
        "<Column name=\"ID\" type=\"INTEGER\" primarykey=\"true\" autoincrement=\"true\"/>"
    ));
    assert!(
        merged
            .gameplay
            .contains("<Column name=\"Enabled\" type=\"boolean\" default=\"true\"/>")
    );
}

#[test]
fn a_unique_column_and_a_reference_survive_into_the_pack() {
    let merged = run_merge(
        "",
        "",
        &[(
            "schema.xml",
            "<GameData>\n\
             \t<Table name=\"Hues\">\n\
             \t\t<Column name=\"ID\" type=\"integer\" primarykey=\"true\" autoincrement=\"true\"/>\n\
             \t\t<Column name=\"Type\" type=\"text\" notnull=\"true\" unique=\"true\"/>\n\
             \t</Table>\n\
             \t<Table name=\"Banners\">\n\
             \t\t<Column name=\"Type\" type=\"text\" unique=\"true\"/>\n\
             \t\t<Column name=\"Hue\" type=\"text\" reference=\"Hues(Type)\"/>\n\
             \t\t<Column name=\"Odd\" type=\"text\" reference=\"not a reference\"/>\n\
             \t</Table>\n\
             </GameData>",
        )],
    )
    .unwrap();

    // Without unique="true" the pack's table would lose the index SQLite keeps for the column,
    // and every lookup by Type would scan the table; without reference= the database
    // validation would have no foreign key to check. A reference that is not two plain names
    // is left out, as nothing could check it.
    assert!(merged.gameplay.contains(
        "<Column name=\"Type\" type=\"TEXT\" unique=\"true\" notnull=\"true\"/>"
    ));
    assert!(
        merged
            .gameplay
            .contains("<Column name=\"Type\" type=\"TEXT\" unique=\"true\"/>")
    );
    assert!(
        merged
            .gameplay
            .contains("<Column name=\"Hue\" type=\"TEXT\" reference=\"Hues(Type)\"/>")
    );
    assert!(merged.gameplay.contains("<Column name=\"Odd\" type=\"TEXT\"/>"));
}

/// The cases below were put through the game's own XML loader, so they are its rules.
///
/// `GreatPersons.Specialist` is declared `default="NULL"`, and Vox Populi's Rationalism.sql
/// selects on `Specialist IS NOT NULL`: stored as text, every row would pass.
#[test]
fn column_defaults_are_the_ones_the_game_writes() {
    let merged = run_merge(
        "",
        "",
        &[
            (
                "schema.xml",
                "<GameData>\n\
                 \t<Table name=\"People\">\n\
                 \t\t<Column name=\"Type\" type=\"text\"/>\n\
                 \t\t<Column name=\"Specialist\" type=\"text\" default=\"NULL\"/>\n\
                 \t\t<Column name=\"AltX\" type=\"integer\" default=\"NULL\"/>\n\
                 \t\t<Column name=\"Unset\" type=\"text\" default=\"\"/>\n\
                 \t\t<Column name=\"Lower\" type=\"text\" default=\"null\"/>\n\
                 \t\t<Column name=\"Name\" type=\"text\" default=\"Inf\"/>\n\
                 \t\t<Column name=\"FlagNull\" type=\"boolean\" default=\"NULL\"/>\n\
                 \t\t<Column name=\"FlagOne\" type=\"boolean\" default=\"1\"/>\n\
                 \t\t<Column name=\"FlagTrue\" type=\"boolean\" default=\"TRUE\"/>\n\
                 \t\t<Column name=\"FlagCapital\" type=\"Boolean\" default=\"true\"/>\n\
                 \t</Table>\n\
                 \t<People>\n\
                 \t\t<Row Type=\"GENERAL\"/>\n\
                 \t\t<Row Type=\"ENGINEER\" Specialist=\"SPECIALIST_ENGINEER\" AltX=\"1\"/>\n\
                 \t</People>\n\
                 </GameData>",
            ),
            (
                "rules.sql",
                "CREATE TABLE Picked (Type text, Reason text);\n\
                 INSERT INTO Picked SELECT Type, 'X' FROM People WHERE Specialist IS NOT NULL;\n\
                 INSERT INTO Picked SELECT Type, 'Y' FROM People WHERE AltX IS NOT NULL;\n\
                 INSERT INTO Picked SELECT Type, 'Z' FROM People WHERE Unset IS NOT NULL;",
            ),
        ],
    )
    .unwrap();

    assert_eq!(merged.gameplay.matches("<Type>GENERAL</Type>").count(), 1);
    assert_eq!(merged.gameplay.matches("<Type>ENGINEER</Type>").count(), 3);
    assert!(!merged.gameplay.contains(">NULL<"));
    for column in [
        "<Lower>null</Lower>",
        "<Name>Inf</Name>",
        "<FlagNull>0</FlagNull>",
        "<FlagOne>0</FlagOne>",
        "<FlagTrue>1</FlagTrue>",
        "<FlagCapital>true</FlagCapital>",
    ] {
        assert_eq!(merged.gameplay.matches(column).count(), 2, "{column}");
    }
}

/// Also the game's rules, and the same on a column of any type: `ArtDefine_Landmarks`
/// declares `TerrainContour` an integer, and Vox Populi sets it to `True`.
#[test]
fn values_are_stored_the_way_the_game_stores_them() {
    let merged = run_merge(
        "CREATE TABLE Modes (Type text, Mission text, Level integer);\n\
         INSERT INTO Modes VALUES ('MODE_SET', 'MISSION_MOVE', 0);\n\
         INSERT INTO Modes VALUES ('MODE_SET_EMPTY', 'MISSION_MOVE', 0);\n\
         INSERT INTO Modes VALUES ('MODE_MATCHED', '', 0);",
        "",
        &[
            (
                "rows.xml",
                "<GameData>\n\
                 \t<Modes>\n\
                 \t\t<Row Type=\"MODE_ELEMENT\"><Mission>NULL</Mission></Row>\n\
                 \t\t<Row Type=\"MODE_PADDED\"><Mission> NULL </Mission></Row>\n\
                 \t\t<Row Type=\"MODE_ATTRIBUTE\" Mission=\"NULL\"/>\n\
                 \t\t<Row Type=\"MODE_EMPTY\" Mission=\"\"/>\n\
                 \t\t<Row Type=\"MODE_BLANK\"><Mission>  \n  </Mission></Row>\n\
                 \t\t<Row Type=\"MODE_CLOSED\"><Mission/></Row>\n\
                 \t\t<Row Type=\"MODE_WORD\" Mission=\"Null\"/>\n\
                 \t\t<Row Type=\"MODE_TRIM\"><Mission> trimmed </Mission></Row>\n\
                 \t\t<Row Type=\"MODE_LINES\"><Mission>two\r\nlines</Mission></Row>\n\
                 \t\t<Row Type=\"MODE_KEPT\" Mission=\" kept \"/>\n\
                 \t\t<Row Type=\"MODE_TRUE\" Level=\"True\" Mission=\"FALSE\"/>\n\
                 \t\t<Update>\n\
                 \t\t\t<Set Mission=\"NULL\"/>\n\
                 \t\t\t<Where Type=\"MODE_SET\"/>\n\
                 \t\t</Update>\n\
                 \t\t<Update>\n\
                 \t\t\t<Set Mission=\"\"/>\n\
                 \t\t\t<Where Type=\"MODE_SET_EMPTY\"/>\n\
                 \t\t</Update>\n\
                 \t\t<Update>\n\
                 \t\t\t<Set Level=\"7\"/>\n\
                 \t\t\t<Where Mission=\"\"/>\n\
                 \t\t</Update>\n\
                 \t</Modes>\n\
                 </GameData>",
            ),
            (
                "rules.sql",
                "CREATE TABLE Unset (Type text);\n\
                 INSERT INTO Unset SELECT Type || '_UNSET' FROM Modes WHERE Mission IS NULL;",
            ),
        ],
    )
    .unwrap();

    for unset in [
        "MODE_ELEMENT",
        "MODE_PADDED",
        "MODE_ATTRIBUTE",
        "MODE_EMPTY",
        "MODE_BLANK",
        "MODE_CLOSED",
        "MODE_SET",
        "MODE_SET_EMPTY",
    ] {
        assert!(
            merged
                .gameplay
                .contains(&format!("<Type>{unset}_UNSET</Type>")),
            "{unset}"
        );
    }
    assert!(!merged.gameplay.contains("MODE_WORD_UNSET"));
    assert!(merged.gameplay.contains("<Mission>Null</Mission>"));
    assert!(merged.gameplay.contains("<Mission>trimmed</Mission>"));
    assert!(merged.gameplay.contains("<Mission>two\r\nlines</Mission>"));
    assert!(merged.gameplay.contains("<Mission> kept </Mission>"));
    assert!(merged.gameplay.contains("<Level>1</Level>"));
    assert!(merged.gameplay.contains("<Mission>0</Mission>"));
    assert!(
        !merged.gameplay.contains("<Level>7</Level>"),
        "an empty condition is NULL, which matches nothing"
    );
    assert!(!merged.gameplay.contains(">NULL<"));
}

#[test]
fn row_values_come_from_attributes_and_elements_alike() {
    let merged = run_merge(
        "CREATE TABLE Traits (Type text, IsFree boolean, Level integer);",
        "",
        &[(
            "rows.xml",
            "<GameData>\n\
             \t<Traits>\n\
             \t\t<Row Type=\"TRAIT_A\">\n\
             \t\t\t<IsFree>true</IsFree>\n\
             \t\t\t<Level>3</Level>\n\
             \t\t</Row>\n\
             \t</Traits>\n\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Type>TRAIT_A</Type>"));
    // true on a boolean-declared column is stored - and therefore dumped - as 1.
    assert!(merged.gameplay.contains("<IsFree>1</IsFree>"));
    assert!(merged.gameplay.contains("<Level>3</Level>"));
}

#[test]
fn replace_overwrites_and_insert_or_ignore_defers() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer); \
         INSERT INTO Defines VALUES ('X', 1);",
        "",
        &[(
            "defines.xml",
            "<GameData>\n\
             \t<Defines>\n\
             \t\t<Replace Name=\"X\" Value=\"2\"/>\n\
             \t\t<InsertOrIgnore Name=\"X\" Value=\"9\"/>\n\
             \t</Defines>\n\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Value>2</Value>"));
    assert!(!merged.gameplay.contains("<Value>9</Value>"));
}

/// `<InsertOrAbort>`, which the game's own Brave New World data uses, inserts like `<Row>`:
/// a mod that copied rows from those files failed the whole build on it (found 2026-12-05).
#[test]
fn insert_or_abort_inserts_like_a_row() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "",
        &[(
            "abort.xml",
            "<GameData>\n\
             \t<Defines>\n\
             \t\t<InsertOrAbort Name=\"X\" Value=\"4\"/>\n\
             \t</Defines>\n\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Value>4</Value>"));
}

#[test]
fn update_changes_only_the_matching_rows() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer); \
         INSERT INTO Defines VALUES ('X', 1); \
         INSERT INTO Defines VALUES ('Y', 1);",
        "",
        &[(
            "update.xml",
            "<GameData>\n\
             \t<Defines>\n\
             \t\t<Update>\n\
             \t\t\t<Where Name=\"X\"/>\n\
             \t\t\t<Set>\n\
             \t\t\t\t<Value>7</Value>\n\
             \t\t\t</Set>\n\
             \t\t</Update>\n\
             \t</Defines>\n\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Value>7</Value>"));
    assert!(merged.gameplay.contains("<Value>1</Value>"));
}

#[test]
fn delete_removes_matching_rows_or_everything() {
    let with_condition = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer); \
         INSERT INTO Defines VALUES ('X', 1); \
         INSERT INTO Defines VALUES ('Y', 2);",
        "",
        &[(
            "delete.xml",
            "<GameData><Defines><Delete Name=\"X\"/></Defines></GameData>",
        )],
    )
    .unwrap();
    assert!(!with_condition.gameplay.contains("<Name>X</Name>"));
    assert!(with_condition.gameplay.contains("<Name>Y</Name>"));

    let delete_all = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer); \
         INSERT INTO Defines VALUES ('X', 1); \
         INSERT INTO Defines VALUES ('Y', 2);",
        "",
        &[(
            "delete.xml",
            "<GameData><Defines><Delete/></Defines></GameData>",
        )],
    )
    .unwrap();
    assert!(!delete_all.gameplay.contains("<Name>"));
}

#[test]
fn language_tables_route_to_the_localization_database() {
    let merged = run_merge(
        "",
        "CREATE TABLE Language_en_US (Tag text, Text text, Gender text, Plurality text);",
        &[(
            "text.xml",
            "<GameData>\n\
             \t<Language_en_US>\n\
             \t\t<Row Tag=\"TXT_KEY_A\">\n\
             \t\t\t<Text>Hello</Text>\n\
             \t\t</Row>\n\
             \t</Language_en_US>\n\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(merged.text.contains("\t\t<Replace Tag=\"TXT_KEY_A\">"));
    assert!(merged.text.contains("\t\t\t\tHello"));
    assert!(!merged.gameplay.contains("TXT_KEY_A"));
}

/// The map scripts' scan-time strings: only what the merge added, in every language that
/// has it - a string the game's own text already holds is never handed back to be written
/// over, and a tag nobody defines is simply absent.
#[test]
fn the_merge_hands_back_the_requested_strings_it_added() {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job_in(dir.path(), &[("MapText.xml", "")]);
    job.text_tags = vec![
        "TXT_KEY_TECTONIC".to_owned(),
        "TXT_KEY_BASE".to_owned(),
        "TXT_KEY_NOWHERE".to_owned(),
    ];
    create_db(&job.gameplay_base, "");
    create_db(
        &job.text_base,
        "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text, Gender text, Plurality text);\
         CREATE TABLE Language_DE_DE (Tag text PRIMARY KEY, Text text, Gender text, Plurality text);\
         INSERT INTO Language_en_US (Tag, Text) VALUES ('TXT_KEY_BASE', 'Base');",
    );
    fs::write(
        &job.updates[0],
        "<GameData>\
         <Language_en_US>\
         <Replace Tag=\"TXT_KEY_TECTONIC\"><Text>Tectonic</Text></Replace>\
         <Replace Tag=\"TXT_KEY_BASE\"><Text>Base, changed</Text></Replace>\
         <Replace Tag=\"TXT_KEY_UNASKED\"><Text>Unasked</Text></Replace>\
         </Language_en_US>\
         <Language_DE_DE><Replace Tag=\"TXT_KEY_TECTONIC\"><Text>Tektonik</Text></Replace></Language_DE_DE>\
         </GameData>",
    )
    .unwrap();

    let added = SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap()
        .added_texts;

    let added: Vec<(&str, &str, &str)> = added
        .iter()
        .map(|text| {
            (
                text.language.as_str(),
                text.tag.as_str(),
                text.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        added,
        [
            ("en_US", "TXT_KEY_TECTONIC", "Tectonic"),
            ("DE_DE", "TXT_KEY_TECTONIC", "Tektonik"),
        ]
    );
}

#[test]
fn language_table_spelling_does_not_silently_drop_translations_from_the_dump() {
    let merged = run_merge(
        "",
        "CREATE TABLE language_fr_FR (Tag text PRIMARY KEY, Text text);",
        &[("French.xml", "<GameData><Language_FR_FR><Replace Tag=\"TXT_KEY_TEST\"><Text>Bonjour</Text></Replace></Language_FR_FR></GameData>")],
    ).unwrap();
    assert!(
        merged.text.contains("TXT_KEY_TEST"),
        "translation was applied but lost from the dump"
    );
    assert!(merged.text.contains("Bonjour"));
}

// ---------------------------------------------------------------- a file that fails

/// Measured in the game (2026-12-21, Vox Populi 5.5.1 and a probe mod ticked in the Mods menu,
/// the values read with `GameInfo.Defines`): an `.sql` whose second statement names a table
/// that is not there keeps the row of its first statement and not that of its third. The game
/// runs a file up to its first failing statement, skips the rest, and goes on with the next.
#[test]
fn an_sql_file_runs_up_to_its_failing_statement_and_the_next_file_runs() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "",
        &[
            (
                "probe.sql",
                "INSERT INTO Defines (Name, Value) VALUES ('PROBE_SQL_A', 1);\n\
                 INSERT INTO NoSuchTableAtAll (Name) VALUES ('PROBE_SQL_B');\n\
                 INSERT INTO Defines (Name, Value) VALUES ('PROBE_SQL_C', 3);",
            ),
            ("next.sql", "INSERT INTO Defines (Name, Value) VALUES ('NEXT_SQL', 4);"),
        ],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Name>PROBE_SQL_A</Name>"), "{}", merged.gameplay);
    assert!(!merged.gameplay.contains("PROBE_SQL_C"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Name>NEXT_SQL</Name>"), "the next file still runs");
    assert_eq!(
        merged.failed,
        vec![("probe.sql".to_owned(), true, "a table it needs is not there".to_owned())]
    );
}

/// Measured in the game too: an `.xml` with a `Defines` row, then a row whose `Name` is already
/// there (`MAX_CITY_HIT_POINTS`), then another row, adds none of the three, and the value
/// already there stays 250. The game takes such a file back whole and goes on with the next.
#[test]
fn an_xml_file_with_a_row_already_there_is_taken_back_whole() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer); \
         INSERT INTO Defines VALUES ('MAX_CITY_HIT_POINTS', 250);",
        "",
        &[
            (
                "probe.xml",
                "<GameData><Defines>\
                   <Row Name=\"PROBE_XML_A\" Value=\"1\"/>\
                   <Row Name=\"MAX_CITY_HIT_POINTS\" Value=\"2\"/>\
                   <Row Name=\"PROBE_XML_C\" Value=\"3\"/>\
                 </Defines></GameData>",
            ),
            (
                "next.xml",
                "<GameData><Defines><Row Name=\"NEXT_XML\" Value=\"4\"/></Defines></GameData>",
            ),
        ],
    )
    .unwrap();

    assert!(!merged.gameplay.contains("PROBE_XML_A"), "{}", merged.gameplay);
    assert!(!merged.gameplay.contains("PROBE_XML_C"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Value>250</Value>"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Name>NEXT_XML</Name>"), "the next file still runs");
    assert_eq!(
        merged.failed,
        vec![("probe.xml".to_owned(), false, "it adds rows that are already there".to_owned())]
    );
}

/// Measured in the game too: an `.xml` that adds a row, changes it, then names a table that is
/// not there, and adds another row after, leaves neither row - the change goes with them. Its
/// text goes too: the text database is taken back with the gameplay one.
#[test]
fn an_xml_file_naming_a_table_not_there_is_taken_back_whole() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);",
        &[(
            "probe2.xml",
            "<GameData>\
               <Language_en_US><Row Tag=\"TXT_KEY_PROBE_XML2\" Text=\"Probe\"/></Language_en_US>\
               <Defines><Row Name=\"PROBE_XML2_A\" Value=\"1\"/></Defines>\
               <Defines><Update><Where Name=\"PROBE_XML2_A\"/><Set Value=\"2\"/></Update></Defines>\
               <NoSuchXmlTable><Row Name=\"PROBE_XML2_B\"/></NoSuchXmlTable>\
               <Defines><Row Name=\"PROBE_XML2_C\" Value=\"3\"/></Defines>\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(!merged.gameplay.contains("PROBE_XML2"), "{}", merged.gameplay);
    assert!(!merged.text.contains("TXT_KEY_PROBE_XML2"), "{}", merged.text);
    assert_eq!(
        merged.failed,
        vec![("probe2.xml".to_owned(), false, "a table it needs is not there".to_owned())]
    );
}

/// A table an `.xml` declares goes with the rest of it when it is taken back, and the files
/// after it do not find it.
#[test]
fn a_table_an_xml_file_taken_back_declares_goes_too() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer); \
         INSERT INTO Defines VALUES ('KEPT', 1);",
        "",
        &[
            (
                "tables.xml",
                "<GameData>\
                   <Table name=\"Probe_Settings\"><Column name=\"Type\" type=\"text\"/></Table>\
                   <Probe_Settings><Row Type=\"SETTING_A\"/></Probe_Settings>\
                   <Defines><Row Name=\"KEPT\" Value=\"2\"/></Defines>\
                 </GameData>",
            ),
            ("settings.sql", "INSERT INTO Probe_Settings (Type) VALUES ('SETTING_B');"),
        ],
    )
    .unwrap();

    assert!(!merged.gameplay.contains("Probe_Settings"), "{}", merged.gameplay);
    assert_eq!(
        merged.failed,
        vec![
            ("tables.xml".to_owned(), false, "it adds rows that are already there".to_owned()),
            ("settings.sql".to_owned(), true, "a table it needs is not there".to_owned()),
        ]
    );
}

/// A file that opens a transaction of its own and fails inside it keeps what it ran, as any
/// `.sql` does, and the files after it go on in that transaction.
#[test]
fn a_file_failing_inside_its_own_transaction_keeps_what_it_ran() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "",
        &[
            (
                "own.sql",
                "BEGIN TRANSACTION;\n\
                 INSERT INTO Defines (Name, Value) VALUES ('OWN_A', 1);\n\
                 INSERT INTO NoSuchTableAtAll (Name) VALUES ('OWN_B');\n\
                 INSERT INTO Defines (Name, Value) VALUES ('OWN_C', 3);\n\
                 COMMIT;",
            ),
            (
                "next.xml",
                "<GameData><Defines><Row Name=\"NEXT_XML\" Value=\"4\"/></Defines></GameData>",
            ),
        ],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Name>OWN_A</Name>"), "{}", merged.gameplay);
    assert!(!merged.gameplay.contains("OWN_C"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Name>NEXT_XML</Name>"), "{}", merged.gameplay);
    assert_eq!(
        merged.failed,
        vec![("own.sql".to_owned(), true, "a table it needs is not there".to_owned())]
    );
}

/// The columns `.sql` files add are queued and written into the schema in one go. A second
/// column of the same name fails at its own statement, keeping the first and skipping what
/// follows it; an `.xml` on the table taken back after that does not take the column back.
#[test]
fn columns_added_before_a_failure_stay() {
    let merged = run_merge(
        "CREATE TABLE Units (Type text PRIMARY KEY, Cost integer); \
         INSERT INTO Units VALUES ('UNIT_A', 40);",
        "",
        &[
            (
                "columns.sql",
                "ALTER TABLE Units ADD COLUMN Moves integer DEFAULT 2;\n\
                 ALTER TABLE Units ADD COLUMN Moves integer DEFAULT 3;\n\
                 ALTER TABLE Units ADD COLUMN Strength integer DEFAULT 1;",
            ),
            (
                "units.xml",
                "<GameData><Units>\
                   <Row Type=\"UNIT_B\" Cost=\"50\" Moves=\"4\"/>\
                   <Row Type=\"UNIT_A\" Cost=\"60\"/>\
                 </Units></GameData>",
            ),
            ("moves.sql", "UPDATE Units SET Moves = Moves + 1;"),
        ],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Moves>3</Moves>"), "{}", merged.gameplay);
    assert!(!merged.gameplay.contains("Strength"), "{}", merged.gameplay);
    assert!(!merged.gameplay.contains("UNIT_B"), "{}", merged.gameplay);
    assert_eq!(
        merged.failed,
        vec![
            ("columns.sql".to_owned(), true, "it adds a column that is already there".to_owned()),
            ("units.xml".to_owned(), false, "it adds rows that are already there".to_owned()),
        ]
    );
}

/// Measured in the loader of the game (civ5-headless `builddb`, 2026-12-21): a `<Table>` of
/// `Defines`, which is there already, fails ("table Defines already exists"), and the row the
/// same file adds is not there. The next file loads.
#[test]
fn a_table_that_is_there_already_fails_its_file() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "",
        &[
            (
                "table_exists.xml",
                "<GameData><Table name=\"Defines\"><Column name=\"Name\" type=\"text\"/>\
                 <Column name=\"Value\" type=\"integer\"/></Table>\
                 <Defines><Row Name=\"TABLE_EXISTS\" Value=\"1\"/></Defines></GameData>",
            ),
            ("next.sql", "INSERT INTO Defines (Name, Value) VALUES ('NEXT_SQL', 1);"),
        ],
    )
    .unwrap();

    assert!(!merged.gameplay.contains("TABLE_EXISTS"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Name>NEXT_SQL</Name>"), "{}", merged.gameplay);
    assert_eq!(
        merged.failed,
        vec![("table_exists.xml".to_owned(), false, "it adds a table that is already there".to_owned())]
    );
}

/// A table declared `ON CONFLICT ROLLBACK` and a trigger that raises `ROLLBACK`, made by one
/// file, met by those after it.
const ROLLING_BACK: &str = "CREATE TABLE RvRb (Name text PRIMARY KEY ON CONFLICT ROLLBACK);\n\
     CREATE TABLE RvTrig (Name text);\n\
     CREATE TRIGGER RvTrigRb BEFORE INSERT ON RvTrig WHEN NEW.Name = 'bad' \
     BEGIN SELECT RAISE(ROLLBACK, 'rv nope'); END;\n\
     INSERT INTO RvRb VALUES ('X');";

/// Measured in the loader of the game: a statement that meets a table declared `ON CONFLICT
/// ROLLBACK`, or a trigger that raises `ROLLBACK`, takes back only itself, as the game runs each
/// statement of an `.sql` on its own. The statement before it stays, the rest of the file is
/// skipped, and an `.xml` that meets one is taken back whole. The files before and after load.
#[test]
fn a_schema_that_can_roll_back_takes_back_only_what_it_does_in_the_game() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "",
        &[
            ("rb_table.sql", ROLLING_BACK),
            ("ok.xml", "<GameData><Defines><Row Name=\"RV_OK_XML\" Value=\"1\"/></Defines></GameData>"),
            (
                "rb_xml.xml",
                "<GameData><Defines><Row Name=\"RV_RBX_A\" Value=\"1\"/></Defines>\
                 <RvRb><Row Name=\"X\"/></RvRb></GameData>",
            ),
            (
                "rb_use.sql",
                "INSERT INTO Defines (Name, Value) VALUES ('RV_RB_BEFORE', 1);\n\
                 INSERT INTO RvRb VALUES ('X');\n\
                 INSERT INTO Defines (Name, Value) VALUES ('RV_RB_AFTER', 1);",
            ),
            (
                "trig_use.sql",
                "INSERT INTO Defines (Name, Value) VALUES ('RV_TR_BEFORE', 1);\n\
                 INSERT INTO RvTrig VALUES ('bad');\n\
                 INSERT INTO Defines (Name, Value) VALUES ('RV_TR_AFTER', 1);",
            ),
            (
                "trig_xml.xml",
                "<GameData><Defines><Row Name=\"RV_TRX_A\" Value=\"1\"/></Defines>\
                 <RvTrig><Row Name=\"bad\"/></RvTrig></GameData>",
            ),
            ("last.sql", "INSERT INTO Defines (Name, Value) VALUES ('RV_LAST', 1);"),
        ],
    )
    .unwrap();

    for kept in ["RV_OK_XML", "RV_RB_BEFORE", "RV_TR_BEFORE", "RV_LAST"] {
        assert!(merged.gameplay.contains(&format!("<Name>{kept}</Name>")), "{kept}: {}", merged.gameplay);
    }
    for gone in ["RV_RBX_A", "RV_RB_AFTER", "RV_TR_AFTER", "RV_TRX_A"] {
        assert!(!merged.gameplay.contains(gone), "{gone}: {}", merged.gameplay);
    }
    assert_eq!(
        merged.failed,
        vec![
            ("rb_xml.xml".to_owned(), false, "it adds rows that are already there".to_owned()),
            ("rb_use.sql".to_owned(), true, "it adds rows that are already there".to_owned()),
            ("trig_use.sql".to_owned(), true, String::new()),
            ("trig_xml.xml".to_owned(), false, String::new()),
        ]
    );
}

/// A file that begins a transaction and fails before its `COMMIT` leaves it open. Measured in
/// the loader of the game: the files after it load in it, the `BEGIN` of a later file fails
/// ("cannot start a transaction within a transaction"), and an `.xml` that fails in it takes
/// back all of it - the rows of the file that began it and of every file since. The files after
/// that load on their own.
#[test]
fn an_xml_failing_in_a_transaction_a_mod_left_open_takes_back_all_of_it() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer); \
         INSERT INTO Defines VALUES ('MAX_CITY_HIT_POINTS', 250);",
        "",
        &[
            (
                "own.sql",
                "BEGIN TRANSACTION;\n\
                 INSERT INTO Defines (Name, Value) VALUES ('OWN_A', 1);\n\
                 INSERT INTO NoSuchTableAtAll (Name) VALUES ('OWN_B');\n\
                 COMMIT;",
            ),
            (
                "own2.sql",
                "BEGIN TRANSACTION;\n\
                 INSERT INTO Defines (Name, Value) VALUES ('OWN2_A', 1);\n\
                 COMMIT;",
            ),
            ("ok.sql", "INSERT INTO Defines (Name, Value) VALUES ('IN_IT', 1);"),
            (
                "fail.xml",
                "<GameData><Defines><Row Name=\"FAIL_XML\" Value=\"1\"/>\
                 <Row Name=\"MAX_CITY_HIT_POINTS\" Value=\"2\"/></Defines></GameData>",
            ),
            ("after.sql", "INSERT INTO Defines (Name, Value) VALUES ('AFTER', 1);"),
        ],
    )
    .unwrap();

    for gone in ["OWN_A", "OWN2_A", "IN_IT", "FAIL_XML"] {
        assert!(!merged.gameplay.contains(gone), "{gone}: {}", merged.gameplay);
    }
    assert!(merged.gameplay.contains("<Name>AFTER</Name>"), "{}", merged.gameplay);
    assert_eq!(
        merged.failed,
        vec![
            ("own.sql".to_owned(), true, "a table it needs is not there".to_owned()),
            ("own2.sql".to_owned(), true, "a file before it left a transaction open".to_owned()),
            (
                "fail.xml".to_owned(),
                false,
                "it adds rows that are already there; with it, the game takes back all that was \
                 loaded since own.sql, which left a transaction open"
                    .to_owned()
            ),
        ]
    );
}

/// A file that fails comes back with whose it is, for the Core to say: the mod the job names,
/// or nobody for what the launcher installs - WorkerPlanner.sql of Vox Populi 5.5 failed for
/// a player on rows the base already had (2026-12-02) - with what SQLite said, for the log.
/// Either way the build goes on.
#[test]
fn a_failing_file_comes_back_with_whose_it_is() {
    let failing = |folder: &str, owner: Option<&str>| {
        let dir = tempfile::tempdir().unwrap();
        let mut job = job_in(dir.path(), &[]);
        create_db(
            &job.gameplay_base,
            "CREATE TABLE InterfaceModes (Type text UNIQUE);
             INSERT INTO InterfaceModes VALUES ('INTERFACEMODE_WORKER_PLANNER');",
        );
        create_db(&job.text_base, "");
        let file = dir.path().join(folder).join("WorkerPlanner.sql");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            &file,
            "INSERT INTO InterfaceModes (Type) VALUES ('INTERFACEMODE_WORKER_PLANNER');",
        )
        .unwrap();
        job.updates = vec![file.clone()];
        job.owners = vec![owner.map(str::to_owned)];
        let report = SqliteModpackAssembler::new()
            .merge_and_dump(&job, &ProgressReporter::silent())
            .unwrap();
        (file, report.failed)
    };

    let (file, installed) = failing("(1) Community Patch/Database Changes", None);
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].path, file);
    assert_eq!(installed[0].owner, None);
    assert!(installed[0].kept_before);
    assert_eq!(installed[0].reason, "it adds rows that are already there");
    assert!(installed[0].detail.contains("UNIQUE constraint failed"), "{}", installed[0].detail);

    let (_, theirs) = failing("My Mod (v 2)/SQL", Some("My Mod"));
    assert_eq!(theirs[0].owner.as_deref(), Some("My Mod"));
}

/// A copy of the game data that holds the Community Patch already makes the files of the
/// Community Patch fail on it. The merge goes on from a failing file, so the copy is refused
/// before the first one, with the step to take on the page and every step on hover.
#[test]
fn a_base_that_holds_the_community_patch_is_refused_with_the_steps() {
    let error = run_merge(
        "CREATE TABLE CustomModOptions (Name text PRIMARY KEY, Value integer);",
        "",
        &[("cp.sql", "INSERT INTO CustomModOptions VALUES ('BALANCE_CORE', 1);")],
    )
    .unwrap_err();

    assert!(
        error.message().contains("already holds part of the Community Patch. Press 'Clear stored data'"),
        "{}",
        error.message()
    );
    assert!(error.help().unwrap().contains("Start Civilization V once without mods"));
}

/// A file of the installed mods that fails is said by every build: the data they leave is not
/// kept for the next build then, which would start from it without saying so.
#[test]
fn a_failing_file_of_the_installed_mods_is_said_by_every_build() {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job_in(dir.path(), &[("vp.sql", ""), ("mine.sql", "")]);
    job.owners = vec![None, Some("Mine".to_owned())];
    job.kept = Some(dir.path().join("kept"));
    create_db(&job.gameplay_base, "CREATE TABLE Units (Type text UNIQUE, Cost integer);");
    create_db(&job.text_base, "");
    fs::write(&job.updates[0], "INSERT INTO NoSuchTableAtAll VALUES (1);").unwrap();
    fs::write(&job.updates[1], "INSERT INTO Units VALUES ('UNIT_A', 40);").unwrap();
    for _ in 0..2 {
        let (sender, receiver) = mpsc::channel::<ProgressEvent>();
        let report = SqliteModpackAssembler::new()
            .merge_and_dump(&job, &ProgressReporter::to_channel(sender))
            .unwrap();
        assert!(!receiver.try_iter().any(|event| event.message.contains("not merged again")));
        assert_eq!(
            failures(&report.failed),
            vec![("vp.sql".to_owned(), true, "a table it needs is not there".to_owned())]
        );
    }
}

/// The map tables of the game, a map of its own, and - for a player who owns it - a DLC's.
fn maps_base(with_dlc: bool) -> String {
    let dlc = if with_dlc {
        "INSERT INTO Map_Folders VALUES ('MAP_FOLDER_SP_DLC_1', 'TXT_KEY_DLC_1', 1); \
         INSERT INTO Maps VALUES ('MAP_BERING', 'MAP_FOLDER_SP_DLC_1', NULL); \
         INSERT INTO Maps VALUES ('MAP_BRITISH_ISLES', 'MAP_FOLDER_SP_DLC_1', NULL);"
    } else {
        ""
    };
    format!(
        "CREATE TABLE Map_Folders (Type text PRIMARY KEY, Title text, IconIndex integer); \
         CREATE TABLE Maps (Type text PRIMARY KEY, FolderType text, Note text); \
         INSERT INTO Maps VALUES ('MAP_EARTH', NULL, NULL); {dlc} \
         INSERT INTO Maps VALUES ('MAP_AFRICA', NULL, NULL);"
    )
}

/// What the DLC's data file inserts, and what a mod that blocks it adds back.
const DLC_MAPS: &str = "<GameData><Map_Folders><Row><Type>MAP_FOLDER_SP_DLC_1</Type>\
     <Title>TXT_KEY_DLC_1</Title><IconIndex>1</IconIndex></Row></Map_Folders>\
     <Maps><Row Type=\"MAP_BERING\" FolderType=\"MAP_FOLDER_SP_DLC_1\"/>\
     <Row Type=\"MAP_BRITISH_ISLES\"><FolderType>MAP_FOLDER_SP_DLC_1</FolderType></Row></Maps>\
     </GameData>";

/// The dumps and progress of a merge of `DLC_MAPS` as a mod's update over `maps_base`, with
/// the DLC's own copy of it taken out first where `withdrawn`.
fn merge_over_maps(with_dlc: bool, withdrawn: bool) -> Merged {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job_in(dir.path(), &[("EMP_Maps.xml", DLC_MAPS)]);
    create_db(&job.gameplay_base, &maps_base(with_dlc));
    create_db(&job.text_base, "");
    fs::write(&job.updates[0], DLC_MAPS).unwrap();
    if withdrawn {
        let dlc_file = dir.path().join("Civ5Maps_DLC_SP_Maps.xml");
        fs::write(&dlc_file, DLC_MAPS).unwrap();
        job.withdrawn = vec![dlc_file];
    }
    let (sender, receiver) = mpsc::channel::<ProgressEvent>();
    let report = SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::to_channel(sender))
        .unwrap();
    Merged {
        gameplay: fs::read_to_string(&job.gameplay_dump).unwrap(),
        text: fs::read_to_string(&job.text_dump).unwrap(),
        progress: receiver.try_iter().map(|event| event.message).collect(),
        validation: report.validation,
        failed: failures(&report.failed),
    }
}

#[test]
fn a_blocked_dlc_is_left_out_so_owning_it_makes_no_difference() {
    let without = merge_over_maps(false, false);
    let owned = merge_over_maps(true, true);
    assert_eq!(owned.gameplay, without.gameplay, "the same pack, DLC or not");
    assert_eq!(owned.text, without.text);
    // The mod's rows, once each, after the game's own - where the game adds them.
    let bering = owned.gameplay.find("MAP_BERING").unwrap();
    assert!(owned.gameplay.find("MAP_AFRICA").unwrap() < bering);
    assert_eq!(owned.gameplay.matches("<Type>MAP_BERING</Type>").count(), 1);
    assert!(
        owned
            .progress
            .contains(&"Civ5Maps_DLC_SP_Maps.xml is from a DLC that a mod blocks, so it is left out, as in the game.".to_string()),
        "progress lines: {:?}",
        owned.progress
    );
    assert_eq!(owned.failed, Vec::new());

    // Not left out, the rows of the DLC stay where the base has them, and the file of the
    // mod, adding them again, is taken back whole.
    let kept = merge_over_maps(true, false);
    assert_ne!(kept.gameplay, without.gameplay);
    assert_eq!(
        kept.failed,
        vec![("EMP_Maps.xml".to_owned(), false, "it adds rows that are already there".to_owned())]
    );
}

#[test]
fn an_update_matching_nothing_is_not_an_error() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "",
        &[(
            "update.xml",
            "<GameData>\n\
             <Defines><Update><Where Name=\"NOPE\"/><Set Value=\"9\"/></Update></Defines>\n\
             </GameData>",
        )],
    );

    assert!(merged.is_ok());
}

// ------------------------------------------------------- what the reader of the game takes

/// The merge of one `.xml` of `bytes` onto a `Defines` and an English text table, then of an
/// `.sql` that adds `NEXT_SQL`.
fn read_as_the_game(bytes: &[u8]) -> Merged {
    let merged = run_merge_bytes(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);",
        &[
            ("odd.xml", bytes),
            ("next.sql", b"INSERT INTO Defines (Name, Value) VALUES ('NEXT_SQL', 1);"),
        ],
    )
    .unwrap();
    assert!(merged.gameplay.contains("<Name>NEXT_SQL</Name>"), "{}", merged.gameplay);
    merged
}

// Each of these files loaded in the loader of the game (civ5-headless `builddb`, which runs
// `Database::XMLSerializer::Load`, 2026-12-21), its row there and nothing in Database.log.

/// A byte that is not UTF-8 in a file that says it is: the game stores the byte as it is. The
/// merge reads it as the Windows-1252 character it stands for, as it reads an `.sql`.
#[test]
fn bytes_that_are_not_utf8_in_an_xml_are_read_as_windows_1252() {
    let merged = read_as_the_game(
        b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<GameData>\
          <Defines><Row Name=\"LATIN1\" Value=\"1\"/></Defines>\
          <Language_en_US><Row Tag=\"TXT_KEY_LATIN1\" Text=\"caf\xe9 \x96 dash\"/></Language_en_US>\
          </GameData>",
    );
    assert!(merged.gameplay.contains("<Name>LATIN1</Name>"), "{}", merged.gameplay);
    assert!(merged.text.contains("caf\u{e9} \u{2013} dash"), "{}", merged.text);
    assert_eq!(merged.failed, Vec::new());
}

/// `&nbsp;` is no entity of XML: the game keeps it as it is written, as it keeps `&;`, `&amp`
/// without its `;`, and what the known references stand for.
#[test]
fn an_unknown_entity_stays_as_it_is_written() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"NBSP\" Value=\"1\"/></Defines><Language_en_US>\
          <Row Tag=\"TXT_KEY_NBSP\" Text=\"a&nbsp;b &;c &amp d &amp;&lt;&#233;&#x2013;\"/>\
          <Row Tag=\"TXT_KEY_NBSP_TEXT\"><Text>a&nbsp;b</Text></Row>\
          </Language_en_US></GameData>",
    );
    assert!(merged.gameplay.contains("<Name>NBSP</Name>"), "{}", merged.gameplay);
    assert!(
        merged
            .text
            .contains("\ta&amp;nbsp;b &amp;;c &amp;amp d &amp;&lt;\u{e9}\u{2013}\n"),
        "{}",
        merged.text
    );
    assert!(merged.text.contains("\ta&amp;nbsp;b\n"), "{}", merged.text);
    assert_eq!(merged.failed, Vec::new());
}

/// An `&` that starts nothing - "Tom & Jerry" - stays an `&`.
#[test]
fn a_bare_ampersand_stays_as_it_is_written() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"AMP\" Value=\"1\"/></Defines><Language_en_US>\
          <Row Tag=\"TXT_KEY_AMP\" Text=\"Tom & Jerry\"/>\
          <Row Tag=\"TXT_KEY_AMP_TEXT\"><Text>Tom & Jerry</Text></Row>\
          </Language_en_US></GameData>",
    );
    assert!(merged.gameplay.contains("<Name>AMP</Name>"), "{}", merged.gameplay);
    assert_eq!(merged.text.matches("Tom &amp; Jerry").count(), 2, "{}", merged.text);
    assert_eq!(merged.failed, Vec::new());
}

/// An end tag closes the element open last, whatever it names: `</Defines>` after an open
/// `<Row>` closes the row, so the next row is still in `Defines`.
#[test]
fn an_end_tag_naming_another_element_closes_the_one_open() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"MISMATCH_A\" Value=\"1\"></Defines>\
          <Row Name=\"MISMATCH_B\" Value=\"2\"/></GameData>",
    );
    assert!(merged.gameplay.contains("<Name>MISMATCH_A</Name>"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Name>MISMATCH_B</Name>"), "{}", merged.gameplay);
    assert_eq!(merged.failed, Vec::new());
}

/// A file that ends with elements open, or in the middle of a tag or a comment, loads what is
/// complete.
#[test]
fn a_file_ending_with_elements_open_loads_what_is_complete() {
    let open = read_as_the_game(b"<GameData><Defines><Row Name=\"OPEN\" Value=\"1\"/>");
    assert!(open.gameplay.contains("<Name>OPEN</Name>"), "{}", open.gameplay);
    assert_eq!(open.failed, Vec::new());

    let cut = read_as_the_game(
        b"<GameData><Defines><Row Name=\"CUT_A\" Value=\"1\"/><Row Name=\"CUT_B\" Val",
    );
    assert!(cut.gameplay.contains("<Name>CUT_A</Name>"), "{}", cut.gameplay);
    assert!(!cut.gameplay.contains("CUT_B"), "{}", cut.gameplay);
    assert_eq!(cut.failed, Vec::new());

    let comment = read_as_the_game(
        b"<GameData><Defines><Row Name=\"COMMENT_A\" Value=\"1\"/><!-- never closed \
          <Row Name=\"COMMENT_B\" Value=\"1\"/></Defines></GameData>",
    );
    assert!(comment.gameplay.contains("<Name>COMMENT_A</Name>"), "{}", comment.gameplay);
    assert!(!comment.gameplay.contains("COMMENT_B"), "{}", comment.gameplay);
    assert_eq!(comment.failed, Vec::new());
}

/// What follows the first root element is not read: a second `<GameData>`, or anything else.
/// An end tag that closes the root early ends the file the same way.
#[test]
fn what_follows_the_first_root_is_not_read() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"FIRST_ROOT\" Value=\"1\"/></Defines></GameData>\n\
          <GameData><Defines><Row Name=\"SECOND_ROOT\" Value=\"1\"/></Defines></GameData><<& <Foo a=",
    );
    assert!(merged.gameplay.contains("<Name>FIRST_ROOT</Name>"), "{}", merged.gameplay);
    assert!(!merged.gameplay.contains("SECOND_ROOT"), "{}", merged.gameplay);
    assert_eq!(merged.failed, Vec::new());

    let stray = read_as_the_game(
        b"<GameData><Defines><Row Name=\"STRAY_A\" Value=\"1\"/></Defines></Stray>\
          <Defines><Row Name=\"STRAY_B\" Value=\"1\"/></Defines></GameData>",
    );
    assert!(stray.gameplay.contains("<Name>STRAY_A</Name>"), "{}", stray.gameplay);
    assert!(!stray.gameplay.contains("STRAY_B"), "{}", stray.gameplay);
    assert_eq!(stray.failed, Vec::new());
}

/// The game applies the children of a root of any name as those of `<GameData>`: a table it
/// declares, its rows and an update of them.
#[test]
fn a_root_other_than_gamedata_is_applied() {
    let merged = read_as_the_game(
        b"<GameInfo><Table name=\"RootTable\"><Column name=\"Name\" type=\"text\"/></Table>\
          <RootTable><Row Name=\"ROOT_ROW\"/></RootTable>\
          <Defines><Row Name=\"ROOT\" Value=\"1\"/>\
          <Update><Where Name=\"ROOT\"/><Set Value=\"5\"/></Update></Defines></GameInfo>",
    );
    assert!(merged.gameplay.contains("<Name>ROOT_ROW</Name>"), "{}", merged.gameplay);
    assert!(
        merged.gameplay.contains("<Name>ROOT</Name>\n\t\t\t<Value>5</Value>"),
        "{}",
        merged.gameplay
    );
    assert_eq!(merged.failed, Vec::new());
}

/// Text before the root element leaves the game nothing to apply, and no error. Nor does an
/// empty file, or one with only a comment.
#[test]
fn a_file_with_text_before_its_root_or_no_root_applies_nothing() {
    for bytes in [
        &b"hello<GameData><Defines><Row Name=\"PRETEXT\" Value=\"1\"/></Defines></GameData>"[..],
        b"",
        b"  \n<!-- only a comment -->\n",
    ] {
        let merged = read_as_the_game(bytes);
        assert!(!merged.gameplay.contains("PRETEXT"), "{}", merged.gameplay);
        assert_eq!(merged.failed, Vec::new());
    }
}

/// A row with an attribute the game cannot read - no quotes, no value - is left out, and the
/// rows around it load.
#[test]
fn a_row_with_an_attribute_the_game_cannot_read_is_left_out() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"ATTR_A\" Value=\"1\"/><Row Name=ATTR_B Value=\"1\"/>\
          <Row Name Value=\"1\"/><Row Name=\"ATTR_C\" Value=\"1\"/></Defines></GameData>",
    );
    assert!(merged.gameplay.contains("<Name>ATTR_A</Name>"), "{}", merged.gameplay);
    assert!(!merged.gameplay.contains("ATTR_B"), "{}", merged.gameplay);
    assert!(merged.gameplay.contains("<Name>ATTR_C</Name>"), "{}", merged.gameplay);
    assert_eq!(merged.gameplay.matches("<Row>").count(), 3, "{}", merged.gameplay);
    assert_eq!(merged.failed, Vec::new());
}

/// A start tag with an attribute the game cannot read is not there for the game: what is
/// inside it belongs to the element around it, and its end tag closes that one. Measured: the
/// `<Value>` inside `<Row Name=BAD>` fails the file as an operation of `Defines`; a `</Row>`
/// after it closes `Defines`, so the rows after it are no rows of a table and the file ends
/// there, without an error.
#[test]
fn a_start_tag_with_an_attribute_the_game_cannot_read_is_not_there() {
    let inside = read_as_the_game(
        b"<GameData><Defines><Row Name=BAD><Value>1</Value></Row>\
          <Row Name=\"INSIDE_AFTER\" Value=\"1\"/></Defines></GameData>",
    );
    assert!(!inside.gameplay.contains("INSIDE_AFTER"), "{}", inside.gameplay);
    assert_eq!(inside.failed, vec![("odd.xml".to_owned(), false, String::new())]);

    for bytes in [
        &b"<GameData><Defines><Row Name=BAD></Row><Row Name=\"CLOSED_X2\" Value=\"1\"/>\
           </Defines><Defines><Row Name=\"CLOSED_X3\" Value=\"1\"/></Defines></GameData>"[..],
        b"<GameData><Defines foo=bar><Row Name=\"CLOSED_IN\" Value=\"1\"/></Defines>\
          <Defines><Row Name=\"CLOSED_AFTER\" Value=\"1\"/></Defines></GameData>",
    ] {
        let merged = read_as_the_game(bytes);
        assert!(!merged.gameplay.contains("CLOSED"), "{}", merged.gameplay);
        assert_eq!(merged.failed, Vec::new());
    }
}

/// Markup the game does not know - `<!foo>`, a declaration in the middle - is passed over.
#[test]
fn markup_the_game_does_not_know_is_passed_over() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"MARKUP_A\" Value=\"1\"/></Defines><!foo>\
          <Defines><Row Name=\"MARKUP_B\" Value=\"1\"/></Defines><?xml?>\
          <Defines><Row Name=\"MARKUP_C\" Value=\"1\"/></Defines></GameData>",
    );
    for name in ["MARKUP_A", "MARKUP_B", "MARKUP_C"] {
        assert!(merged.gameplay.contains(&format!("<Name>{name}</Name>")), "{}", merged.gameplay);
    }
    assert_eq!(merged.failed, Vec::new());
}

/// The value of an element is the first piece of text in it, trimmed: a comment, a CDATA
/// section or a child element ends it, and a CDATA section before any text is no value. A
/// reference to character 0 ends a value.
#[test]
fn the_value_of_an_element_is_its_first_piece_of_text() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"VALUES\" Value=\"1\"/></Defines><Language_en_US>\
          <Row Tag=\"TXT_KEY_COMMENT\"><Text>abc<!-- c -->def</Text></Row>\
          <Row Tag=\"TXT_KEY_CHILD\"><Text>x<b>y</b>z</Text></Row>\
          <Row Tag=\"TXT_KEY_CDATA\"><Text>abc<![CDATA[x]]>def</Text></Row>\
          <Row Tag=\"TXT_KEY_TAIL\"><Text><![CDATA[q]]>tail</Text></Row>\
          <Row Tag=\"TXT_KEY_PADDED\"><Text>\n  padded  </Text></Row>\
          <Row Tag=\"TXT_KEY_BLANK_FIRST\"><Text>\n  <!-- c -->real</Text></Row>\
          <Row Tag=\"TXT_KEY_ZERO\" Text=\"a&#0;b\"/>\
          </Language_en_US></GameData>",
    );
    for (tag, text) in [
        ("TXT_KEY_COMMENT", "abc"),
        ("TXT_KEY_CHILD", "x"),
        ("TXT_KEY_CDATA", "abc"),
        ("TXT_KEY_TAIL", "tail"),
        ("TXT_KEY_PADDED", "padded"),
        ("TXT_KEY_BLANK_FIRST", "real"),
        ("TXT_KEY_ZERO", "a"),
    ] {
        assert!(
            merged.text.contains(&format!("\"{tag}\">\n\t\t\t<Text>\n\t\t\t\t{text}\n")),
            "{tag}: {}",
            merged.text
        );
    }
    assert_eq!(merged.failed, Vec::new());
}

/// A column named twice in a row fails the file in the game ("Duplicate column names detected
/// in <Row>"), as an attribute or as an element. SQLite would take it.
#[test]
fn a_row_naming_a_column_twice_fails_its_file() {
    let merged = read_as_the_game(
        b"<GameData><Defines><Row Name=\"TWICE_A\" Value=\"1\"/>\
          <Row Name=\"TWICE\" Value=\"1\"><Value>2</Value></Row></Defines></GameData>",
    );
    assert!(!merged.gameplay.contains("TWICE"), "{}", merged.gameplay);
    assert_eq!(
        merged.failed,
        vec![("odd.xml".to_owned(), false, "a row of it names a column twice".to_owned())]
    );
}

/// A numeric character reference cut short, or with `X` for `x`: the game drops the row or
/// stops reading the file there, and crashes on one in the text of an element. The merge does
/// not copy that, so the build stops and says which file of whose.
#[test]
fn a_character_reference_the_game_cannot_read_stops_the_build() {
    let error = run_merge_bytes(
        "CREATE TABLE Defines (Name text PRIMARY KEY, Value integer);",
        "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);",
        &[(
            "broken.xml",
            b"<GameData><Language_en_US><Row Tag=\"TXT_KEY_A\" Text=\"a&#233b\"/></Language_en_US></GameData>",
        )],
    )
    .unwrap_err();
    assert!(
        error.message().starts_with(
            "broken.xml in what the launcher installs has XML that the game cannot read either"
        ),
        "{}",
        error.message()
    );
}

/// A file the launcher cannot read - another program holds it, or it is no file - is nothing
/// the game does. The build stops and says which file of whose, and what to do.
#[test]
fn a_file_the_launcher_cannot_read_stops_the_build_with_a_step() {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job_in(dir.path(), &[("held.sql", "")]);
    job.owners = vec![Some("Mine".to_owned())];
    create_db(&job.gameplay_base, "CREATE TABLE Defines (Name text);");
    create_db(&job.text_base, "");
    fs::create_dir(&job.updates[0]).unwrap();

    let error = SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap_err();

    assert_eq!(
        error.message(),
        "Could not read held.sql in the mod \"Mine\". Close any program that has it open, then \
         try again."
    );
}

#[test]
fn an_unknown_file_kind_is_skipped_and_reported() {
    let merged = run_merge("", "", &[("notes.txt", "remember to feed the elephants")]).unwrap();

    assert!(
        merged
            .progress
            .contains(&"notes.txt is not a database update, so it is skipped.".to_string()),
        "progress lines: {:?}",
        merged.progress
    );
}

#[test]
fn a_bom_declaration_and_comments_are_tolerated() {
    let merged = run_merge(
        "CREATE TABLE Defines (Name text);",
        "",
        &[(
            "decorated.xml",
            "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <!-- a comment before the root -->\n\
             <GameData>\n\
             \t<!-- and one inside -->\n\
             \t<Defines><Row Name=\"X\"/></Defines>\n\
             </GameData>",
        )],
    )
    .unwrap();

    assert!(merged.gameplay.contains("<Name>X</Name>"));
}

// ---------------------------------------------------------------- the dump format

/// The full gameplay dump against a literal, because the format is the contract: table
/// ordering, the skipped table, the schema-skipped-but-data-dumped table, attribute order,
/// escaping, NULL/empty skipping, written zeros, and the blank lines the Lua's chunked
/// writer leaves behind.
#[test]
fn the_gameplay_dump_replicates_the_modpack_maker_byte_for_byte() {
    let merged = run_merge(
        "CREATE TABLE Audio_Sounds (SoundID text); \
         INSERT INTO Audio_Sounds VALUES ('AS2D_TEST'); \
         CREATE TABLE ScannedFiles (Name text); \
         INSERT INTO ScannedFiles VALUES ('ignored'); \
         CREATE TABLE Beliefs (\
             ID integer PRIMARY KEY AUTOINCREMENT, \
             Type text NOT NULL, \
             Description text DEFAULT 'TXT_KEY', \
             Enabled boolean DEFAULT 1, \
             Cost integer, \
             Ratio real); \
         INSERT INTO Beliefs (Type, Description, Enabled, Cost, Ratio) \
             VALUES ('BELIEF_A&B', '', 0, NULL, 0.5); \
         INSERT INTO Beliefs (Type, Description, Enabled, Cost, Ratio) \
             VALUES ('BELIEF_<X>', 'Words', 1, 0, 1.0); \
         CREATE TABLE Colors (Type text, Slot integer, PRIMARY KEY (Type, Slot));",
        "",
        &[],
    )
    .unwrap();

    let expected = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
        <!-- This modpack is only compatible with the Community Patch DLL -->\n\
        <GameData>\n\
        \t<Audio_Sounds>\n\
        \t\t<Delete/>\n\
        \n\
        \t\t<Row>\n\
        \t\t\t<SoundID>AS2D_TEST</SoundID>\n\
        \t\t</Row>\n\
        \t</Audio_Sounds>\n\
        \n\
        \t<Table name=\"Beliefs\">\n\
        \t\t<Column name=\"ID\" type=\"INTEGER\" primarykey=\"true\" autoincrement=\"true\"/>\n\
        \t\t<Column name=\"Type\" type=\"TEXT\" notnull=\"true\"/>\n\
        \t\t<Column name=\"Description\" type=\"TEXT\" default=\"TXT_KEY\"/>\n\
        \t\t<Column name=\"Enabled\" type=\"boolean\" default=\"true\"/>\n\
        \t\t<Column name=\"Cost\" type=\"INTEGER\"/>\n\
        \t\t<Column name=\"Ratio\" type=\"REAL\"/>\n\
        \t</Table>\n\
        \n\
        \t<Beliefs>\n\
        \t\t<Delete/>\n\
        \n\
        \t\t<Row>\n\
        \t\t\t<ID>1</ID>\n\
        \t\t\t<Type>BELIEF_A&amp;B</Type>\n\
        \t\t\t<Enabled>0</Enabled>\n\
        \t\t\t<Ratio>0.5</Ratio>\n\
        \t\t</Row>\n\
        \t\t<Row>\n\
        \t\t\t<ID>2</ID>\n\
        \t\t\t<Type>BELIEF_&lt;X&gt;</Type>\n\
        \t\t\t<Description>Words</Description>\n\
        \t\t\t<Enabled>1</Enabled>\n\
        \t\t\t<Cost>0</Cost>\n\
        \t\t\t<Ratio>1</Ratio>\n\
        \t\t</Row>\n\
        \t</Beliefs>\n\
        \n\
        \t<Table name=\"Colors\">\n\
        \t\t<Column name=\"Type\" type=\"TEXT\" primarykey=\"true\" unique=\"true\"/>\n\
        \t\t<Column name=\"Slot\" type=\"INTEGER\" primarykey=\"true\"/>\n\
        \t</Table>\n\
        \n\
        \t<Colors>\n\
        \t\t<Delete/>\n\
        \n\
        \t</Colors>\n\
        \n\
        </GameData>\n\
        \n";

    assert_eq!(merged.gameplay, expected);
}

/// The full localization dump against a literal: all ten languages in the Lua's order,
/// open/close tags even for missing tables, and the Replace/Text/Gender line shapes.
#[test]
fn the_text_dump_replicates_the_modpack_maker_byte_for_byte() {
    let merged = run_merge(
        "",
        "CREATE TABLE Language_en_US (Tag text, Text text, Gender text, Plurality text); \
         INSERT INTO Language_en_US VALUES ('TXT_KEY_HI', 'He said & left', 'masculine', NULL); \
         CREATE TABLE Language_DE_DE (Tag text, Text text, Gender text, Plurality text);",
        &[],
    )
    .unwrap();

    let expected = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
        <!-- This modpack is only compatible with the Community Patch DLL -->\n\
        <GameData>\n\
        \t<Language_en_US>\n\
        \t\t<Replace Tag=\"TXT_KEY_HI\">\n\
        \t\t\t<Text>\n\
        \t\t\t\tHe said &amp; left\n\
        \t\t\t</Text>\n\
        \t\t\t<Gender>\n\
        \t\t\t\tmasculine\n\
        \t\t\t</Gender>\n\
        \t\t</Replace>\n\
        \t</Language_en_US>\n\
        \t<Language_DE_DE>\n\
        \t</Language_DE_DE>\n\
        \t<Language_ES_ES>\n\
        \t</Language_ES_ES>\n\
        \t<Language_FR_FR>\n\
        \t</Language_FR_FR>\n\
        \t<Language_IT_IT>\n\
        \t</Language_IT_IT>\n\
        \t<Language_JA_JP>\n\
        \t</Language_JA_JP>\n\
        \t<Language_KO_KR>\n\
        \t</Language_KO_KR>\n\
        \t<Language_PL_PL>\n\
        \t</Language_PL_PL>\n\
        \t<Language_RU_RU>\n\
        \t</Language_RU_RU>\n\
        \t<Language_ZH_HANT_HK>\n\
        \t</Language_ZH_HANT_HK>\n\
        </GameData>\n";

    assert_eq!(merged.text, expected);
}

/// The same job merged twice must produce the same bytes.
#[test]
fn merging_twice_produces_identical_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let updates = [
        (
            "one.sql",
            "INSERT INTO Beliefs (Type, Cost) VALUES ('BELIEF_X', 1);",
        ),
        (
            "two.xml",
            "<GameData><Beliefs><Row Type=\"BELIEF_Y\" Cost=\"2\"/></Beliefs></GameData>",
        ),
    ];
    let job = job_in(dir.path(), &updates);
    create_db(
        &job.gameplay_base,
        "CREATE TABLE Beliefs (Type text, Cost integer);",
    );
    create_db(
        &job.text_base,
        "CREATE TABLE Language_en_US (Tag text, Text text, Gender text, Plurality text); \
         INSERT INTO Language_en_US VALUES ('TXT_KEY_A', 'Hello', NULL, NULL);",
    );
    for (name, content) in updates {
        fs::write(dir.path().join(name), content).unwrap();
    }

    let assembler = SqliteModpackAssembler::new();
    assembler
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();
    let first_gameplay = fs::read(&job.gameplay_dump).unwrap();
    let first_text = fs::read(&job.text_dump).unwrap();

    assembler
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();

    assert_eq!(fs::read(&job.gameplay_dump).unwrap(), first_gameplay);
    assert_eq!(fs::read(&job.text_dump).unwrap(), first_text);
}

// ---------------------------------------------------------------- Database Validation

/// The game's schema in miniature: a gameplay table whose text column references the
/// localization database, units and their 2D scripts, and a `Languages` table naming the
/// language to check tags in.
const VALIDATED_GAMEPLAY: &str = "\
    PRAGMA foreign_keys = OFF; \
    CREATE TABLE Buildings (Type text NOT NULL UNIQUE, \
        Description text REFERENCES Language_en_US (Tag)); \
    INSERT INTO Buildings VALUES ('BUILDING_LIGHTHOUSE', 'TXT_KEY_BUILDING_LIGHTHOUSE'); \
    CREATE TABLE Units (Type text NOT NULL UNIQUE); \
    INSERT INTO Units VALUES ('UNIT_WORKER'); \
    CREATE TABLE UnitGameplay2DScripts (UnitType text REFERENCES Units (Type)); \
    INSERT INTO UnitGameplay2DScripts VALUES ('UNIT_WORKER');";
const VALIDATED_TEXT: &str = "\
    CREATE TABLE Languages (Type text, TagColumnName text, TableName text); \
    INSERT INTO Languages VALUES ('en_US', 'Tag', 'Language_en_US'); \
    CREATE TABLE Language_en_US (Tag text, Text text, Gender text, Plurality text); \
    INSERT INTO Language_en_US (Tag, Text) \
        VALUES ('TXT_KEY_BUILDING_LIGHTHOUSE', 'Lighthouse');";

fn validated_merge(update: &str) -> Merged {
    run_merge(
        VALIDATED_GAMEPLAY,
        VALIDATED_TEXT,
        &[("update.sql", update)],
    )
    .unwrap()
}

/// Upstream `d88c1c80f`: Vox Populi's Master Shipwright named a text its text file tagged
/// with a stray letter. The game logs exactly this line; the check must too, and still build.
#[test]
fn a_text_reference_nothing_defines_is_reported_in_the_games_words() {
    let merged = validated_merge(
        "INSERT INTO Buildings VALUES ('BUILDING_MASTER_SHIPWRIGHT', \
             'TXT_KEY_BUILDING_MASTER_SHIPWRIGHT'); \
         INSERT INTO Language_en_US (Tag, Text) \
             VALUES ('TXT_KEY_BUILDING_MASTER_SHIPWRIGHTE', 'Master Shipwright');",
    );

    assert_eq!(
        merged.validation,
        [
            "Invalid Reference on Buildings.Description - \"TXT_KEY_BUILDING_MASTER_SHIPWRIGHT\" \
             does not exist in Language_en_US"
        ]
    );
    assert!(merged.gameplay.contains("BUILDING_MASTER_SHIPWRIGHT"));
}

/// Upstream's fix, `e325e3b5f`.
#[test]
fn a_text_reference_its_text_defines_is_not_reported() {
    let merged = validated_merge(
        "INSERT INTO Buildings VALUES ('BUILDING_MASTER_SHIPWRIGHT', \
             'TXT_KEY_BUILDING_MASTER_SHIPWRIGHT'); \
         INSERT INTO Language_en_US (Tag, Text) \
             VALUES ('TXT_KEY_BUILDING_MASTER_SHIPWRIGHT', 'Master Shipwright');",
    );

    assert_eq!(merged.validation, Vec::<String>::new());
}

/// The game's vanilla data fails its own check (nine `ArtDefine_Landmarks` references), so
/// what the base already fails is not the mods' doing. A second broken row is.
#[test]
fn only_what_the_mods_add_to_the_bases_own_problems_is_reported() {
    let base = format!(
        "{VALIDATED_GAMEPLAY} INSERT INTO Buildings VALUES ('BUILDING_BROKEN', 'TXT_KEY_NONE');"
    );
    let untouched = run_merge(&base, VALIDATED_TEXT, &[("update.sql", "SELECT 1;")]).unwrap();
    let doubled = run_merge(
        &base,
        VALIDATED_TEXT,
        &[(
            "update.sql",
            "INSERT INTO Buildings VALUES ('BUILDING_ALSO_BROKEN', 'TXT_KEY_NONE');",
        )],
    )
    .unwrap();

    assert_eq!(untouched.validation, Vec::<String>::new());
    assert_eq!(
        doubled.validation,
        [
            "Invalid Reference on Buildings.Description - \"TXT_KEY_NONE\" does not exist in Language_en_US"
        ]
    );
}

/// The game's query skips NULL and nothing else: an empty string is a value no text has.
#[test]
fn null_is_no_reference_and_an_empty_string_is_a_broken_one() {
    let merged = validated_merge(
        "INSERT INTO Buildings VALUES ('BUILDING_NULL', NULL); \
         INSERT INTO Buildings VALUES ('BUILDING_EMPTY', '');",
    );

    assert_eq!(
        merged.validation,
        ["Invalid Reference on Buildings.Description - \"\" does not exist in Language_en_US"]
    );
}

/// References between gameplay tables are checked the same way.
#[test]
fn a_reference_to_a_deleted_row_is_reported() {
    let merged = validated_merge("DELETE FROM Units WHERE Type = 'UNIT_WORKER';");

    assert_eq!(
        merged.validation,
        [
            "Invalid Reference on UnitGameplay2DScripts.UnitType - \"UNIT_WORKER\" does not exist in Units"
        ]
    );
}

#[test]
fn a_tag_the_game_would_not_accept_is_reported_once_per_fault() {
    let merged = validated_merge(
        "INSERT INTO Language_en_US (Tag, Text) VALUES ('TXT_KEY_A-B', 'dash'); \
         INSERT INTO Language_en_US (Tag, Text) VALUES ('MY_TAG', 'no prefix');",
    );

    assert_eq!(
        merged.validation,
        [
            "In table Language_en_US: Tag (TXT_KEY_A-B) contains invalid character (-)",
            "In table Language_en_US: Tag (MY_TAG) does not start with 'TXT_KEY_'",
        ]
    );
}

#[test]
fn a_unit_without_a_2d_script_is_reported() {
    let merged = validated_merge("INSERT INTO Units VALUES ('UNIT_SHIP');");

    assert_eq!(
        merged.validation,
        ["Missing Entry for UNIT_SHIP in UnitGameplay2DScripts"]
    );
}

/// Most merge fixtures are not game databases at all: no `Languages`, no `Units`. The check
/// has nothing to say about them, and must not fail the merge.
#[test]
fn a_database_without_the_games_tables_validates_quietly() {
    let merged = run_merge(
        POPULATED_GAMEPLAY,
        "",
        &[(
            "update.sql",
            "INSERT INTO Civilizations VALUES ('CIVILIZATION_X');",
        )],
    )
    .unwrap();

    assert_eq!(merged.validation, Vec::<String>::new());
}

// ---------------------------------------------------------------- the installed mods' data kept

/// A second build with the same installed mods starts from their data as the first left it,
/// and builds the same pack; a changed file of theirs is merged from the start again.
#[test]
fn the_installed_mods_data_is_kept_for_the_next_build_while_it_is_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job_in(dir.path(), &[("vp.sql", ""), ("mine.sql", "")]);
    job.owners = vec![None, Some("Mine".to_owned())];
    job.kept = Some(dir.path().join("kept"));
    create_db(
        &job.gameplay_base,
        "CREATE TABLE Units (ID integer PRIMARY KEY, Type text UNIQUE, Cost integer, Other text REFERENCES Units(Type));\
         INSERT INTO Units (Type, Cost) VALUES ('UNIT_A', 40);",
    );
    create_db(&job.text_base, "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);");
    let build = |vp: &str| {
        fs::write(&job.updates[0], vp).unwrap();
        fs::write(&job.updates[1], "UPDATE Units SET Cost = Cost + 1;").unwrap();
        let (sender, receiver) = mpsc::channel::<ProgressEvent>();
        let report = SqliteModpackAssembler::new()
            .merge_and_dump(&job, &ProgressReporter::to_channel(sender))
            .unwrap();
        let kept = receiver
            .try_iter()
            .any(|event| event.message.contains("not merged again"));
        (fs::read_to_string(&job.gameplay_dump).unwrap(), report.validation, kept)
    };
    let vp = "ALTER TABLE Units ADD Moves integer DEFAULT 2; INSERT INTO Units (Type, Cost, Other) VALUES ('UNIT_B', 60, 'UNIT_GONE');";
    let (first, first_problems, first_kept) = build(vp);
    let (second, second_problems, second_kept) = build(vp);
    assert!(!first_kept && second_kept);
    assert_eq!(first, second);
    assert_eq!(first_problems, second_problems);
    assert!(first.contains("<Cost>61</Cost>"), "{first}");
    // What the installed mods broke is found, kept or not.
    assert_eq!(first_problems, vec!["Invalid Reference on Units.Other - \"UNIT_GONE\" does not exist in Units".to_owned()]);

    let (third, _, third_kept) = build("INSERT INTO Units (Type, Cost) VALUES ('UNIT_C', 90);");
    assert!(!third_kept);
    assert!(third.contains("UNIT_C") && !third.contains("UNIT_B"), "{third}");
}

// ---------------------------------------------------------------- values two mods change

/// The merge of `updates`, each named by its owner, over a base with two units and their
/// flavours: what it says two mods both changed.
fn overwritten_by(updates: &[(&str, Option<&str>, &str)]) -> Vec<(String, String, String, String, String)> {
    let dir = tempfile::tempdir().unwrap();
    let named: Vec<(&str, &str)> = updates.iter().map(|(name, _, text)| (*name, *text)).collect();
    let mut job = job_in(dir.path(), &named);
    job.owners = updates
        .iter()
        .map(|(_, owner, _)| owner.map(str::to_owned))
        .collect();
    create_db(
        &job.gameplay_base,
        "CREATE TABLE Units (ID integer PRIMARY KEY, Type text UNIQUE, Combat integer, Cost integer);\
         INSERT INTO Units (Type, Combat, Cost) VALUES ('UNIT_SWORDSMAN', 14, 75), ('UNIT_ARCHER', 7, 40);\
         CREATE TABLE Unit_Flavors (UnitType text, FlavorType text, Flavor integer);\
         INSERT INTO Unit_Flavors VALUES ('UNIT_ARCHER', 'FLAVOR_DEFENSE', 4);",
    );
    create_db(&job.text_base, "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);");
    for ((_, content), path) in named.iter().zip(job.updates.iter()) {
        fs::write(path, content).unwrap();
    }
    let report = SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();
    // Nothing of the watch is left in what the game loads.
    let dumped = fs::read_to_string(&job.gameplay_dump).unwrap();
    assert!(!dumped.contains("civ5vp_watch"), "{dumped}");
    report
        .overwritten
        .into_iter()
        .map(|value| (value.earlier, value.later, value.table, value.row, value.column))
        .collect()
}

fn owned(earlier: &str, later: &str, table: &str, row: &str, column: &str) -> (String, String, String, String, String) {
    (earlier.into(), later.into(), table.into(), row.into(), column.into())
}

/// Two mods setting the same unit's strength: the later one's value is the one used, and the
/// row is named by its type. A value only one of them touched is nobody's business.
#[test]
fn two_mods_changing_the_same_value_are_reported() {
    let found = overwritten_by(&[
        ("vp.sql", None, "UPDATE Units SET Combat = 15 WHERE Type = 'UNIT_SWORDSMAN';"),
        ("a.sql", Some("Alpha"), "UPDATE Units SET Combat = 16, Cost = 80 WHERE Type = 'UNIT_SWORDSMAN';"),
        (
            "b.xml",
            Some("Beta"),
            "<GameData><Units><Update><Where Type=\"UNIT_SWORDSMAN\"/><Set Combat=\"18\"/></Update></Units></GameData>",
        ),
    ]);
    assert_eq!(found, vec![owned("Alpha", "Beta", "Units", "UNIT_SWORDSMAN", "Combat")]);
}

/// A mod's statement the merge compiled before, for a file of the installed mods or of another
/// mod, is watched all the same: the second mod's change of the value is still told apart.
#[test]
fn a_statement_shaped_as_one_before_is_watched_too() {
    let update = |combat: u32| {
        format!(
            "<GameData><Units><Update><Where Type=\"UNIT_SWORDSMAN\"/><Set Combat=\"{combat}\"/></Update></Units></GameData>"
        )
    };
    let (vp, alpha, beta) = (update(15), update(16), update(18));
    let found = overwritten_by(&[
        ("vp.xml", None, vp.as_str()),
        ("a.xml", Some("Alpha"), alpha.as_str()),
        ("b.xml", Some("Beta"), beta.as_str()),
    ]);
    assert_eq!(found, vec![owned("Alpha", "Beta", "Units", "UNIT_SWORDSMAN", "Combat")]);
}

/// The installed mods changing what a player's mod changes is how a mod for Vox Populi works,
/// and one mod changing its own value twice is its own business: neither is reported. Nor is a
/// second mod setting a value to what it already is.
#[test]
fn the_installed_mods_and_a_mod_alone_are_not_reported() {
    let found = overwritten_by(&[
        ("a.sql", Some("Alpha"), "UPDATE Units SET Combat = 16 WHERE Type = 'UNIT_SWORDSMAN';"),
        ("a2.sql", Some("Alpha"), "UPDATE Units SET Combat = 17 WHERE Type = 'UNIT_SWORDSMAN';"),
        ("vp.sql", None, "UPDATE Units SET Combat = 15 WHERE Type = 'UNIT_SWORDSMAN';"),
        ("b.sql", Some("Beta"), "UPDATE Units SET Combat = 15 WHERE Type = 'UNIT_SWORDSMAN';"),
    ]);
    assert_eq!(found, Vec::new());
}

/// A row of a table with no `Type` is named by the types it joins; a table a mod creates is
/// watched from the next update on.
#[test]
fn rows_are_named_by_their_types_and_new_tables_are_watched() {
    let found = overwritten_by(&[
        (
            "a.sql",
            Some("Alpha"),
            "UPDATE Unit_Flavors SET Flavor = 8 WHERE UnitType = 'UNIT_ARCHER';\
             CREATE TABLE Alpha_Settings (Type text, Value integer);\
             INSERT INTO Alpha_Settings VALUES ('SETTING_SPEED', 1);",
        ),
        (
            "b.sql",
            Some("Beta"),
            "UPDATE Unit_Flavors SET Flavor = 2 WHERE UnitType = 'UNIT_ARCHER';\
             UPDATE Alpha_Settings SET Value = 2;",
        ),
        ("c.sql", Some("Gamma"), "UPDATE Alpha_Settings SET Value = 3;"),
    ]);
    assert_eq!(
        found,
        vec![
            owned("Alpha", "Beta", "Unit_Flavors", "UNIT_ARCHER, FLAVOR_DEFENSE", "Flavor"),
            owned("Beta", "Gamma", "Alpha_Settings", "SETTING_SPEED", "Value"),
        ]
    );
}

// ---------------------------------------------------------------- the DLL's post-processing

/// The pack holds what the DLL would leave at load, in its order: the Remapper's tables
/// renumbered (one with a negative ID left alone), `PostDefines` resolved against the new IDs,
/// `ResourceUsage` set, and the DLL's own constants last, over whatever the data said.
#[test]
fn the_pack_holds_what_the_dll_does_at_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut job = job_in(dir.path(), &[]);
    job.post_processing = Some(civ5vp_core::DllPostProcessing::community_patch(43));
    create_db(
        &job.gameplay_base,
        "CREATE TABLE Remapper ('name' TEXT);\
         INSERT INTO Remapper VALUES ('Units'), ('Signed'), ('Missing');\
         CREATE TABLE Units (ID integer PRIMARY KEY, Type text UNIQUE);\
         INSERT INTO Units VALUES (0, 'UNIT_A'), (4, 'UNIT_B'), (9, 'UNIT_C');\
         CREATE TABLE Signed (ID integer PRIMARY KEY, Type text);\
         INSERT INTO Signed VALUES (-1, 'NONE'), (5, 'SIGNED_A');\
         CREATE TABLE Defines (Name text PRIMARY KEY, Value);\
         INSERT INTO Defines VALUES ('MAX_MAJOR_CIVS', 22), ('KEPT', 7);\
         CREATE TABLE PostDefines (Name text, Key text, \"Table\" text);\
         INSERT INTO PostDefines VALUES ('UNIT_LAST', 'UNIT_C', 'Units'), ('NOWHERE', 'X', 'Missing');\
         CREATE TABLE Resources (Type text, ResourceUsage integer, Happiness integer);\
         INSERT INTO Resources VALUES ('RESOURCE_IRON', 0, 0), ('RESOURCE_SILK', 0, 4), ('RESOURCE_MARBLE', 0, 0);\
         CREATE TABLE Unit_ResourceQuantityRequirements (UnitType text, ResourceType text);\
         INSERT INTO Unit_ResourceQuantityRequirements VALUES ('UNIT_C', 'RESOURCE_IRON');\
         CREATE TABLE Building_ResourceQuantityRequirements (BuildingType text, ResourceType text);\
         INSERT INTO Building_ResourceQuantityRequirements VALUES ('BUILDING_X', 'RESOURCE_MARBLE');",
    );
    create_db(&job.text_base, "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);");
    SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();

    let db = Connection::open(job.scratch_dir.join("gameplay.db")).unwrap();
    let rows = |query: &str| -> Vec<(String, i64)> {
        db.prepare(query)
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        rows("SELECT Type, ID FROM Units ORDER BY ID"),
        [("UNIT_A".to_owned(), 0), ("UNIT_B".to_owned(), 1), ("UNIT_C".to_owned(), 2)]
    );
    assert_eq!(
        rows("SELECT Type, ID FROM Signed ORDER BY ID"),
        [("NONE".to_owned(), -1), ("SIGNED_A".to_owned(), 5)],
        "a table with a negative ID is not renumbered"
    );
    let defines: std::collections::BTreeMap<String, i64> =
        rows("SELECT Name, Value FROM Defines").into_iter().collect();
    assert_eq!(defines["UNIT_LAST"], 2, "after the renumbering");
    assert!(!defines.contains_key("NOWHERE"));
    assert_eq!(defines["MAX_MAJOR_CIVS"], 43);
    assert_eq!(defines["MAX_MINOR_CIVS"], 20);
    assert_eq!(defines["MAX_CITY_RADIUS"], 5);
    assert_eq!(defines["KEPT"], 7);
    assert_eq!(
        rows("SELECT Type, ResourceUsage FROM Resources ORDER BY Type"),
        [
            ("RESOURCE_IRON".to_owned(), 1),
            ("RESOURCE_MARBLE".to_owned(), 1),
            ("RESOURCE_SILK".to_owned(), 2),
        ]
    );
    // And the dump the game loads says the same.
    let dumped = fs::read_to_string(&job.gameplay_dump).unwrap();
    assert!(dumped.contains("<Name>MAX_MAJOR_CIVS</Name>"), "{dumped}");
}

// ---------------------------------------------------------------- whose a broken row is

/// The game's schema in miniature again, with resources and their yields, units numbered by an
/// `ID` the DLL renumbers, and their 2D scripts.
const WRITTEN_GAMEPLAY: &str = "\
    PRAGMA foreign_keys = OFF; \
    CREATE TABLE Resources (ID integer PRIMARY KEY, Type text NOT NULL UNIQUE); \
    INSERT INTO Resources (Type) VALUES ('RESOURCE_IRON'); \
    CREATE TABLE Resource_YieldChanges (ResourceType text REFERENCES Resources (Type), \
        YieldType text, Yield integer); \
    INSERT INTO Resource_YieldChanges VALUES ('RESOURCE_IRON', 'YIELD_PRODUCTION', 1); \
    CREATE TABLE Units (ID integer PRIMARY KEY, Type text NOT NULL UNIQUE); \
    INSERT INTO Units VALUES (0, 'UNIT_WORKER'), (1, 'UNIT_SCOUT'); \
    CREATE TABLE UnitGameplay2DScripts (UnitType text REFERENCES Units (Type)); \
    INSERT INTO UnitGameplay2DScripts VALUES ('UNIT_WORKER'), ('UNIT_SCOUT'); \
    CREATE TABLE Remapper (name text); \
    INSERT INTO Remapper VALUES ('Units');";

/// The merge of `updates`, each named by its owner: every validation line with the mods it
/// says wrote it. With the DLL's post-processing when `post_processing`.
fn written_by(
    updates: &[(&str, Option<&str>, &str)],
    post_processing: bool,
) -> Vec<(String, Vec<String>)> {
    let dir = tempfile::tempdir().unwrap();
    let named: Vec<(&str, &str)> = updates.iter().map(|(name, _, text)| (*name, *text)).collect();
    let mut job = job_in(dir.path(), &named);
    job.owners = updates
        .iter()
        .map(|(_, owner, _)| owner.map(str::to_owned))
        .collect();
    if post_processing {
        job.post_processing = Some(civ5vp_core::DllPostProcessing::community_patch(43));
    }
    create_db(&job.gameplay_base, WRITTEN_GAMEPLAY);
    create_db(&job.text_base, VALIDATED_TEXT);
    for ((_, content), path) in named.iter().zip(job.updates.iter()) {
        fs::write(path, content).unwrap();
    }
    let report = SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();
    assert_eq!(report.written_by.len(), report.validation.len());
    report.validation.into_iter().zip(report.written_by).collect()
}

fn line_by(line: &str, mods: &[&str]) -> (String, Vec<String>) {
    (line.to_owned(), mods.iter().map(|name| (*name).to_owned()).collect())
}

/// A player's report (2026-12-09): one mod gave yields to resources only another mod it was
/// not packed with adds, and another added a unit without a 2D script. Each line is the doing
/// of the mod that wrote the row, not of a mod that was merely merged before it, nor of the
/// installed mods.
#[test]
fn each_broken_row_is_put_down_to_the_mod_that_wrote_it() {
    let found = written_by(
        &[
            ("vp.sql", None, "INSERT INTO Resource_YieldChanges VALUES ('RESOURCE_VP', 'YIELD_GOLD', 1);"),
            ("resources.sql", Some("Even More Resources UCS"), "INSERT INTO Resources (Type) VALUES ('RESOURCE_TIN');"),
            (
                "rebalance.sql",
                Some("VP Fun Rebalance"),
                "INSERT INTO Resource_YieldChanges VALUES \
                     ('RESOURCE_BEER', 'YIELD_CULTURE', 1), ('RESOURCE_TIN', 'YIELD_GOLD', 1);",
            ),
            (
                "settler.xml",
                Some("Supersettler"),
                "<GameData><Units><Row><Type>UNIT_SUPERSETTLER</Type></Row></Units></GameData>",
            ),
        ],
        false,
    );
    assert_eq!(
        found,
        vec![
            line_by(
                "Invalid Reference on Resource_YieldChanges.ResourceType - \"RESOURCE_VP\" does not exist in Resources",
                &[],
            ),
            line_by(
                "Invalid Reference on Resource_YieldChanges.ResourceType - \"RESOURCE_BEER\" does not exist in Resources",
                &["VP Fun Rebalance"],
            ),
            line_by("Missing Entry for UNIT_SUPERSETTLER in UnitGameplay2DScripts", &["Supersettler"]),
        ]
    );
}

/// A file taken back takes its rows back, and the watch forgets them: a row the installed mods
/// add after it, in the same place, is not put down to the mod whose file failed.
#[test]
fn the_rows_of_a_file_taken_back_are_not_its_mods() {
    let found = written_by(
        &[
            (
                "alpha.xml",
                Some("Alpha"),
                "<GameData>\
                   <Resource_YieldChanges><Row ResourceType=\"RESOURCE_ALPHA\" YieldType=\"YIELD_GOLD\" Yield=\"1\"/></Resource_YieldChanges>\
                   <Units><Row Type=\"UNIT_WORKER\"/></Units>\
                 </GameData>",
            ),
            ("vp.sql", None, "INSERT INTO Resource_YieldChanges VALUES ('RESOURCE_VP', 'YIELD_GOLD', 1);"),
        ],
        false,
    );
    assert_eq!(
        found,
        vec![line_by(
            "Invalid Reference on Resource_YieldChanges.ResourceType - \"RESOURCE_VP\" does not exist in Resources",
            &[],
        )]
    );
}

/// A statement that fails takes back the rows it added before it failed, and the watch forgets
/// them: a row the installed mods add after it, in the same place, is not put down to the mod
/// whose statement failed.
#[test]
fn the_rows_of_a_failing_statement_are_not_its_mods() {
    let found = written_by(
        &[
            ("alpha.sql", Some("Alpha"), "INSERT INTO Units (Type) VALUES ('UNIT_ALPHA'), ('UNIT_WORKER');"),
            ("vp.sql", None, "INSERT INTO Units (Type) VALUES ('UNIT_VP');"),
        ],
        false,
    );
    assert_eq!(found, vec![line_by("Missing Entry for UNIT_VP in UnitGameplay2DScripts", &[])]);
}

/// The trigger the watch puts on a table whose ids a file changes goes with a file taken back.
/// The next file that changes ids there gets one again, and a row it moves is still its own.
#[test]
fn a_file_taken_back_takes_its_id_watch_with_it() {
    let found = written_by(
        &[
            (
                "alpha.xml",
                Some("Alpha"),
                "<GameData>\
                   <Units><Update><Where Type=\"UNIT_SCOUT\"/><Set ID=\"5\"/></Update></Units>\
                   <Units><Row Type=\"UNIT_WORKER\"/></Units>\
                 </GameData>",
            ),
            (
                "beta.sql",
                Some("Beta"),
                "INSERT INTO Units (ID, Type) VALUES (9, 'UNIT_NEW');\
                 UPDATE Units SET ID = 10 WHERE Type = 'UNIT_NEW';",
            ),
        ],
        false,
    );
    assert_eq!(
        found,
        vec![line_by("Missing Entry for UNIT_NEW in UnitGameplay2DScripts", &["Beta"])]
    );
}

/// A row is the doing of whoever last set the value it points with, and a row a mod added that
/// the installed mods then removed and added again is theirs.
#[test]
fn a_value_set_later_is_the_setters_and_a_row_added_again_is_not_the_first_adders() {
    let found = written_by(
        &[
            (
                "alpha.sql",
                Some("Alpha"),
                "INSERT INTO Resource_YieldChanges VALUES ('RESOURCE_GONE', 'YIELD_FOOD', 1);\
                 UPDATE Resource_YieldChanges SET ResourceType = 'RESOURCE_RENAMED' \
                     WHERE YieldType = 'YIELD_PRODUCTION';",
            ),
            (
                "vp.sql",
                None,
                "DELETE FROM Resource_YieldChanges WHERE ResourceType = 'RESOURCE_GONE';\
                 INSERT INTO Resource_YieldChanges VALUES ('RESOURCE_GONE', 'YIELD_FOOD', 2);",
            ),
        ],
        false,
    );
    assert_eq!(
        found,
        vec![
            line_by(
                "Invalid Reference on Resource_YieldChanges.ResourceType - \"RESOURCE_RENAMED\" does not exist in Resources",
                &["Alpha"],
            ),
            line_by(
                "Invalid Reference on Resource_YieldChanges.ResourceType - \"RESOURCE_GONE\" does not exist in Resources",
                &[],
            ),
        ]
    );
}

/// The DLL renumbers the units after the updates, into the gap a removed unit left: the unit
/// a mod added is still its own there, not the removed one's.
#[test]
fn a_row_the_dll_renumbers_is_still_its_writers() {
    let found = written_by(
        &[
            (
                "alpha.sql",
                Some("Alpha"),
                "INSERT INTO Units (ID, Type) VALUES (2, 'UNIT_ALPHA');",
            ),
            ("vp.sql", None, "DELETE FROM Units WHERE Type = 'UNIT_SCOUT';"),
        ],
        true,
    );
    assert_eq!(
        found,
        vec![
            line_by(
                "Invalid Reference on UnitGameplay2DScripts.UnitType - \"UNIT_SCOUT\" does not exist in Units",
                &[],
            ),
            line_by("Missing Entry for UNIT_ALPHA in UnitGameplay2DScripts", &["Alpha"]),
        ]
    );
}

// ---------------------------------------------------------------- what the watch must not miss

/// A gameplay base whose `Log` table has a trigger that changes a unit, as Vox Populi's own
/// triggers do, and a table of rows that point at units.
const TRIGGERED_GAMEPLAY: &str = "\
    CREATE TABLE Units (ID integer PRIMARY KEY, Type text UNIQUE, Moves integer); \
    INSERT INTO Units (Type, Moves) VALUES ('UNIT_A', 1); \
    CREATE TABLE Log (Type text); \
    CREATE TRIGGER LogMoves AFTER INSERT ON Log BEGIN UPDATE Units SET Moves = 3 WHERE Type = NEW.Type; END; \
    CREATE TABLE Unit_Things (ID integer PRIMARY KEY, UnitType text REFERENCES Units (Type));";

/// The merge of `updates` on [`TRIGGERED_GAMEPLAY`]: the values one mod changed after another
/// had, and each validation line with the mods it says wrote it.
fn watched(updates: &[(&str, Option<&str>, &str)]) -> (Vec<String>, Vec<(String, Vec<String>)>) {
    let dir = tempfile::tempdir().unwrap();
    let named: Vec<(&str, &str)> = updates.iter().map(|(name, _, text)| (*name, *text)).collect();
    let mut job = job_in(dir.path(), &named);
    job.owners = updates.iter().map(|(_, owner, _)| owner.map(str::to_owned)).collect();
    create_db(&job.gameplay_base, TRIGGERED_GAMEPLAY);
    create_db(&job.text_base, "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);");
    for ((_, content), path) in named.iter().zip(job.updates.iter()) {
        fs::write(path, content).unwrap();
    }
    let report = SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();
    let overwritten = report
        .overwritten
        .iter()
        .map(|value| format!("{} then {}: {}.{} of {}", value.earlier, value.later, value.table, value.column, value.row))
        .collect();
    (overwritten, report.validation.into_iter().zip(report.written_by).collect())
}

/// A mod whose file only adds rows still changes a value when a trigger of the game's data
/// does it for those rows, in SQL and in XML alike.
#[test]
fn a_value_a_trigger_changes_for_a_mods_rows_is_that_mods() {
    for beta in [
        ("b.sql", Some("Beta"), "INSERT INTO Log VALUES ('UNIT_A');"),
        ("b.xml", Some("Beta"), "<GameData><Log><Row Type=\"UNIT_A\"/></Log></GameData>"),
    ] {
        let (overwritten, _) = watched(&[
            ("a.sql", Some("Alpha"), "UPDATE Units SET Moves = 2 WHERE Type = 'UNIT_A';"),
            beta,
        ]);
        assert_eq!(overwritten, ["Alpha then Beta: Units.Moves of UNIT_A"], "{}", beta.0);
    }
}

/// A row another mod renumbers, by SQL or by XML, is still the row of the mod that wrote it,
/// and a row added later in its old place is not.
#[test]
fn a_row_a_mod_renumbers_is_still_its_writers() {
    for beta in [
        ("b.sql", Some("Beta"), "UPDATE Unit_Things SET ID = 7 WHERE ID = 5;"),
        ("b.xml", Some("Beta"), "<GameData><Unit_Things><Update><Where ID=\"5\"/><Set ID=\"7\"/></Update></Unit_Things></GameData>"),
    ] {
        let (_, found) = watched(&[
            ("a.sql", Some("Alpha"), "INSERT INTO Unit_Things (ID, UnitType) VALUES (5, 'UNIT_GONE');"),
            beta,
            ("c.sql", None, "INSERT INTO Unit_Things (ID, UnitType) VALUES (5, 'UNIT_LOST');"),
        ]);
        assert_eq!(
            found,
            [
                (
                    "Invalid Reference on Unit_Things.UnitType - \"UNIT_LOST\" does not exist in Units".to_owned(),
                    Vec::new()
                ),
                (
                    "Invalid Reference on Unit_Things.UnitType - \"UNIT_GONE\" does not exist in Units".to_owned(),
                    vec!["Alpha".to_owned()]
                ),
            ],
            "{}",
            beta.0
        );
    }
}

/// A table a mod empties at once holds none of its earlier rows' writers: what is added there
/// afterwards is not theirs.
#[test]
fn a_table_emptied_at_once_forgets_its_writers() {
    let (_, found) = watched(&[
        ("a.sql", Some("Alpha"), "INSERT INTO Unit_Things (ID, UnitType) VALUES (1, 'UNIT_A');"),
        ("b.sql", Some("Beta"), "DELETE FROM Unit_Things;"),
        ("c.sql", None, "INSERT INTO Unit_Things (ID, UnitType) VALUES (1, 'UNIT_LOST');"),
    ]);
    assert_eq!(
        found,
        [("Invalid Reference on Unit_Things.UnitType - \"UNIT_LOST\" does not exist in Units".to_owned(), Vec::new())]
    );
}

/// A row already there takes its whole file back (ADR-0046), and with it what a trigger of its
/// table did for that row and for the rows before it: the game undoes the whole file.
#[test]
fn a_duplicate_row_leaves_nothing_of_its_triggers() {
    let merged = run_merge(
        "CREATE TABLE Units (Type text UNIQUE); INSERT INTO Units VALUES ('UNIT_A');\
         CREATE TABLE Seen (Type text);\
         CREATE TRIGGER Count BEFORE INSERT ON Units BEGIN INSERT INTO Seen VALUES (NEW.Type); END;",
        "",
        &[("units.xml", "<GameData><Units><Row Type=\"UNIT_B\"/><Row Type=\"UNIT_A\"/></Units></GameData>")],
    )
    .unwrap();
    assert!(!merged.gameplay.contains("UNIT_B"), "{}", merged.gameplay);
    let seen = merged.gameplay.split("<Seen>").nth(1).and_then(|rest| rest.split("</Seen>").next()).unwrap_or_default();
    assert!(!seen.contains("UNIT_A"), "{}", merged.gameplay);
}

/// What a watched mod drops is gone: the watch's way of seeing a table emptied at once does
/// not stop a table, an index or a trigger being dropped, nor rows being deleted.
#[test]
fn what_a_watched_mod_drops_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let updates = [
        ("a.sql", "CREATE TABLE Extra (Type text); INSERT INTO Extra VALUES ('X'); CREATE INDEX ExtraByType ON Extra (Type);"),
        ("b.sql", "DROP INDEX ExtraByType; DROP TABLE Extra; DROP TRIGGER LogMoves; DELETE FROM Units WHERE Type = 'UNIT_A';"),
        ("c.sql", "INSERT INTO Log VALUES ('UNIT_A'); CREATE TABLE Extra (Type text);"),
    ];
    let mut job = job_in(dir.path(), &updates);
    job.owners = vec![Some("Alpha".to_owned()), Some("Beta".to_owned()), Some("Gamma".to_owned())];
    create_db(&job.gameplay_base, TRIGGERED_GAMEPLAY);
    create_db(&job.text_base, "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);");
    for ((_, content), path) in updates.iter().zip(job.updates.iter()) {
        fs::write(path, content).unwrap();
    }
    SqliteModpackAssembler::new()
        .merge_and_dump(&job, &ProgressReporter::silent())
        .unwrap();
    let dumped = fs::read_to_string(&job.gameplay_dump).unwrap();
    // Recreating the table succeeds only if the drop did; the unit is deleted, and Log's row
    // finds no trigger to run.
    let units = dumped.split("<Units>").nth(1).and_then(|rest| rest.split("</Units>").next()).unwrap_or_default();
    assert!(!units.contains("UNIT_A"), "{dumped}");
    assert!(!dumped.contains("<Type>X</Type>"), "{dumped}");
}

/// A table whose rows a watched mod renumbered can still be renamed by a later mod, and the
/// rows keep their writers under the new name.
#[test]
fn a_renumbered_table_renamed_later_keeps_its_writers() {
    let (_, found) = watched(&[
        ("a.sql", Some("Alpha"), "INSERT INTO Unit_Things (ID, UnitType) VALUES (5, 'UNIT_GONE');"),
        ("b.sql", Some("Beta"), "UPDATE Unit_Things SET ID = 7 WHERE ID = 5;"),
        ("c.sql", Some("Gamma"), "ALTER TABLE Unit_Things RENAME TO Unit_Stuff; UPDATE Unit_Stuff SET ID = 8 WHERE ID = 7;"),
    ]);
    assert_eq!(
        found,
        [("Invalid Reference on Unit_Stuff.UnitType - \"UNIT_GONE\" does not exist in Units".to_owned(), Vec::<String>::new())]
    );
}
