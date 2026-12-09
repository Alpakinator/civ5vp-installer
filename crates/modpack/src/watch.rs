//! Which mod changed which value: while a watched update runs, every value an UPDATE changes in
//! the gameplay database is written down with the mod it belongs to, so two of the player's
//! mods changing the same value can be told apart from two that only meet in a file name.
//!
//! Temporary triggers do the writing, kept in the connection's `temp` schema: nothing of them
//! reaches the database file or the dump. Only the tables the player's mods write to carry
//! them: SQLite's authorizer names, as each statement of theirs is compiled, every table it -
//! and every trigger it sets off - writes to, and those get triggers before it runs. A thousand
//! tables watched whether written or not took most of a second to set up, and their triggers
//! were compiled into every statement that wrote to one. A table nobody's mod writes to has
//! nothing of theirs to tell, so nothing is lost.
//!
//! The rows a watched update adds are written down too, with an empty column: whose a row is
//! when the Database Validation finds it pointing at nothing ([`written_by`]). A row removed is
//! written down as nobody's, so a row added later in its place is not taken for the removed
//! one's. A row whose rowid changes - the DLL's renumbering of `ID`s, after the updates - takes
//! what was written down of it along.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use civ5vp_core::OverwrittenValue;
use rusqlite::Connection;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

const OWNER_TABLE: &str = "civ5vp_watch_owner";
const CHANGES_TABLE: &str = "civ5vp_watch_changes";
const TRIGGER_PREFIX: &str = "civ5vp_watch_";
/// The other triggers of a table, named so none can be a [`TRIGGER_PREFIX`] name of a table.
const ADDED_PREFIX: &str = "civ5vp_added_";
const REMOVED_PREFIX: &str = "civ5vp_removed_";
const MOVED_PREFIX: &str = "civ5vp_moved_";

/// The tables a watched statement writes to, as the authorizer names them while it is compiled.
#[derive(Default)]
struct Written {
    /// A mod's update is running: what its statements write is to be watched.
    owned: bool,
    tables: BTreeSet<String>,
}

/// The watch of one merge.
pub(crate) struct Watch {
    written: Arc<Mutex<Written>>,
}

impl Watch {
    /// The bookkeeping tables, and the authorizer on `conn`.
    pub(crate) fn start(conn: &Connection) -> Result<Self, String> {
        prepare(conn)?;
        let written = Arc::new(Mutex::new(Written::default()));
        let hooked = Arc::clone(&written);
        conn.authorizer(Some(move |context: AuthContext<'_>| {
            let table = match context.action {
                AuthAction::Insert { table_name }
                | AuthAction::Update { table_name, .. }
                | AuthAction::Delete { table_name } => table_name,
                _ => return Authorization::Allow,
            };
            if context.database_name == Some("main") && !table.starts_with("sqlite_") {
                let mut written = hooked.lock().unwrap_or_else(PoisonError::into_inner);
                if written.owned && !written.tables.contains(table) {
                    written.tables.insert(table.to_owned());
                }
            }
            Authorization::Allow
        }));
        Ok(Self { written })
    }

    /// Who the next update is written down as: `Some` mod, or `None` for an update nobody
    /// needs told apart (the managed mods).
    pub(crate) fn set_owner(&self, conn: &Connection, owner: Option<&str>) -> Result<(), String> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        written.owned = owner.is_some();
        written.tables.clear();
        drop(written);
        // A statement compiled before, and kept, would run without being compiled again - so
        // without the authorizer seeing what it writes.
        conn.flush_prepared_statement_cache();
        set_owner(conn, owner)
    }

    /// Before a statement of a mod's runs: triggers on each table it writes to that has none.
    pub(crate) fn before_step(&self, conn: &Connection) -> Result<(), String> {
        let tables = {
            let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
            if written.tables.is_empty() {
                return Ok(());
            }
            std::mem::take(&mut written.tables)
        };
        watch_tables(conn, &tables)
    }
}

/// The bookkeeping tables, once per merge that watches anything.
fn prepare(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(&format!(
        "CREATE TEMP TABLE {OWNER_TABLE} (owner TEXT NOT NULL);
         CREATE TEMP TABLE {CHANGES_TABLE} (
             seq INTEGER PRIMARY KEY, tbl TEXT NOT NULL, rid INTEGER NOT NULL,
             col TEXT NOT NULL, owner TEXT NOT NULL);
         CREATE INDEX temp.civ5vp_watch_rows ON {CHANGES_TABLE} (tbl, rid);"
    ))
    .map_err(|error| format!("prepare the value watch: {error}"))
}

