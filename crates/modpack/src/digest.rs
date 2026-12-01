//! A digest of every table of a database, for telling whether two files hold the same data
//! (the game's cache, one start against the start before).

use std::path::Path;

use civ5vp_core::BoundaryError;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};

/// The entry for what the schema holds besides tables.
const REST_OF_THE_SCHEMA: &str = "(indexes, triggers and views)";

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One row as bytes that only an equal row gives: each value its kind, then its length where
/// it has one, then itself.
fn row_bytes(row: &rusqlite::Row<'_>, columns: usize) -> Result<Vec<u8>, rusqlite::Error> {
    let mut bytes = Vec::new();
    for index in 0..columns {
        match row.get_ref(index)? {
            ValueRef::Null => bytes.push(0),
            ValueRef::Integer(value) => {
                bytes.push(1);
                bytes.extend(value.to_le_bytes());
            }
            ValueRef::Real(value) => {
                bytes.push(2);
                bytes.extend(value.to_bits().to_le_bytes());
            }
            ValueRef::Text(text) => {
                bytes.push(3);
                bytes.extend((text.len() as u64).to_le_bytes());
                bytes.extend(text);
            }
            ValueRef::Blob(blob) => {
                bytes.push(4);
                bytes.extend((blob.len() as u64).to_le_bytes());
                bytes.extend(blob);
            }
        }
    }
    Ok(bytes)
}

fn read(database: &Path) -> Result<Vec<(String, String)>, rusqlite::Error> {
    let conn = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let schema: Vec<(String, String, String)> = conn
        .prepare("SELECT type, name, COALESCE(sql, '') FROM sqlite_master ORDER BY type, name")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;

    let mut digests = Vec::new();
    let mut rest = Sha256::new();
    for (kind, name, sql) in &schema {
        if kind != "table" {
            rest.update(kind.as_bytes());
            rest.update([0]);
            rest.update(name.as_bytes());
            rest.update([0]);
            rest.update(sql.as_bytes());
            rest.update([0]);
            continue;
        }
        let mut statement =
            conn.prepare(&format!("SELECT * FROM \"{}\"", name.replace('"', "\"\"")))?;
        let columns = statement.column_count();
        let mut rows = Vec::new();
        let mut cursor = statement.query([])?;
        while let Some(row) = cursor.next()? {
            rows.push(row_bytes(row, columns)?);
        }
        // In an order of their own values: how the file happens to hold them says nothing.
        rows.sort_unstable();
        let mut table = Sha256::new();
        table.update(sql.as_bytes());
        table.update([0]);
        for row in &rows {
            table.update((row.len() as u64).to_le_bytes());
            table.update(row);
        }
        // Sixteen digits tell two tables apart and keep the note of a start small.
        digests.push((name.clone(), hex(&table.finalize()[..8])));
    }
    digests.push((REST_OF_THE_SCHEMA.to_owned(), hex(&rest.finalize()[..8])));
    digests.sort();
    Ok(digests)
}

pub(crate) fn table_digests(database: &Path) -> Result<Vec<(String, String)>, BoundaryError> {
    read(database).map_err(|error| {
        BoundaryError::new(
            "The database could not be read.",
            format!("{}: {error}", database.display()),
        )
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn database(dir: &Path, name: &str, statements: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        Connection::open(&path)
            .unwrap()
            .execute_batch(statements)
            .unwrap();
        path
    }

    /// The same rows put in another order, in a file laid out differently, are the same
    /// data; one value changed is one table named.
    #[test]
    fn the_digests_follow_the_data_and_not_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let schema = "CREATE TABLE Units (ID INTEGER PRIMARY KEY, Type TEXT, Cost INTEGER); \
                      CREATE TABLE Buildings (ID INTEGER PRIMARY KEY, Type TEXT);";
        let one = database(
            dir.path(),
            "one.db",
            &format!(
                "{schema} INSERT INTO Units VALUES (0, 'UNIT_WARRIOR', 40); \
                 INSERT INTO Units VALUES (1, 'UNIT_SCOUT', 25); \
                 INSERT INTO Buildings VALUES (0, 'BUILDING_PALACE');"
            ),
        );
        let reordered = database(
            dir.path(),
            "reordered.db",
            &format!(
                "PRAGMA page_size = 8192; {schema} \
                 INSERT INTO Buildings VALUES (0, 'BUILDING_PALACE'); \
                 INSERT INTO Units VALUES (1, 'UNIT_SCOUT', 25); \
                 INSERT INTO Units VALUES (0, 'UNIT_WARRIOR', 40);"
            ),
        );
        let changed = database(
            dir.path(),
            "changed.db",
            &format!(
                "{schema} INSERT INTO Units VALUES (0, 'UNIT_WARRIOR', 41); \
                 INSERT INTO Units VALUES (1, 'UNIT_SCOUT', 25); \
                 INSERT INTO Buildings VALUES (0, 'BUILDING_PALACE');"
            ),
        );
        assert_ne!(std::fs::read(&one).unwrap(), std::fs::read(&reordered).unwrap());

        let digests = table_digests(&one).unwrap();
        assert_eq!(
            digests.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
            [REST_OF_THE_SCHEMA, "Buildings", "Units"]
        );
        assert_eq!(table_digests(&reordered).unwrap(), digests);
        let differing: Vec<String> = table_digests(&changed)
            .unwrap()
            .into_iter()
            .zip(&digests)
            .filter(|(now, before)| now != *before)
            .map(|(now, _)| now.0)
            .collect();
        assert_eq!(differing, ["Units"]);
    }

    #[test]
    fn a_file_that_is_no_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.db");
        std::fs::write(&path, "not a database, and long enough to be read as a page of one")
            .unwrap();
        assert!(table_digests(&path).is_err());
    }
}
