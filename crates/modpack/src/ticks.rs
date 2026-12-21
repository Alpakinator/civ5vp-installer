//! The Launch ticks in the game's mods database (ticket 25).
//!
//! `cache/Civ5ModsDatabase.db` is the game's: it scans the MODS folder into it at every
//! start, and `Mods.Enabled` is the tick its Mods menu shows (ADR-0011). Of the rows the game
//! wrote, the installer changes that one column, and the `RowID`s of the ticked mods, which
//! it keeps in the order the game's scan gives them (ADR-0019).

use std::path::Path;

use civ5vp_core::{
    BoundaryError, ModRegistration, ModTick, ModsTableRow, ModsUnticked, TicksWritten,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

fn database_error(database: &Path, what: &str, error: &rusqlite::Error) -> BoundaryError {
    BoundaryError::new(
        "Could not tick the mods in the Mods menu. Start the game and tick them there \
         instead.",
        format!("mods database {}: {what}: {error}", database.display()),
    )
}

/// As [`database_error`], for [`untick`]: with a modpack there is nothing to tick, and the safe
/// way into the game is the one that leaves the Mods menu alone.
fn untick_error(database: &Path, what: &str, error: &rusqlite::Error) -> BoundaryError {
    BoundaryError::new(
        "Could not untick in the Mods menu what the modpack holds. Start the game and press \
         'Single Player', not 'Mods'.",
        format!("mods database {}: {what}: {error}", database.display()),
    )
}

/// The ticked mods, sorted; `None` when there is no database.
pub(crate) fn read(database: &Path) -> Result<Option<Vec<ModTick>>, BoundaryError> {
    if !database.is_file() {
        return Ok(None);
    }
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| database_error(database, "open", &error))?;
    ticks_in(&connection)
        .map(Some)
        .map_err(|error| database_error(database, "read Mods", &error))
}

/// Every row of `Mods` in `RowID` order, with its name and `.modinfo`, for a bug report; `None`
/// when there is no database. The report is made while the game may run, so the file is
/// opened read-only and never written, and the read waits a little for a game that is writing
/// it. A `-journal` beside it that the game left mid-write - it crashed, or still writes - is
/// one only the game may finish or undo: a connection that may write rolls it back on its
/// first read, which changes the database of the game; a read-only one stops with "attempt to
/// write a readonly database" and leaves both files as they are (checked with SQLite on a copy,
/// 2026-12-21). That is said as why the table could not be read.
pub(crate) fn mods_table(database: &Path) -> Result<Option<Vec<ModsTableRow>>, BoundaryError> {
    if !database.is_file() {
        return Ok(None);
    }
    let unread = |what: &str, error: &rusqlite::Error| {
        let journal = std::path::PathBuf::from(format!("{}-journal", database.display()));
        let why = if std::fs::metadata(&journal).is_ok_and(|meta| meta.len() > 0) {
            " Civ5ModsDatabase.db-journal lies beside it: the game was writing the database \
             when the report was made, or stopped while writing it, and only the game may \
             finish or undo that. The report left both files as they are."
        } else if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) {
            " The game was writing it when the report was made."
        } else {
            ""
        };
        BoundaryError::new(
            "The Mods table could not be read.",
            format!("{}: {what}: {error}.{why}", database.display()),
        )
    };
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| unread("open", &error))?;
    connection
        .busy_timeout(std::time::Duration::from_secs(2))
        .map_err(|error| unread("wait for the game", &error))?;
    mods_rows(&connection)
        .map(Some)
        .map_err(|error| unread("read Mods", &error))
}

/// The name is the `Name` among the `ModProperties` of the mod; the `.modinfo` the one file of
/// its `ModFiles` that is one. `Version` is text in `Mods` and a number in the others, so it is
/// compared as a number, as the triggers of the game compare it.
fn mods_rows(connection: &Connection) -> Result<Vec<ModsTableRow>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT m.RowID, m.ModID, CAST(m.Version AS TEXT), m.Enabled, \
           (SELECT p.Value FROM ModProperties p \
            WHERE p.ModID = m.ModID AND p.Version = CAST(m.Version AS INTEGER) \
              AND p.Name = 'Name'), \
           (SELECT f.EvaluatedPath FROM ModFiles f \
            WHERE f.ModID = m.ModID AND f.Version = CAST(m.Version AS INTEGER) \
              AND lower(f.Path) LIKE '%.modinfo' \
            ORDER BY f.Path LIMIT 1) \
         FROM Mods m ORDER BY m.RowID",
    )?;
    statement
        .query_map([], |row| {
            Ok(ModsTableRow {
                row_id: row.get(0)?,
                id: row.get(1)?,
                version: row.get(2)?,
                enabled: row.get(3)?,
                name: row.get(4)?,
                modinfo: row.get(5)?,
            })
        })?
        .collect()
}

