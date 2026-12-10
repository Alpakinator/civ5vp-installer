//! What the game DLL does to the gameplay database each time the game loads it -
//! `CvDllDatabaseUtility::PerformDatabasePostProcessing` - done once at build, so a pack holds
//! the state the DLL would leave and its pass at load changes nothing.
//!
//! It has to be in the pack: Lua's `GameDefines` keeps the first value it reads for the whole
//! session, and reads the pack's before the DLL has run. A 43-civ pack holding the stock
//! `MAX_MAJOR_CIVS` of 22 stops Advanced Setup at 22 players, and map scripts take civs 23 to 43
//! for city states.
//!
//! In the DLL's order, each step as forgiving as the DLL's: a table that is not there, or a
//! statement that fails, is passed over as the DLL passes over it.

use civ5vp_core::DllPostProcessing;
use rusqlite::Connection;

use crate::watch::Watcher;

pub(crate) fn apply(
    conn: &Connection,
    post: &DllPostProcessing,
    watcher: Option<&mut Watcher>,
) -> Result<(), String> {
    let transaction = conn
        .unchecked_transaction()
        .map_err(|error| format!("begin the post-processing: {error}"))?;
    if post.remap_ids {
        remap_ids(&transaction, watcher);
    }
    post_defines(&transaction);
    // `ResourceUsage`: 1 for a resource a unit - or, in Vox Populi's DLL, a building - needs,
    // then 2 for one with happiness. The DLL's statements, word for word.
    let strategic = if post.building_resource_usage {
        "UPDATE Resources SET ResourceUsage = 1 WHERE EXISTS (SELECT * FROM \
         Unit_ResourceQuantityRequirements WHERE ResourceType = Type) OR EXISTS (SELECT * FROM \
         Building_ResourceQuantityRequirements WHERE ResourceType = Type)"
    } else {
        "UPDATE Resources SET ResourceUsage = 1 WHERE EXISTS (SELECT * FROM \
         Unit_ResourceQuantityRequirements WHERE ResourceType = Type)"
    };
    let _ = transaction.execute_batch(strategic);
    let _ = transaction.execute_batch("UPDATE Resources SET ResourceUsage = 2 where Happiness > 0");
    // The DLL's own constants, last, so they hold whatever the data said.
    if let Ok(mut insert_define) =
        transaction.prepare_cached("INSERT OR REPLACE INTO Defines(Name, Value) VALUES(?1, ?2)")
    {
        for (name, value) in &post.defines {
            let _ = insert_define.execute(rusqlite::params![name, value]);
        }
    }
    transaction
        .commit()
        .map_err(|error| format!("commit the post-processing: {error}"))
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// `DatabaseRemapper`: every table the `Remapper` table names, if it has rows and an `ID` that
/// is its primary key's first column, renumbered 0..n-1 in the order of its IDs - unless it
/// has a negative ID, which leaves the table as it is. Only the `ID` column changes: the DLL
/// updates nothing that refers to one.
fn remap_ids(conn: &Connection, mut watcher: Option<&mut Watcher>) {
    let Ok(tables) = strings(conn, "SELECT name FROM Remapper", []) else {
        return;
    };
    let mut moves: Vec<(i64, i64)> = Vec::new();
    for table in tables {
        let quoted_table = quote(&table);
        let keyed_by_id = conn
            .prepare(&format!("PRAGMA table_info({quoted_table})"))
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, i64>(5)?)))
                    .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            })
            .is_ok_and(|columns| columns.iter().any(|(name, pk)| name == "ID" && *pk == 1));
        if !keyed_by_id {
            continue;
        }
        let Ok(ids) = conn
            .prepare(&format!("SELECT ID FROM {quoted_table} ORDER BY ID"))
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| row.get::<_, i64>(0))
                    .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            })
        else {
            continue;
        };
        if ids.is_empty() || ids.first().is_some_and(|first| *first < 0) {
            continue;
        }
        moves.clear();
        for (new, old) in (0_i64..).zip(ids) {
            if new != old {
                moves.push((old, new));
            }
        }
        if moves.is_empty() {
            continue;
        }
        // Each new ID is at most the old one and the old ones ascend, so renumbering in this
        // order never meets an ID still in use.
        let Ok(mut update) =
            conn.prepare(&format!("UPDATE {quoted_table} SET ID = ?1 WHERE ID = ?2"))
        else {
            continue;
        };
        for &(old, new) in &moves {
            let _ = update.execute([new, old]);
        }
        if let Some(watcher) = watcher.as_deref_mut() {
            watcher.remap_rowids(&table, &moves);
        }
    }
}

/// Each `PostDefines` row: the define `Name` takes the row number of the row of `Table` whose
/// `Type` is `Key`, when there is one.
fn post_defines(conn: &Connection) {
    let Ok(rows) = conn
        .prepare("SELECT Name, Key, \"Table\" FROM PostDefines")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                })
                .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        })
    else {
        return;
    };
    let Ok(mut insert_define) =
        conn.prepare_cached("INSERT OR REPLACE INTO Defines(Name, Value) VALUES(?1, ?2)")
    else {
        return;
    };
    for (name, key, table) in rows {
        let (Some(name), Some(key), Some(table)) = (name, key, table) else {
            continue;
        };
        let found = conn
            .prepare_cached(&format!(
                "SELECT ROWID FROM {} WHERE Type = ?1 LIMIT 1",
                quote(&table)
            ))
            .and_then(|mut stmt| stmt.query_row([&key], |row| row.get::<_, i64>(0)));
        if let Ok(value) = found {
            let _ = insert_define.execute(rusqlite::params![name, value]);
        }
    }
}

fn strings<P: rusqlite::Params>(
    conn: &Connection,
    query: &str,
    params: P,
) -> Result<Vec<String>, rusqlite::Error> {
    let mut statement = conn.prepare(query)?;
    statement
        .query_map(params, |row| row.get::<_, String>(0))?
        .collect()
}
