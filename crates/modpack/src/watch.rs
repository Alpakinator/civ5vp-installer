//! Which mod changed which value: while a watched update runs, every value an UPDATE changes in
//! the gameplay database is written down with the mod it belongs to, so two of the player's
//! mods changing the same value can be told apart from two that only meet in a file name.
//!
//! Temporary triggers do the writing, one per table, kept in the connection's `temp` schema:
//! nothing of them reaches the database file or the dump. A table a mod creates partway is
//! watched from the next watched update on. Rows added or removed are not followed - two mods
//! adding the same row is already the game's own error, which the validation reports.

use civ5vp_core::OverwrittenValue;
use rusqlite::Connection;

const OWNER_TABLE: &str = "civ5vp_watch_owner";
const CHANGES_TABLE: &str = "civ5vp_watch_changes";
const TRIGGER_PREFIX: &str = "civ5vp_watch_";

/// The bookkeeping tables, once per merge that watches anything.
pub(crate) fn prepare(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(&format!(
        "CREATE TEMP TABLE {OWNER_TABLE} (owner TEXT NOT NULL);
         CREATE TEMP TABLE {CHANGES_TABLE} (
             seq INTEGER PRIMARY KEY, tbl TEXT NOT NULL, rid INTEGER NOT NULL,
             col TEXT NOT NULL, owner TEXT NOT NULL);"
    ))
    .map_err(|error| format!("prepare the value watch: {error}"))
}

/// Who the next update is written down as: `Some` mod, or `None` for an update nobody needs
/// told apart (the managed mods). Every table without a trigger gets one first.
pub(crate) fn set_owner(conn: &Connection, owner: Option<&str>) -> Result<(), String> {
    conn.execute(&format!("DELETE FROM temp.{OWNER_TABLE}"), [])
        .map_err(|error| format!("clear the watch owner: {error}"))?;
    let Some(owner) = owner else {
        return Ok(());
    };
    watch_new_tables(conn)?;
    conn.execute(
        &format!("INSERT INTO temp.{OWNER_TABLE} (owner) VALUES (?1)"),
        [owner],
    )
    .map(drop)
    .map_err(|error| format!("set the watch owner: {error}"))
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// A trigger on every table of `main` that has none yet. A table without a rowid has no
/// stable row to name and is left unwatched.
fn watch_new_tables(conn: &Connection) -> Result<(), String> {
    let unwatched: Vec<(String, String)> = {
        let mut statement = conn
            .prepare(&format!(
                "SELECT name, COALESCE(sql, '') FROM main.sqlite_master
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
                   AND '{TRIGGER_PREFIX}' || name NOT IN
                       (SELECT name FROM temp.sqlite_master WHERE type = 'trigger')"
            ))
            .map_err(|error| error.to_string())?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .and_then(Iterator::collect)
            .map_err(|error| error.to_string())?
    };
    for (table, sql) in unwatched {
        if sql.to_ascii_uppercase().contains("WITHOUT ROWID") {
            continue;
        }
        let columns: Vec<String> = {
            let mut statement = conn
                .prepare(&format!("PRAGMA main.table_info({})", quote(&table)))
                .map_err(|error| error.to_string())?;
            statement
                .query_map([], |row| row.get(1))
                .and_then(Iterator::collect)
                .map_err(|error| error.to_string())?
        };
        if columns.is_empty() {
            continue;
        }
        let mut body = String::new();
        for column in &columns {
            body.push_str(&format!(
                "INSERT INTO {CHANGES_TABLE} (tbl, rid, col, owner)
                 SELECT {table_literal}, NEW.rowid, {column_literal}, owner FROM {OWNER_TABLE}
                 WHERE OLD.{column} IS NOT NEW.{column};\n",
                table_literal = literal(&table),
                column_literal = literal(column),
                column = quote(column),
            ));
        }
        conn.execute_batch(&format!(
            "CREATE TEMP TRIGGER {trigger} AFTER UPDATE ON main.{table}
             WHEN EXISTS (SELECT 1 FROM {OWNER_TABLE})
             BEGIN
             {body}
             END;",
            trigger = quote(&format!("{TRIGGER_PREFIX}{table}")),
            table = quote(&table),
        ))
        .map_err(|error| format!("watch {table}: {error}"))?;
    }
    Ok(())
}

/// Every value a later mod changed after an earlier, different one had: one entry per earlier
/// mod and value, the value as the last mod left it. In the order the values were first
/// changed.
pub(crate) fn overwritten(conn: &Connection) -> Result<Vec<OverwrittenValue>, String> {
    let changes: Vec<(String, i64, String, String)> = {
        let mut statement = conn
            .prepare(&format!(
                "SELECT tbl, rid, col, owner FROM temp.{CHANGES_TABLE} ORDER BY seq"
            ))
            .map_err(|error| error.to_string())?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
            .and_then(Iterator::collect)
            .map_err(|error| error.to_string())?
    };
    // Each value with the mods that changed it, in the order they did.
    let mut cells: Vec<((String, i64, String), Vec<String>)> = Vec::new();
    let mut index: std::collections::BTreeMap<(String, i64, String), usize> =
        std::collections::BTreeMap::new();
    for (table, row, column, owner) in changes {
        let key = (table, row, column);
        let at = *index.entry(key.clone()).or_insert_with(|| {
            cells.push((key, Vec::new()));
            cells.len() - 1
        });
        let owners = &mut cells[at].1;
        owners.retain(|earlier| *earlier != owner);
        owners.push(owner);
    }
    let mut found = Vec::new();
    for ((table, row, column), owners) in cells {
        let Some((later, earlier)) = owners.split_last() else {
            continue;
        };
        if earlier.is_empty() {
            continue;
        }
        let label = row_label(conn, &table, row);
        for earlier in earlier {
            found.push(OverwrittenValue {
                earlier: earlier.clone(),
                later: later.clone(),
                table: table.clone(),
                row: label.clone(),
                column: column.clone(),
            });
        }
    }
    Ok(found)
}

/// What a player would call the row: its `Type`, or the types it joins (`UNIT_SWORDSMAN,
/// FLAVOR_OFFENSE` for a `Unit_Flavors` row), else its `ID`, else its place.
fn row_label(conn: &Connection, table: &str, row: i64) -> String {
    let columns: Vec<String> = conn
        .prepare(&format!("PRAGMA main.table_info({})", quote(table)))
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get(1))
                .and_then(Iterator::collect)
        })
        .unwrap_or_default();
    let naming: Vec<&String> = match columns.iter().find(|column| column.as_str() == "Type") {
        Some(column) => vec![column],
        None => {
            let types: Vec<&String> = columns
                .iter()
                .filter(|column| column.ends_with("Type"))
                .collect();
            if types.is_empty() {
                columns.iter().filter(|column| column.as_str() == "ID").collect()
            } else {
                types
            }
        }
    };
    let value = |column: &String| -> Option<String> {
        conn.query_row(
            &format!(
                "SELECT CAST({} AS TEXT) FROM main.{} WHERE rowid = ?1",
                quote(column),
                quote(table)
            ),
            [row],
            |found| found.get::<_, Option<String>>(0),
        )
        .ok()
        .flatten()
    };
    let parts: Vec<String> = naming.iter().filter_map(|column| value(column)).collect();
    if parts.is_empty() {
        format!("row {row}")
    } else {
        parts.join(", ")
    }
}