fn ticks_in(connection: &Connection) -> Result<Vec<ModTick>, rusqlite::Error> {
    let mut statement = connection
        .prepare("SELECT lower(ModID), CAST(Version AS INTEGER) FROM Mods WHERE Enabled = 1")?;
    let mut ticks = statement
        .query_map([], |row| {
            Ok(ModTick {
                id: row.get(0)?,
                version: u32::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    ticks.sort();
    ticks.dedup();
    Ok(ticks)
}

/// Tick exactly `ticked`, untick every other row. A mod whose scan the game keeps gets only
/// its tick; any other is written whole, as the game's scan writes it.
pub(crate) fn write(
    database: &Path,
    ticked: &[ModRegistration],
) -> Result<TicksWritten, BoundaryError> {
    let created = !database.is_file();
    if created && let Some(cache) = database.parent() {
        std::fs::create_dir_all(cache).map_err(|error| {
            BoundaryError::new(
                "Could not tick the mods in the Mods menu. Start the game and tick them \
                 there instead.",
                format!("mods database: create {}: {error}", cache.display()),
            )
        })?;
    }
    let mut connection = open_for_writing(database, database_error)?;
    let transaction = connection
        .transaction()
        .map_err(|error| database_error(database, "begin", &error))?;
    if created {
        transaction
            .execute_batch(GAME_SCHEMA)
            .map_err(|error| database_error(database, "create the game's tables", &error))?;
    }
    // Without its version row the game takes the file for a new database and unticks every
    // mod in it (ticket 19, G1). It is the game's own row: written only when missing.
    transaction
        .execute(
            "INSERT OR IGNORE INTO ModSystemSettings (Name, Value) VALUES ('Version', '14')",
            [],
        )
        .map_err(|error| database_error(database, "write ModSystemSettings", &error))?;
    transaction
        .execute("UPDATE Mods SET Enabled = 0 WHERE Enabled != 0", [])
        .map_err(|error| database_error(database, "untick", &error))?;
    // The game's own spelling of the MODS folder, where it has written one: on Windows the
    // case of a path can differ from the installer's, and the game compares it exactly.
    let mods_root = game_mods_root(&transaction)
        .map_err(|error| database_error(database, "read ScannedFiles", &error))?;
    let mut registered = Vec::new();
    for mod_ in ticked {
        let root = mods_root.as_deref().unwrap_or(&mod_.mods_root);
        let kept = scan_is_kept(&transaction, mod_, root)
            .map_err(|error| database_error(database, "read the game's scan", &error))?;
        if kept {
            transaction
                .execute(
                    "UPDATE Mods SET Enabled = 1 \
                     WHERE lower(ModID) = lower(?1) AND CAST(Version AS INTEGER) = ?2",
                    params![mod_.id, mod_.version],
                )
                .map_err(|error| database_error(database, "tick", &error))?;
        } else {
            register(&transaction, mod_, root)
                .map_err(|error| database_error(database, "register a mod", &error))?;
            registered.push(mod_.tick());
        }
    }
    in_scan_order(&transaction, ticked)
        .map_err(|error| database_error(database, "order the mods", &error))?;
    let ticked =
        ticks_in(&transaction).map_err(|error| database_error(database, "read back", &error))?;
    transaction
        .commit()
        .map_err(|error| database_error(database, "commit", &error))?;
    registered.sort();
    Ok(TicksWritten { ticked, registered })
}

/// With a Modpack deployed: untick every version of each mod `held` names, and leave every
/// other tick as the game has it. Those are the player's, made in the Mods menu for mods that
/// are not in the pack and load through it - players keep Really Advanced Setup there beside a
/// pack, and one reported the launcher "keeps overwriting" that while every Play unticked it.
/// Of `kept`, the rows still ticked are put in the order the game writes them in when it scans, as
/// [`write`] puts its own; nothing else of theirs changes. No database, no write: one the game
/// has not made has nothing ticked, and the game makes its own at its start.
///
/// One connection, opened to be written, and one transaction, as [`write`]: a game that
/// crashed while writing the file leaves a journal, which SQLite rolls back only on a
/// connection that may write - opened read-only, the read fails with "attempt to write a
/// readonly database" (found 2026-12-21, with the journal of a writer killed mid-way).
pub(crate) fn untick(
    database: &Path,
    held: &[String],
    kept: &[ModRegistration],
) -> Result<ModsUnticked, BoundaryError> {
    if !database.is_file() {
        return Ok(ModsUnticked::default());
    }
    let mut connection = open_for_writing(database, untick_error)?;
    let transaction = connection
        .transaction()
        .map_err(|error| untick_error(database, "begin", &error))?;
    let mut unticked = Vec::new();
    for id in held {
        let changed = transaction
            .execute(
                "UPDATE Mods SET Enabled = 0 WHERE Enabled != 0 AND lower(ModID) = lower(?1)",
                params![id],
            )
            .map_err(|error| untick_error(database, "untick", &error))?;
        if changed > 0 {
            unticked.push(id.clone());
        }
    }
    let mut still_ticked = Vec::new();
    for mod_ in kept {
        let ticked: Option<i64> = transaction
            .query_row(
                "SELECT 1 FROM Mods WHERE Enabled = 1 \
                 AND lower(ModID) = lower(?1) AND CAST(Version AS INTEGER) = ?2",
                params![mod_.id, mod_.version],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| untick_error(database, "read Mods", &error))?;
        if ticked.is_some() {
            still_ticked.push(mod_.clone());
        }
    }
    in_scan_order(&transaction, &still_ticked)
        .map_err(|error| untick_error(database, "order the mods", &error))?;
    let ticked =
        ticks_in(&transaction).map_err(|error| untick_error(database, "read back", &error))?;
    transaction
        .commit()
        .map_err(|error| untick_error(database, "commit", &error))?;
    unticked.sort();
    Ok(ModsUnticked { unticked, ticked })
}

/// `database`, opened to be written; a failure said by `said`.
fn open_for_writing(
    database: &Path,
    said: fn(&Path, &str, &rusqlite::Error) -> BoundaryError,
) -> Result<Connection, BoundaryError> {
    let connection = Connection::open(database).map_err(|error| said(database, "open", &error))?;
    // The game's schema declares foreign keys onto `Mods(ModID, Version)`, which has no unique
    // key to refer to, so SQLite refuses every write with them on. The game runs with them
    // off, SQLite's own default; this build of SQLite turns them on.
    connection
        .pragma_update(None, "foreign_keys", false)
        .map_err(|error| said(database, "turn off foreign keys", &error))?;
    Ok(connection)
}

/// Gives the ticked mods' rows their `RowID`s in the order the game's own scan writes them: the
/// MODS folders as Windows lists them, by name compared in upper case.
///
/// The game reads the activated mods' files in the order of their rows, and of two files of one
/// name the later mod's is the one used: `(2) Vox Populi` replaces `(1) Community Patch`'s
/// `CultureOverview`, `WorldView` and `AssignStartingPlots`, `(3a)` the Community Patch's EUI
/// screens, and More Wonders Vox Populi's natural wonder placement. Checked in game
/// (2026-12-20): with the same rows numbered in the order of the mods' IDs, the Community
/// Patch's copies loaded, the Culture Overview had no Optimize buttons, a squad moved one unit,
/// and with More Wonders no city-state was placed. Only the numbers change: the other tables
/// name a mod by its ID and version, and the rows not ticked keep theirs.
fn in_scan_order(
    connection: &Connection,
    ticked: &[ModRegistration],
) -> Result<(), rusqlite::Error> {
    let mut rows = Vec::new();
    for mod_ in ticked {
        let row: Option<i64> = connection
            .query_row(
                "SELECT RowID FROM Mods \
                 WHERE lower(ModID) = lower(?1) AND CAST(Version AS INTEGER) = ?2",
                params![mod_.id, mod_.version],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(row) = row {
            rows.push((windows_order(mod_), row));
        }
    }
    renumber(connection, &moves(rows))
}

/// Puts the rows of the ticked mods in the order of the scan the game runs, as [`write`] leaves
/// them, and changes nothing else: no tick, no untick, no other row. Whether it changed the
/// order; a database already in it, or none, is not written at all.
///
/// Play has written that order since 2.1.8. A database last written by 2.1.7 or older holds the
/// rows in the order of the mod IDs, the Community Patch after Vox Populi (ADR-0019), and a game
/// started from Steam loads the mods as the rows stand.
pub(crate) fn order(database: &Path) -> Result<bool, BoundaryError> {
    let failed = |what: &str, error: &dyn std::fmt::Display| {
        BoundaryError::new(
            "Could not put the mods ticked in the Mods menu in the order the game loads them. \
             Press Play to start the game: Play puts them in that order first.",
            format!("mods database {}: {what}: {error}", database.display()),
        )
    };
    if !database.is_file() {
        return Ok(false);
    }
    let reading = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| failed("open", &error))?;
    let in_order = moves(
        ticked_in_mods(&reading).map_err(|error| failed("read the ticked mods", &error))?,
    )
    .is_empty();
    drop(reading);
    if in_order {
        return Ok(false);
    }
    // ADR-0011 rule 3 reads a mods database written after the gameplay database as a modded
    // cache and refuses a Modpack snapshot from it until the game starts again. This write
    // changes no tick and no `Activated`, only the numbers of rows, so the time it was last
    // written is put back after it (ADR-0019): a player who quits the game to get a clean
    // cache, as a refused snapshot tells them to, is not refused once more because the
    // launcher put the rows in order as the game closed.
    let written = std::fs::metadata(database)
        .and_then(|metadata| metadata.modified())
        .map_err(|error| failed("read when it was written", &error))?;
    let mut connection = Connection::open(database).map_err(|error| failed("open", &error))?;
    // As in `write`: the foreign keys in the schema of the game name no unique key, and SQLite
    // refuses every write with them on.
    connection
        .pragma_update(None, "foreign_keys", false)
        .map_err(|error| failed("turn off foreign keys", &error))?;
    let transaction = connection
        .transaction()
        .map_err(|error| failed("begin", &error))?;
    let moves = ticked_in_mods(&transaction)
        .map(moves)
        .map_err(|error| failed("read the ticked mods", &error))?;
    renumber(&transaction, &moves).map_err(|error| failed("order the mods", &error))?;
    transaction
        .commit()
        .map_err(|error| failed("commit", &error))?;
    // Closed before the time is set, so that nothing SQLite writes as it closes comes after.
    drop(connection);
    // The order is in by now, and it is what the game loads by; a time not put back costs only
    // the next snapshot one more start of the game, as after a Play, so it is not an error.
    let _ = std::fs::File::options()
        .write(true)
        .open(database)
        .and_then(|file| file.set_modified(written));
    Ok(!moves.is_empty())
}

/// Each ticked mod in MODS, with its `RowID`, by where the scan of the game comes to its
/// `.modinfo` ([`scan_place`]): of the files of the mod, the one `ScannedFiles` names, the link
/// the trigger `OnDeleteScannedFile` of the game takes. A ticked row without one keeps its
/// number, and so does one outside MODS: the scenarios that come with the game, which a
/// database the game made lists after the mods in MODS.
fn ticked_in_mods(connection: &Connection) -> Result<Vec<(Vec<String>, i64)>, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT m.RowID, min(f.EvaluatedPath) FROM Mods m \
         JOIN ModFiles f ON f.ModID = m.ModID AND f.Version = m.Version \
         JOIN ScannedFiles s ON s.FileName = f.EvaluatedPath \
         WHERE m.Enabled = 1 GROUP BY m.RowID",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut placed = Vec::new();
    for row in rows {
        let (row, modinfo) = row?;
        if let Some(place) = scan_place(&modinfo) {
            placed.push((place, row));
        }
    }
    Ok(placed)
}

/// Where the scan of the game comes to the `.modinfo` at `path`, a Windows path in the MODS
/// folder: the folders below MODS and the file, in upper case, as [`windows_order`] gives them.
/// `None` outside MODS.
fn scan_place(path: &str) -> Option<Vec<String>> {
    const MODS: &str = "\\mods\\";
    let at = path.to_ascii_lowercase().find(MODS)?;
    Some(
        path[at + MODS.len()..]
            .split('\\')
            .map(str::to_uppercase)
            .collect(),
    )
}

/// Which `RowID`s move where so that `rows` come in the order of their places, each taking a
/// number they already hold between them: `(from, to)`, none when they are in order.
fn moves(mut rows: Vec<(Vec<String>, i64)>) -> Vec<(i64, i64)> {
    let mut numbers: Vec<i64> = rows.iter().map(|(_, row)| *row).collect();
    numbers.sort_unstable();
    rows.sort();
    rows.into_iter()
        .map(|(_, row)| row)
        .zip(numbers)
        .filter(|(from, to)| from != to)
        .collect()
}

fn renumber(connection: &Connection, moves: &[(i64, i64)]) -> Result<(), rusqlite::Error> {
    // Through numbers no row has, so that no two rows hold one number on the way.
    for (from, _) in moves {
        connection.execute(
            "UPDATE Mods SET RowID = ?1 WHERE RowID = ?2",
            params![-from, from],
        )?;
    }
    for (from, to) in moves {
        connection.execute(
            "UPDATE Mods SET RowID = ?1 WHERE RowID = ?2",
            params![to, -from],
        )?;
    }
    Ok(())
}

/// Where Windows lists a mod's `.modinfo` under MODS: by each folder, then the file, every name
/// compared in upper case as NTFS compares them (Wine lowers them, which orders `_` against
/// letters the other way round).
fn windows_order(mod_: &ModRegistration) -> Vec<String> {
    mod_.folder
        .split('\\')
        .chain([mod_.modinfo.as_str()])
        .map(str::to_uppercase)
        .collect()
}

/// The MODS folder as the game spells it in `ScannedFiles`, without the trailing `\`.
fn game_mods_root(connection: &Connection) -> Result<Option<String>, rusqlite::Error> {
    let mut statement = connection.prepare("SELECT FileName FROM ScannedFiles")?;
    let names = statement.query_map([], |row| row.get::<_, String>(0))?;
    for name in names {
        let name = name?;
        if let Some(at) = name.to_ascii_lowercase().find("\\mods\\") {
            return Ok(Some(name[..at + "\\mods".len()].to_owned()));
        }
    }
    Ok(None)
}

fn scanned_file(mod_: &ModRegistration, root: &str) -> String {
    format!("{root}\\{}\\{}", mod_.folder, mod_.modinfo)
}

/// The two halves the game stores a file time in: the high 32 bits, and the low 32 bits read
/// as a signed number.
fn halves(filetime: u64) -> (i64, i64) {
    let high = i64::try_from(filetime >> 32).unwrap_or(0);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the low half, as the game stores it"
    )]
    let low = i64::from(filetime as u32 as i32);
    (high, low)
}

/// Whether the game would keep its scan of `mod_` at its next start: a row for it, and a
/// `ScannedFiles` row naming its `.modinfo` with its current time (ticket 19).
fn scan_is_kept(
    connection: &Connection,
    mod_: &ModRegistration,
    root: &str,
) -> Result<bool, rusqlite::Error> {
    let row: Option<i64> = connection
        .query_row(
            "SELECT RowID FROM Mods WHERE lower(ModID) = lower(?1) AND CAST(Version AS INTEGER) = ?2",
            params![mod_.id, mod_.version],
            |row| row.get(0),
        )
        .optional()?;
    if row.is_none() {
        return Ok(false);
    }
    let (high, low) = halves(mod_.modinfo_time);
    let scanned: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM ScannedFiles WHERE FileName = ?1 AND HighDateTime = ?2 AND LowDateTime = ?3",
            params![scanned_file(mod_, root), high, low],
            |row| row.get(0),
        )
        .optional()?;
    Ok(scanned.is_some())
}

