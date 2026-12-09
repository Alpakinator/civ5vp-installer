//! The game's own database check, `ValidateGameDatabase`, run on the merge.
//!
//! With `ValidateGameDatabase = 1` in `config.ini` the game checks its database after loading
//! the mods and logs what is wrong:
//!
//! ```text
//! Invalid Reference on Buildings.Description - "TXT_KEY_BUILDING_MASTER_SHIPWRIGHT" does not exist in Language_en_US
//! Failed Validation.
//! ```
//!
//! It is the Community Patch's own code (`CvDllDatabaseUtility::ValidateGameDatabase`), and
//! the game ignores its verdict: a broken reference only shows up later, as a raw `TXT_KEY_`
//! on screen. Nothing else catches one before a player sees it - the merge itself runs with
//! foreign keys off, as the game does - so the installer runs the same three checks:
//!
//! - **Foreign keys** (`Database::Connection::ValidateFKConstraints`, in the game's
//!   `CvGameDatabase` DLL, whose queries are its strings): every table of `main`, every
//!   `pragma foreign_key_list`, and every row whose value is not NULL and not among the
//!   parent's. Empty strings count, and the localization database is attached, so a
//!   `REFERENCES Language_en_US` clause is checked against the merged text.
//! - **Tag format**: every tag of every table `Languages` lists is at most 128 bytes, starts
//!   with `TXT_KEY_`, and holds only `A-Z`, `0-9` and `_`.
//! - **Unit 2D scripts**: every unit has a `UnitGameplay2DScripts` row.
//!
//! Each problem is one line, in the game's words, standing alone: a tag line names its table
//! (the game says it on a line before), a missing 2D script the table it is missing from. The game's vanilla data already fails
//! (nine `ArtDefine_Landmarks.LayoutHandler` references, one barbarian unit without a 2D
//! script), so [`added`] keeps only what the mods brought.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use rusqlite::types::ValueRef;

/// Every problem the game's validation would log for this database, in the order it would
/// log them. `gameplay` must have the localization database attached.
pub(crate) fn problems(gameplay: &Connection) -> Result<Vec<String>, String> {
    let mut found = foreign_key_problems(gameplay)?;
    found.extend(tag_problems(gameplay)?);
    found.extend(unit_script_problems(gameplay)?);
    Ok(found)
}

/// `after`'s lines that `before` does not account for, in `after`'s order. Counted, not
/// merely matched: a mod adding a second copy of a broken row adds a problem.
pub(crate) fn added(before: &[String], after: Vec<String>) -> Vec<String> {
    let mut unmatched: Vec<&String> = before.iter().collect();
    after
        .into_iter()
        .filter(
            |line| match unmatched.iter().position(|seen| *seen == line) {
                Some(index) => {
                    unmatched.swap_remove(index);
                    false
                }
                None => true,
            },
        )
        .collect()
}

fn foreign_key_problems(conn: &Connection) -> Result<Vec<String>, String> {
    let mut parents = Parents::default();
    let mut found = Vec::new();
    for table in strings(conn, "select name from sqlite_master where type = 'table'")? {
        for (parent, from, to) in foreign_keys(conn, &table)? {
            let known = parents.known(conn, &table, &parent, &from, &to);
            found.extend(match known {
                Some(lines) => lines,
                None => key_problems(conn, &table, &parent, &from, &to),
            });
        }
    }
    Ok(found)
}

/// The lines of one foreign key, by the game's own query: `table.from` referring to
/// `parent.to`.
fn key_problems(conn: &Connection, table: &str, parent: &str, from: &str, to: &str) -> Vec<String> {
    // The game's query, character for character: the child column unquoted in the WHERE
    // clause, quoted in the selects.
    let query = format!(
        "select \"{from}\" from {table} where {from} not null and {from} not in \
         (select \"{to}\" from {parent});"
    );
    match values(conn, &query) {
        Ok(invalid) => invalid
            .into_iter()
            .map(|value| invalid_reference(table, from, &value, parent))
            .collect(),
        Err(_) => vec![format!("Failure to check references for foreign key {parent}({to}).")],
    }
}

fn invalid_reference(table: &str, from: &str, value: &str, parent: &str) -> String {
    format!("Invalid Reference on {table}.{from} - \"{value}\" does not exist in {parent}")
}