fn set_owner(conn: &Connection, owner: Option<&str>) -> Result<(), String> {
    conn.execute(&format!("DELETE FROM temp.{OWNER_TABLE}"), [])
        .map_err(|error| format!("clear the watch owner: {error}"))?;
    let Some(owner) = owner else {
        return Ok(());
    };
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

/// Triggers on each of `tables` of `main` that has none yet. A table without a rowid has no
/// stable row to name and is left unwatched.
fn watch_tables(conn: &Connection, tables: &BTreeSet<String>) -> Result<(), String> {
    let mut unwatched: Vec<(String, String)> = Vec::new();
    for table in tables {
        let found: Option<(String, String)> = conn
            .prepare_cached(&format!(
                "SELECT name, COALESCE(sql, '') FROM main.sqlite_master
                 WHERE type = 'table' AND name = ?1
                   AND '{TRIGGER_PREFIX}' || name NOT IN
                       (SELECT name FROM temp.sqlite_master WHERE type = 'trigger')"
            ))
            .and_then(|mut statement| statement.query_row([table], |row| Ok((row.get(0)?, row.get(1)?))))
            .map(Some)
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                error => Err(error),
            })
            .map_err(|error| error.to_string())?;
        unwatched.extend(found);
    }
    if unwatched.is_empty() {
        return Ok(());
    }
    let mut batch = String::from("SAVEPOINT civ5vp_watch;\n");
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
        // A row moving to a rowid finds there only what was written down of rows removed
        // before - the DLL's renumbering closes the gaps they left - and that is let go first.
        // Not during a watched update, which may already have written the move down there.
        let table_literal = literal(&table);
        batch.push_str(&format!(
            "CREATE TEMP TRIGGER {changed} AFTER UPDATE ON main.{quoted}
             WHEN EXISTS (SELECT 1 FROM {OWNER_TABLE})
             BEGIN
             {body}
             END;
             CREATE TEMP TRIGGER {added} AFTER INSERT ON main.{quoted}
             WHEN EXISTS (SELECT 1 FROM {OWNER_TABLE})
             BEGIN
             INSERT INTO {CHANGES_TABLE} (tbl, rid, col, owner)
             SELECT {table_literal}, NEW.rowid, '', owner FROM {OWNER_TABLE};
             END;
             CREATE TEMP TRIGGER {removed} AFTER DELETE ON main.{quoted}
             BEGIN
             INSERT INTO {CHANGES_TABLE} (tbl, rid, col, owner)
             VALUES ({table_literal}, OLD.rowid, '', '');
             END;
             CREATE TEMP TRIGGER {moved} AFTER UPDATE ON main.{quoted}
             WHEN OLD.rowid IS NOT NEW.rowid
             BEGIN
             DELETE FROM {CHANGES_TABLE} WHERE tbl = {table_literal} AND rid = NEW.rowid
                 AND NOT EXISTS (SELECT 1 FROM {OWNER_TABLE});
             UPDATE {CHANGES_TABLE} SET rid = NEW.rowid
             WHERE tbl = {table_literal} AND rid = OLD.rowid;
             END;",
            changed = quote(&format!("{TRIGGER_PREFIX}{table}")),
            added = quote(&format!("{ADDED_PREFIX}{table}")),
            removed = quote(&format!("{REMOVED_PREFIX}{table}")),
            moved = quote(&format!("{MOVED_PREFIX}{table}")),
            quoted = quote(&table),
        ));
    }
    batch.push_str("RELEASE civ5vp_watch;");
    conn.execute_batch(&batch).map_err(|error| {
        let _ = conn.execute_batch("ROLLBACK TO civ5vp_watch; RELEASE civ5vp_watch;");
        format!("watch the tables: {error}")
    })
}

/// Every value a later mod changed after an earlier, different one had: one entry per earlier
/// mod and value, the value as the last mod left it. In the order the values were first
/// changed.
pub(crate) fn overwritten(conn: &Connection) -> Result<Vec<OverwrittenValue>, String> {
    let changes: Vec<(String, i64, String, String)> = {
        let mut statement = conn
            .prepare(&format!(
                "SELECT tbl, rid, col, owner FROM temp.{CHANGES_TABLE} WHERE col <> '' ORDER BY seq"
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

/// For each line of the Database Validation, the watched mods that wrote what it is about, in
/// the order their rows are: whoever last added the row or set its value. Empty for a line
/// about rows only the unwatched updates or the base wrote, and for a line about no rows.
pub(crate) fn written_by(conn: &Connection, lines: &[String]) -> Result<Vec<Vec<String>>, String> {
    let mut found = Vec::with_capacity(lines.len());
    for line in lines {
        let mut owners: Vec<String> = Vec::new();
        if let Some((table, column, value)) = crate::validate::subject(line) {
            // A table without a rowid has no rows written down: nobody's, then.
            let rows: Vec<i64> = conn
                .prepare(&format!(
                    "SELECT rowid FROM main.{} WHERE CAST({} AS TEXT) = ?1",
                    quote(&table),
                    quote(&column)
                ))
                .and_then(|mut statement| {
                    statement
                        .query_map([&value], |row| row.get(0))
                        .and_then(Iterator::collect)
                })
                .unwrap_or_default();
            for row in rows {
                let owner: Option<String> = conn
                    .query_row(
                        &format!(
                            "SELECT owner FROM temp.{CHANGES_TABLE}
                             WHERE tbl = ?1 AND rid = ?2 AND (col = ?3 OR col = '')
                             ORDER BY seq DESC LIMIT 1"
                        ),
                        rusqlite::params![table, row, column],
                        |found| found.get(0),
                    )
                    .map(Some)
                    .or_else(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => Ok(None),
                        error => Err(format!("who wrote {table} row {row}: {error}")),
                    })?;
                if let Some(owner) = owner.filter(|owner| !owner.is_empty())
                    && !owners.contains(&owner)
                {
                    owners.push(owner);
                }
            }
        }
        found.push(owners);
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