/// Write `mod_` as the game's scan writes it, ticked: its rows replaced, its `.modinfo`'s
/// `ScannedFiles` row set to its current time.
fn register(
    connection: &Connection,
    mod_: &ModRegistration,
    root: &str,
) -> Result<(), rusqlite::Error> {
    // As the game's scan does with a `.modinfo` that changed: what was read from it goes
    // first - by the game's own trigger on this row, an older version of the mod under the
    // same file included, which would otherwise stay in the Mods menu's data beside this one.
    connection.execute(
        "DELETE FROM ScannedFiles WHERE FileName = ?1",
        params![scanned_file(mod_, root)],
    )?;
    // The game's own trigger takes the child rows along.
    connection.execute(
        "DELETE FROM Mods WHERE lower(ModID) = lower(?1) AND CAST(Version AS INTEGER) = ?2",
        params![mod_.id, mod_.version],
    )?;
    let version = mod_.version.to_string();
    connection.execute(
        "INSERT INTO Mods (ModID, Version, Type, Installed, Enabled, Activated) \
         VALUES (?1, ?2, 1, 1, 1, 0)",
        params![mod_.id, version],
    )?;
    for (name, value) in &mod_.properties {
        connection.execute(
            "INSERT OR REPLACE INTO ModProperties (ModID, Version, Name, Value) VALUES (?1, ?2, ?3, ?4)",
            params![mod_.id, mod_.version, name, value],
        )?;
    }
    let folder = format!("{root}\\{}", mod_.folder);
    for file in &mod_.files {
        connection.execute(
            "INSERT OR REPLACE INTO ModFiles (ModID, Version, Path, md5, EvaluatedPath, Import) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                mod_.id,
                mod_.version,
                file.path,
                file.md5,
                format!("{folder}\\{}", file.path),
                file.import
            ],
        )?;
    }
    for (location, action, param) in &mod_.actions {
        connection.execute(
            "INSERT INTO ModActions (ModID, Version, Location, Action, Param1) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![mod_.id, mod_.version, location, action, param],
        )?;
    }
    for entry_point in &mod_.entry_points {
        connection.execute(
            "INSERT INTO ModEntryPoints (ModID, Version, Name, Description, Type, File) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                mod_.id,
                mod_.version,
                entry_point.name,
                entry_point.description,
                entry_point.kind,
                entry_point.file
            ],
        )?;
    }
    for related in &mod_.relationships {
        connection.execute(
            "INSERT INTO ModRelationships (ModID, Version, Type, RelModId, MinVersion, MaxVersion, RelModTitle) \
             VALUES (?1, ?2, ?3, ?4, coalesce(?5, 0), coalesce(?6, 2147483647), ?7)",
            params![
                mod_.id,
                mod_.version,
                related.kind,
                related.id,
                related.min_version,
                related.max_version,
                related.title
            ],
        )?;
    }
    for related in &mod_.dlc_relationships {
        connection.execute(
            "INSERT INTO DlcRelationships (ModID, Version, Type, PackageId, MinVersion, MaxVersion) \
             VALUES (?1, ?2, ?3, ?4, coalesce(?5, 0), coalesce(?6, 1))",
            params![
                mod_.id,
                mod_.version,
                related.kind,
                related.id,
                related.min_version,
                related.max_version
            ],
        )?;
    }
    for (kind, min, max) in &mod_.game_versions {
        connection.execute(
            "INSERT INTO GameVersionRelationships (ModID, Version, Type, MinVersion, MaxVersion) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![mod_.id, mod_.version, kind, min, max],
        )?;
    }
    let (high, low) = halves(mod_.modinfo_time);
    connection.execute(
        "INSERT OR REPLACE INTO ScannedFiles (FileName, HighDateTime, LowDateTime) VALUES (?1, ?2, ?3)",
        params![scanned_file(mod_, root), high, low],
    )?;
    Ok(())
}