/// The game's query gathers its parent's keys anew for every key that names them, and over a
/// hundred keys name the text through the `Language_en_US` view - 85 ms each, most of the
/// check. Where its `NOT IN` is plainly text against text, it is the same as looking each
/// value up among the parent's keys gathered once, which is done here.
#[derive(Default)]
struct Parents {
    /// Each parent's keys, `None` where they are not all text.
    keys: BTreeMap<(String, String), Option<Keys>>,
    /// The declared types of each table's or view's columns, `None` where a collation may
    /// take part in the comparison.
    columns: BTreeMap<String, Option<BTreeMap<String, String>>>,
}

struct Keys {
    text: BTreeSet<Vec<u8>>,
    /// A NULL among them: `NOT IN` is then never true, and no value is reported.
    null: bool,
}

/// SQLite's TEXT affinity, by the rules of its declared type.
fn text_affinity(declared: &str) -> bool {
    let declared = declared.to_ascii_uppercase();
    !declared.contains("INT") && ["CHAR", "CLOB", "TEXT"].iter().any(|word| declared.contains(word))
}

impl Parents {
    /// The lines of a key the way [`key_problems`] finds them, where that is certain to be
    /// the same; `None` where only the game's query will do.
    fn known(&mut self, conn: &Connection, table: &str, parent: &str, from: &str, to: &str) -> Option<Vec<String>> {
        let child_type = self.column_type(conn, table, from)?;
        let parent_type = self.column_type(conn, parent, to)?;
        if !text_affinity(&child_type) || !text_affinity(&parent_type) {
            return None;
        }
        let keys = self
            .keys
            .entry((parent.to_owned(), to.to_owned()))
            .or_insert_with(|| gather(conn, parent, to))
            .as_ref()?;
        // The rows as the game's query reads them, before its NOT IN.
        let query = format!("select \"{from}\" from {table} where {from} not null;");
        let mut statement = conn.prepare(&query).ok()?;
        let mut rows = statement.query([]).ok()?;
        let mut found = Vec::new();
        while let Some(row) = rows.next().ok()? {
            let ValueRef::Text(value) = row.get_ref(0).ok()? else {
                return None;
            };
            if !keys.null && !keys.text.contains(value) {
                found.push(invalid_reference(table, from, &String::from_utf8_lossy(value), parent));
            }
        }
        Some(found)
    }

    fn column_type(&mut self, conn: &Connection, table: &str, column: &str) -> Option<String> {
        self.columns
            .entry(table.to_owned())
            .or_insert_with(|| declared_types(conn, table))
            .as_ref()?
            .get(column)
            .cloned()
    }
}

/// The declared types of `table`'s columns - a table or view, wherever the name resolves -
/// or `None` where a collation could be part of comparing them: the object names one, or is
/// a view in a database where anything does.
fn declared_types(conn: &Connection, table: &str) -> Option<BTreeMap<String, String>> {
    let mut found = None;
    for schema in ["temp", "main", "localization"] {
        let object: Option<(String, String)> = conn
            .query_row(
                &format!("SELECT type, COALESCE(sql, '') FROM {schema}.sqlite_master WHERE name = ?1 COLLATE NOCASE"),
                [table],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok();
        if let Some((kind, sql)) = object {
            found = Some((schema, kind, sql));
            break;
        }
    }
    let (schema, kind, sql) = found?;
    if kind != "table" && kind != "view" {
        return None;
    }
    let collated = |text: &str| text.to_ascii_uppercase().contains("COLLATE");
    if collated(&sql) {
        return None;
    }
    if kind == "view" {
        let any: i64 = conn
            .query_row(
                &format!("SELECT count(*) FROM {schema}.sqlite_master WHERE upper(sql) LIKE '%COLLATE%'"),
                [],
                |row| row.get(0),
            )
            .ok()?;
        if any > 0 {
            return None;
        }
    }
    let mut statement = conn.prepare(&format!("PRAGMA {schema}.table_info(\"{table}\")")).ok()?;
    let columns = statement
        .query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?.unwrap_or_default())))
        .ok()?
        .collect::<Result<BTreeMap<_, _>, _>>()
        .ok()?;
    Some(columns)
}

/// The parent's keys, as the game's subquery reads them; `None` if any is not text or NULL.
fn gather(conn: &Connection, parent: &str, to: &str) -> Option<Keys> {
    let mut statement = conn.prepare(&format!("select \"{to}\" from {parent}")).ok()?;
    let mut rows = statement.query([]).ok()?;
    let mut keys = Keys { text: BTreeSet::new(), null: false };
    while let Some(row) = rows.next().ok()? {
        match row.get_ref(0).ok()? {
            ValueRef::Text(value) => {
                keys.text.insert(value.to_vec());
            }
            ValueRef::Null => keys.null = true,
            _ => return None,
        }
    }
    Some(keys)
}