/// The game's own schema for `Civ5ModsDatabase.db`, as it creates the file (Civilization V
/// build 26577625, read from a game-written database) - used only when there is no file yet.
const GAME_SCHEMA: &str = "\
CREATE TABLE SteamWorkshopSubscribedFiles('PublishedFileId' INTEGER PRIMARY KEY, 'FileName' TEXT, 'Title' TEXT, 'State' TEXT, 'LastUpdated' INTEGER);
CREATE TABLE SteamWorkshopMods('PublishedFileId' INTEGER NOT NULL, 'ModId' TEXT NOT NULL, 'Version' INTEGER NOT NULL);
CREATE TABLE Mods('RowID' INTEGER PRIMARY KEY  AUTOINCREMENT  NOT NULL , 'ModID' TEXT NOT NULL , 'Version' TEXT, 'Type' INTEGER DEFAULT 1, 'Installed' BOOL DEFAULT 0, 'Enabled' BOOL DEFAULT 0, 'Activated' BOOL DEFAULT 0, 'LastRetrieved' DATETIME);
CREATE TABLE ModActions('ModID' TEXT NOT NULL , 'Version' INTEGER NOT NULL, 'Location' TEXT NOT NULL , 'Action' TEXT NOT NULL , 'Param1' TEXT, FOREIGN KEY (ModID, Version) REFERENCES Mods(ModID, Version));
CREATE TABLE ModRelationships('ModID' TEXT NOT NULL, 'Version' INTEGER NOT NULL, 'Type' INTEGER NOT NULL, 'RelModId' TEXT NOT NULL, MinVersion INTEGER DEFAULT 0, MaxVersion INTEGER DEFAULT 2147483647, RelModTitle TEXT, FOREIGN KEY(ModID, Version) REFERENCES Mods(ModID, Version));
CREATE TABLE DlcRelationships('ModID' TEXT NOT NULL, 'Version' INTEGER NOT NULL, 'Type' INTEGER NOT NULL, 'PackageId' TEXT NOT NULL, MinVersion INTEGER DEFAULT 0, MaxVersion INTEGER DEFAULT 1, FOREIGN KEY(ModID, Version) REFERENCES Mods(ModID, Version));
CREATE TABLE GameVersionRelationships('ModID' TEXT NOT NULL, 'Version' INTEGER NOT NULL, 'Type' INTEGER NOT NULL, MinVersion DEFAULT '1.0.0.0', MaxVersion NOT NULL, FOREIGN KEY(ModID, Version) REFERENCES Mods(ModID, Version));
CREATE TABLE ModEntryPoints('ModID' TEXT NOT NULL , 'Version' INTEGER NOT NULL, 'Name' TEXT NOT NULL , 'Description' TEXT NOT NULL, 'Type' TEXT NOT NULL, 'File' TEXT, FOREIGN KEY (ModID, Version) REFERENCES Mods(ModID, Version));
CREATE TABLE ModRatings('RecordID');
CREATE TABLE ModFiles('ModID' TEXT NOT NULL , 'Version' INTEGER NOT NULL, 'Path' TEXT NOT NULL , 'md5' TEXT, 'EvaluatedPath' TEXT, Import INTEGER DEFAULT 0, PRIMARY KEY ('ModID', 'Version', 'Path'), FOREIGN KEY (ModID, Version) REFERENCES Mods(ModID, Version));
CREATE TABLE ModProperties('ModID' TEXT NOT NULL , 'Version' INTEGER NOT NULL, 'Name' TEXT NOT NULL , 'Value' TEXT, PRIMARY KEY ('ModID', 'Version', 'Name'), FOREIGN KEY (ModID, Version) REFERENCES Mods(ModID, Version));
CREATE TABLE ModSystemSettings('Name' TEXT PRIMARY KEY NOT NULL, 'Value' TEXT);
CREATE TABLE ScannedFiles('FileName' TEXT PRIMARY KEY NOT NULL, 'HighDateTime' INTEGER NOT NULL, 'LowDateTime' INTEGER NOT NULL);
CREATE INDEX ModsEnabledIndex On Mods('Enabled');
CREATE INDEX ModActionsIndex On ModActions('ModID', 'Version', 'Location');
CREATE INDEX ModRelationshipsIndex ON ModRelationships('ModID', 'Version', 'Type');
CREATE INDEX DlcRelationshipsIndex ON DlcRelationships('ModID', 'Version', 'Type');
CREATE INDEX GameVersionRelationshipsIndex ON GameVersionRelationships('ModID', 'Version', 'Type');
CREATE TRIGGER OnDeleteMod AFTER DELETE ON Mods BEGIN DELETE from ModProperties where ModID = old.ModID and Version = old.Version; DELETE from ModFiles where ModID = old.ModID and Version = old.Version; DELETE from ModActions where ModID = old.ModID and Version = old.Version; DELETE from ModEntryPoints where ModID = old.ModID and Version = old.Version; DELETE from ModRelationships where ModID = old.ModID and Version = old.Version; DELETE from DlcRelationships where ModID = old.ModID and Version = old.Version; DELETE from GameVersionRelationships where ModID = old.ModID and Version = old.Version; DELETE from SteamWorkshopMods where ModId = old.ModID and Version = old.Version;END;
CREATE TRIGGER OnDeleteScannedFile AFTER DELETE ON ScannedFiles BEGIN DELETE FROM Mods WHERE EXISTS (SELECT 1 FROM ModFiles WHERE EvaluatedPath = old.FileName AND ModID = Mods.ModID AND Version = Mods.Version);END;
CREATE TRIGGER OnDeleteSteamWorkshopMod AFTER DELETE On SteamWorkshopMods BEGIN Update SteamWorkshopSubscribedFiles SET State = 'Invalid' WHERE PublishedFileId = old.PublishedFileId; END;
";