/// `(parent table, child column, parent column)` of each of `table`'s foreign keys.
fn foreign_keys(conn: &Connection, table: &str) -> Result<Vec<(String, String, String)>, String> {
    let failure = |error: rusqlite::Error| format!("foreign keys of {table}: {error}");
    let mut statement = conn
        .prepare(&format!("pragma foreign_key_list({table});"))
        .map_err(failure)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                // A REFERENCES clause without a column names none. The game formats the
                // NULL into its query as "(null)"; no table of the game's has one.
                row.get::<_, Option<String>>(4)?
                    .unwrap_or_else(|| "(null)".to_owned()),
            ))
        })
        .map_err(failure)?;
    rows.collect::<Result<_, _>>().map_err(failure)
}

fn tag_problems(conn: &Connection) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let languages = rows_of_two(conn, "select TagColumnName, TableName from Languages")?;
    for (column, table) in languages {
        let query = format!("SELECT DISTINCT {column} from {table}");
        // The game skips a table it cannot read, saying nothing.
        let Ok(tags) = values(conn, &query) else {
            continue;
        };
        for tag in tags {
            if tag.len() > 128 {
                found.push(format!(
                    "In table {table}: Tag ({tag}) has size greater than 127 characters."
                ));
                continue;
            }
            if !tag.starts_with("TXT_KEY_") {
                found.push(format!(
                    "In table {table}: Tag ({tag}) does not start with 'TXT_KEY_'"
                ));
            }
            // The game reports each offending byte; a character is clearer and the same
            // for ASCII, which is what tags are written in.
            for ch in tag.chars() {
                if !(ch == '_' || ch.is_ascii_uppercase() || ch.is_ascii_digit()) {
                    found.push(format!(
                        "In table {table}: Tag ({tag}) contains invalid character ({ch})"
                    ));
                }
            }
        }
    }
    Ok(found)
}

fn unit_script_problems(conn: &Connection) -> Result<Vec<String>, String> {
    // The game logs nothing when the query fails (a database without the tables).
    let missing = values(
        conn,
        "Select Type from Units where not exists \
         (select 1 from UnitGameplay2DScripts where UnitType = Units.Type limit 1)",
    )
    .unwrap_or_default();
    Ok(missing
        .into_iter()
        .map(|unit| format!("Missing Entry for {unit} in UnitGameplay2DScripts"))
        .collect())
}

/// The rows a problem line is about, as `(table, column, value)`: the rows of `table` whose
/// `column` holds `value` are the ones that make the line. `None` for a tag line, which is
/// about the text database.
pub(crate) fn subject(line: &str) -> Option<(String, String, String)> {
    if let Some(rest) = line.strip_prefix("Invalid Reference on ") {
        let (place, rest) = rest.split_once(" - \"")?;
        let (table, column) = place.split_once('.')?;
        let (value, _) = rest.rsplit_once("\" does not exist in ")?;
        return Some((table.to_owned(), column.to_owned(), value.to_owned()));
    }
    let unit = line
        .strip_prefix("Missing Entry for ")?
        .strip_suffix(" in UnitGameplay2DScripts")?;
    Some(("Units".to_owned(), "Type".to_owned(), unit.to_owned()))
}

/// The first column of every row, as the game's `GetText` would render it. NULLs are
/// dropped: the game would crash on one, and its queries exclude them where they can occur.
fn values(conn: &Connection, query: &str) -> Result<Vec<String>, rusqlite::Error> {
    let mut statement = conn.prepare(query)?;
    let rows = statement.query_map([], |row| {
        Ok(match row.get_ref(0)? {
            rusqlite::types::ValueRef::Null => None,
            rusqlite::types::ValueRef::Integer(value) => Some(value.to_string()),
            rusqlite::types::ValueRef::Real(value) => Some(value.to_string()),
            rusqlite::types::ValueRef::Text(bytes) | rusqlite::types::ValueRef::Blob(bytes) => {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
        })
    })?;
    let mut found = Vec::new();
    for row in rows {
        found.extend(row?);
    }
    Ok(found)
}

fn strings(conn: &Connection, query: &str) -> Result<Vec<String>, String> {
    values(conn, query).map_err(|error| format!("{query}: {error}"))
}

/// Pairs of text; a missing `Languages` table (not a game database) gives none.
fn rows_of_two(conn: &Connection, query: &str) -> Result<Vec<(String, String)>, String> {
    let Ok(mut statement) = conn.prepare(query) else {
        return Ok(Vec::new());
    };
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| format!("{query}: {error}"))?;
    rows.collect::<Result<_, _>>()
        .map_err(|error| format!("{query}: {error}"))
}
