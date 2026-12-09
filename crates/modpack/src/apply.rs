//! Applying one mod update file to the working databases.
//!
//! `.sql` files run as plain SQLite batches against the gameplay database - VP's SQL is
//! written for the game's own SQLite and nothing else. `.xml` files are the game's GameData
//! format: a `<GameData>` root whose children either declare a table (`<Table name="…">`)
//! or carry operations for one (`<Row>`, `<InsertOrAbort>`, `<Replace>`, `<InsertOrIgnore>`,
//! `<Update>`, `<Delete>`), or are a `<DeleteMissingReferences table="…" column="…"/>`
//! cleanup.
//! `Language_*` tables live in the localization database and every other table
//! in the gameplay database - routed per top-level element, exactly as the game routes them.
//!
//! Values and column defaults follow the game's XML loader; `convert` and `default_literal`
//! say how, and were checked against it case by case. Strictness does not quite: the game fails
//! a file on any constraint error and takes none of it. A `<Row>` colliding with an existing
//! primary key or unique value is logged and skipped here: a base can hold rows the game drops
//! before mods activate, and a mod can add them back (Vox Populi's EMP_Maps.xml does, over the
//! Explorer's Map Pack it blocks - whose rows [`withdraw`] now takes out first, ADR-0039). An `<Update>` or `<Delete>` matching zero rows is silently fine. Anything else,
//! such as a missing table, a malformed file, an unknown construct or NULL in a required
//! column, is a mod bug and aborts the merge before anything is dumped.

use std::fs;
use std::path::Path;

use civ5vp_core::{BoundaryError, ProgressReporter, Stage};

/// Where the merge's lines go, under the stage its Core asked for: a Modpack build's, or a
/// Mods Deployment's data check.
pub(crate) struct Reporter<'a> {
    pub(crate) progress: &'a ProgressReporter,
    pub(crate) stage: Stage,
}

impl Reporter<'_> {
    fn report(&self, message: impl Into<String>) {
        self.progress.report(self.stage, message);
    }
}
use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};

use crate::gamedata::{self, Element};
use crate::watch::Watch;

/// Apply one update file, routing per its content, reporting one progress line per file.
///
/// `watch`, for a mod's update: told of each statement before it runs.
pub(crate) fn apply_update(
    path: &Path,
    owner: Option<&str>,
    gameplay: &mut Connection,
    text: &mut Connection,
    progress: &Reporter<'_>,
    watch: Option<&Watch>,
) -> Result<(), BoundaryError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());

    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);

    match extension.as_deref() {
        Some("sql") => {
            progress.report(format!("Applying {name}."));
            let sql = fs::read_to_string(path)
                .map_err(|error| file_error(path, &name, owner, format!("read: {error}")))?;
            crate::alter::execute(gameplay, &sql, watch)
                .map_err(|error| file_error(path, &name, owner, error.to_string()))
        }
        Some("xml") => {
            progress.report(format!("Applying {name}."));
            let bytes =
                fs::read(path).map_err(|error| file_error(path, &name, owner, format!("read: {error}")))?;
            let document = gamedata::parse(&bytes).map_err(|detail| file_error(path, &name, owner, detail))?;

            // One transaction per database per file: the merge either takes the whole file
            // or fails it, and a hundred thousand single-row autocommits would crawl.
            let gameplay_tx = gameplay
                .transaction()
                .map_err(|error| file_error(path, &name, owner, error.to_string()))?;
            let text_tx = text
                .transaction()
                .map_err(|error| file_error(path, &name, owner, error.to_string()))?;
            apply_gamedata(&document, &gameplay_tx, &text_tx, &name, progress, watch)
                .map_err(|detail| file_error(path, &name, owner, detail))?;
            gameplay_tx
                .commit()
                .and_then(|()| text_tx.commit())
                .map_err(|error| file_error(path, &name, owner, error.to_string()))
        }
        _ => {
            // Not a database update at all - .lua, .dds and friends are the Core's problem.
            progress.report(format!("{name} is not a database update, so it is skipped."));
            Ok(())
        }
    }
}

/// What a player can do when `file_name` fails: for one of their mods, take it out or get its
/// newer version; for a file of what the launcher installs (`owner` none), nothing about mods
/// helps - the copy of the game's data the pack is built on can, so the steps that take a new
/// copy come with it (owner, 2026-12-02, after Vox Populi 5.5's own WorkerPlanner.sql failed
/// for a player and the message sent them looking for a mod).
fn file_error(path: &Path, file_name: &str, owner: Option<&str>, detail: String) -> BoundaryError {
    let reason = plain_reason(&detail);
    match owner {
        Some(owner) => BoundaryError::new(
            format!(
                "The modpack could not be built. {file_name} in the mod \"{owner}\" \
                 failed{reason}. Remove or update that mod, then try again."
            ),
            detail,
        ),
        None => BoundaryError::new(
            format!(
                "The modpack could not be built. {file_name} in {} failed{reason}. That file is \
                 not from a mod you ticked. Hover here to see how to fix it.",
                installed_part(path)
            ),
            detail,
        )
        .with_help(FRESH_BASE_STEPS),
    }
}

/// The steps that take a new copy of the game's data for the pack to be built on.
pub const FRESH_BASE_STEPS: &str = "The modpack is built on a copy of the game data that the \
    launcher took from the game once. If that copy already holds part of Vox Populi or another \
    mod, Vox Populi fails on it. To take a new copy:\n\
    1. Press 'Clear stored data' under 'More options', 'Storage'. The game is not touched.\n\
    2. Start Civilization V once without mods or modpacks, wait for the main menu, and quit. \
    To take out a modpack the launcher built, press 'Uninstall' under 'More options'.\n\
    3. Press 'Build the modpack' again.";

/// What SQLite's complaint means, in a player's words, after a colon; nothing for the rest.
fn plain_reason(detail: &str) -> &'static str {
    if detail.contains("UNIQUE constraint failed") {
        ": it adds rows that are already there"
    } else if detail.contains("no such table") {
        ": a table it needs is not there"
    } else if detail.contains("no such column") {
        ": a column it needs is not there"
    } else {
        ""
    }
}

/// The installed mod `path` is in, by its folder - "(1) Community Patch" - or what the
/// launcher installs, when no folder says.
fn installed_part(path: &Path) -> String {
    path.components()
        .filter_map(|part| part.as_os_str().to_str())
        .find(|part| {
            part.starts_with('(')
                && part[1..].chars().next().is_some_and(|c| c.is_ascii_digit())
                && part.contains(") ")
        })
        .map_or_else(
            || "what the launcher installs".to_owned(),
            |folder| format!("\"{folder}\""),
        )
}

fn apply_gamedata(
    document: &Element,
    gameplay: &Connection,
    text: &Connection,
    file_name: &str,
    progress: &Reporter<'_>,
    watch: Option<&Watch>,
) -> Result<(), String> {
    if document.name != "GameData" {
        return Err(format!(
            "the root element is <{}>; a database update must be <GameData>",
            document.name
        ));
    }

    let route = |table: &str| {
        if table.starts_with("Language_") {
            text
        } else {
            gameplay
        }
    };

    for child in &document.children {
        match child.name.as_str() {
            "Table" => {
                let table = child
                    .attribute("name")
                    .ok_or_else(|| "<Table> without a name attribute".to_string())?;
                valid_name(table)?;
                create_table(route(table), table, child)?;
            }
            "DeleteMissingReferences" => {
                let table = child.attribute("table").ok_or_else(|| {
                    "<DeleteMissingReferences> without a table attribute".to_string()
                })?;
                let column = child.attribute("column").ok_or_else(|| {
                    "<DeleteMissingReferences> without a column attribute".to_string()
                })?;
                valid_name(table)?;
                valid_name(column)?;
                delete_missing_references(route(table), table, column)?;
            }
            table => {
                valid_name(table)?;
                // Text for a language this game does not have - mods ship translations
                // for every language, the merged localization database only holds the
                // installed ones, and the game drops the rest on the floor. So does the
                // merge, out loud once per element.
                if table.starts_with("Language_") && !has_table(text, table)? {
                    progress.report(format!(
                        "The {table} text in {file_name} was skipped: the game does not have that \
                         language."
                    ));
                    continue;
                }
                // The text is not watched: only the gameplay database is.
                let watch = watch.filter(|_| !table.starts_with("Language_"));
                apply_operations(route(table), table, child, file_name, progress, watch)?;
            }
        }
    }
    Ok(())
}

/// `<DeleteMissingReferences table="…" column="…"/>`: every row that refers, through a
/// declared foreign key, to a `table.column` value no longer there is deleted - the
/// cleanup a mod runs after deleting civilizations or resources. The game's own
/// statements, read out of its `CvGameDatabase` DLL: `pragma foreign_key_list` over the
/// tables, then `DELETE FROM %s WHERE %s NOT IN (SELECT %s FROM %s)` per matching key. The
/// same statement keeps the same edge: a NULL reference is not "missing", so it stays.
fn delete_missing_references(conn: &Connection, table: &str, column: &str) -> Result<(), String> {
    if !has_table(conn, table)? {
        return Err(format!(
            "<DeleteMissingReferences> names {table}, which does not exist"
        ));
    }
    let context = |error: rusqlite::Error| format!("deleting references to {table}: {error}");
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()
        })
        .map_err(context)?;
    for referring in tables {
        let keys: Vec<(String, String, Option<String>)> = conn
            .prepare("SELECT \"table\", \"from\", \"to\" FROM pragma_foreign_key_list(?1)")
            .and_then(|mut statement| {
                statement
                    .query_map([&referring], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })?
                    .collect::<Result<_, _>>()
            })
            .map_err(context)?;
        for (target, from, to) in keys {
            let points_here = target.eq_ignore_ascii_case(table)
                && to.is_none_or(|to| to.eq_ignore_ascii_case(column));
            if !points_here {
                continue;
            }
            conn.execute(
                &format!(
                    "DELETE FROM {} WHERE {} NOT IN (SELECT \"{column}\" FROM \"{table}\")",
                    quoted(&referring),
                    quoted(&from)
                ),
                [],
            )
            .map_err(context)?;
        }
    }
    Ok(())
}

/// A name read back out of the schema, quoted for splicing into SQL. Unlike names from a
/// mod's XML these are not checked with [`valid_name`] - they already exist - so they are
/// escaped instead.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Does the database hold this table - or a view standing in for it, the way the merged
/// localization database exposes the active language?
fn has_table(conn: &Connection, table: &str) -> Result<bool, String> {
    let count: i64 = conn
        .prepare_cached(
            "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table', 'view') \
             AND name = ?1 COLLATE NOCASE",
        )
        .and_then(|mut statement| statement.query_row([table], |row| row.get(0)))
        .map_err(|error| format!("looking for {table}: {error}"))?;
    Ok(count > 0)
}

/// Table and column names get spliced into SQL (they cannot be bound), so only the character
/// set the game's own tables use is allowed through.
fn valid_name(name: &str) -> Result<(), String> {
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if plain {
        Ok(())
    } else {
        Err(format!("invalid table or column name {name:?}"))
    }
}

/// `CREATE TABLE IF NOT EXISTS` from a `<Table name="…">` declaration.
fn create_table(conn: &Connection, table: &str, declaration: &Element) -> Result<(), String> {
    struct Column {
        name: String,
        declared_type: String,
        primary_key: bool,
        autoincrement: bool,
    }

    let truthy =
        |value: Option<&str>| value.is_some_and(|value| value.eq_ignore_ascii_case("true"));

    let mut columns = Vec::new();
    let mut definitions = Vec::new();
    let mut references = Vec::new();
    for child in &declaration.children {
        if child.name != "Column" {
            return Err(format!(
                "unexpected <{}> inside <Table name=\"{table}\">",
                child.name
            ));
        }
        let name = child
            .attribute("name")
            .ok_or_else(|| format!("a column of table {table} has no name"))?;
        valid_name(name)?;
        let declared_type = child
            .attribute("type")
            .ok_or_else(|| format!("column {name} of table {table} has no type"))?;
        valid_type(declared_type)?;
        columns.push(Column {
            name: name.to_string(),
            declared_type: declared_type.to_string(),
            primary_key: truthy(child.attribute("primarykey")),
            autoincrement: truthy(child.attribute("autoincrement")),
        });
        let mut definition = format!("\"{name}\" {declared_type}");
        if truthy(child.attribute("unique")) {
            definition.push_str(" UNIQUE");
        }
        if truthy(child.attribute("notnull")) {
            definition.push_str(" NOT NULL");
        }
        if let Some(default) = child.attribute("default")
            && let Some(literal) = default_literal(default, declared_type)
        {
            definition.push_str(" DEFAULT ");
            definition.push_str(&literal);
        }
        definitions.push(definition);
        // The game's loader records a reference="OtherTable(Col)" as a foreign key clause
        // after the columns, spelt as written. Nothing enforces it on this path (foreign keys
        // are off, as in the game), but the database validation reads it, and the dump writes
        // it back into the pack. One not written as two plain names is left out: it could
        // only ever fail the check.
        if let Some((parent, parent_column)) =
            child.attribute("reference").and_then(parse_reference)
        {
            references.push(format!(
                "FOREIGN KEY (\"{name}\") REFERENCES \"{parent}\"(\"{parent_column}\")"
            ));
        }
    }

    let primary_keys: Vec<&Column> = columns.iter().filter(|column| column.primary_key).collect();
    // AUTOINCREMENT is only meaningful - and only legal - inline on a single INTEGER
    // primary key. A composite key becomes a trailing clause and loses it.
    let inline_autoincrement = match primary_keys.as_slice() {
        [only] => only.autoincrement && only.declared_type.eq_ignore_ascii_case("integer"),
        _ => false,
    };
    if inline_autoincrement {
        for (column, definition) in columns.iter().zip(definitions.iter_mut()) {
            if column.primary_key {
                let clause_at = format!("\"{}\" {}", column.name, column.declared_type).len();
                definition.insert_str(clause_at, " PRIMARY KEY AUTOINCREMENT");
            }
        }
    } else if !primary_keys.is_empty() {
        let names: Vec<String> = primary_keys
            .iter()
            .map(|column| format!("\"{}\"", column.name))
            .collect();
        definitions.push(format!("PRIMARY KEY ({})", names.join(", ")));
    }
    definitions.extend(references);

    conn.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS \"{table}\" ({})",
        definitions.join(", ")
    ))
    .map_err(|error| format!("creating table {table}: {error}"))
}

/// `Table(Column)` of a `reference` attribute, both plain names.
fn parse_reference(reference: &str) -> Option<(&str, &str)> {
    let (parent, rest) = reference.split_once('(')?;
    let parent_column = rest.strip_suffix(')')?;
    (valid_name(parent).is_ok() && valid_name(parent_column).is_ok())
        .then_some((parent, parent_column))
}

/// The declared type is spliced into the CREATE, so it gets the same guard as names - plus
/// `(`, `)` and space, for the `varchar(64)`-shaped types older mods carry.
fn valid_type(declared_type: &str) -> Result<(), String> {
    let plain = !declared_type.is_empty()
        && declared_type
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'(' | b')' | b' '));
    if plain {
        Ok(())
    } else {
        Err(format!("invalid column type {declared_type:?}"))
    }
}

/// The default a `default="…"` attribute gives a column, the way the game's XML loader reads
/// it: none if empty; on a column declared exactly `boolean`, 1 for true in any case and 0 for
/// anything else, `NULL` included; then `NULL` as the keyword, exactly so spelt, numbers bare,
/// and everything else single-quoted with `''` escaping.
fn default_literal(raw: &str, declared_type: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    if declared_type == "boolean" {
        let flag = if raw.eq_ignore_ascii_case("true") {
            "1"
        } else {
            "0"
        };
        return Some(flag.to_string());
    }
    if raw == "NULL" || raw.parse::<f64>().is_ok_and(f64::is_finite) {
        return Some(raw.to_string());
    }
    Some(format!("'{}'", raw.replace('\'', "''")))
}

fn apply_operations(
    conn: &Connection,
    table: &str,
    container: &Element,
    file_name: &str,
    progress: &Reporter<'_>,
    watch: Option<&Watch>,
) -> Result<(), String> {
    for operation in &container.children {
        match operation.name.as_str() {
            // `<InsertOrAbort>` is SQLite's plain insert under another name, and the game's own
            // data uses it (28 files of Brave New World's); a mod that copied rows from them
            // failed the whole build as an unknown operation (found 2026-12-05).
            "Row" | "InsertOrAbort" => insert(
                conn,
                table,
                operation,
                InsertKind::Plain,
                file_name,
                progress,
                watch,
            )?,
            "Replace" => insert(
                conn,
                table,
                operation,
                InsertKind::Replace,
                file_name,
                progress,
                watch,
            )?,
            "InsertOrIgnore" => insert(
                conn,
                table,
                operation,
                InsertKind::Ignore,
                file_name,
                progress,
                watch,
            )?,
            "Update" => update(conn, table, operation, watch)?,
            "Delete" => delete(conn, table, operation)?,
            "DeleteMissingReferences" => {
                return Err(format!(
                    "<DeleteMissingReferences> on table {table} is not supported by the Modpack merge"
                ));
            }
            other => {
                return Err(format!("unknown operation <{other}> on table {table}"));
            }
        }
    }
    Ok(())
}

/// Column/value pairs of one operation element: attributes first, then child elements.
/// `<Row Tag="X"><Cost>5</Cost></Row>` yields `[("Tag", "X"), ("Cost", "5")]`. The game trims
/// an element's text but keeps an attribute's as written.
fn pairs_of(element: &Element, table: &str) -> Result<Vec<(String, Value)>, String> {
    let mut pairs = Vec::new();
    for (column, value) in &element.attributes {
        valid_name(column)?;
        pairs.push((column.clone(), convert(value)));
    }
    for child in &element.children {
        if !child.children.is_empty() {
            return Err(format!(
                "<{}> inside <{}> of table {table} has nested elements",
                child.name, element.name
            ));
        }
        valid_name(&child.name)?;
        pairs.push((child.name.clone(), convert(child.text.trim_ascii())));
    }
    Ok(pairs)
}

/// A value the way the game's XML loader stores it, on a column of any type: empty or the word
/// `NULL`, exactly so spelt, is SQL NULL; true/false in any case is 1/0; everything else is
/// bound as the text it came as - SQLite's column affinity does the rest, as it does in-game.
fn convert(value: &str) -> Value {
    if value.is_empty() || value == "NULL" {
        return Value::Null;
    }
    if value.eq_ignore_ascii_case("true") {
        return Value::Integer(1);
    }
    if value.eq_ignore_ascii_case("false") {
        return Value::Integer(0);
    }
    Value::Text(value.to_string())
}

#[derive(Clone, Copy, PartialEq)]
enum InsertKind {
    Plain,
    Replace,
    Ignore,
}

fn insert(
    conn: &Connection,
    table: &str,
    operation: &Element,
    kind: InsertKind,
    file_name: &str,
    progress: &Reporter<'_>,
    watch: Option<&Watch>,
) -> Result<(), String> {
    let pairs = pairs_of(operation, table)?;
    let verb = match kind {
        InsertKind::Plain => "INSERT",
        InsertKind::Replace => "INSERT OR REPLACE",
        InsertKind::Ignore => "INSERT OR IGNORE",
    };
    let sql = if pairs.is_empty() {
        format!("{verb} INTO \"{table}\" DEFAULT VALUES")
    } else {
        let columns: Vec<String> = pairs
            .iter()
            .map(|(column, _)| format!("\"{column}\""))
            .collect();
        let placeholders: Vec<String> = (1..=pairs.len()).map(|n| format!("?{n}")).collect();
        format!(
            "{verb} INTO \"{table}\" ({}) VALUES ({})",
            columns.join(", "),
            placeholders.join(", ")
        )
    };
    // Cached: a file inserts thousands of rows of a few shapes, and compiling a statement on a
    // watched table compiles its triggers with it - a column's worth for every column.
    let mut statement = conn
        .prepare_cached(&sql)
        .map_err(|error| format!("inserting into {table}: {error}"))?;
    if let Some(watch) = watch {
        watch.before_step(conn)?;
    }
    let result = statement.execute(params_from_iter(pairs.iter().map(|(_, value)| value)));
    match result {
        Ok(_) => Ok(()),
        // The rows the base keeps from DLC the game drops first (see the module docs): log it,
        // skip it, keep the first one - the same rows an in-game activation ends up with.
        Err(error) if kind == InsertKind::Plain && is_duplicate(&error) => {
            progress.report(format!("A duplicate {table} row in {file_name} was skipped."));
            Ok(())
        }
        Err(error) => Err(format!("inserting into {table}: {error}")),
    }
}

/// Take out of the working databases the rows a blocked DLC's data file put in, as the game
/// drops the DLC before it activates the mods (ADR-0039): each row the file inserts is deleted
/// where every column the file gives matches. A DLC's data file only inserts; anything else in
/// one is said and left, as it cannot be undone from the file.
pub(crate) fn withdraw(
    path: &Path,
    gameplay: &Connection,
    text: &Connection,
    progress: &Reporter<'_>,
) -> Result<(), BoundaryError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let failed = |detail: String| {
        BoundaryError::new(
            format!(
                "A mod blocks a DLC, but its file {name} could not be left out. Verify the \
                 game files in Steam, then try again."
            ),
            format!("{}: {detail}", path.display()),
        )
    };
    progress.report(format!(
        "{name} is from a DLC that a mod blocks, so it is left out, as in the game."
    ));
    let bytes = fs::read(path).map_err(|error| failed(format!("read: {error}")))?;
    let document = gamedata::parse(&bytes).map_err(&failed)?;
    for child in &document.children {
        let table = child.name.as_str();
        if table == "Table" || table == "DeleteMissingReferences" {
            progress.report(format!("A <{table}> in {name} was left as it is."));
            continue;
        }
        valid_name(table).map_err(&failed)?;
        let conn = if table.starts_with("Language_") { text } else { gameplay };
        if !has_table(conn, table).map_err(&failed)? {
            continue;
        }
        for operation in &child.children {
            if !matches!(
                operation.name.as_str(),
                "Row" | "Replace" | "InsertOrIgnore" | "InsertOrAbort"
            ) {
                progress.report(format!(
                    "A <{}> on {table} in {name} was left as it is.",
                    operation.name
                ));
                continue;
            }
            let pairs = pairs_of(operation, table).map_err(&failed)?;
            if pairs.is_empty() {
                continue;
            }
            // `IS`, not `=`: a value the file leaves empty is NULL in the row, and matches.
            let tests: Vec<String> = pairs
                .iter()
                .enumerate()
                .map(|(index, (column, _))| format!("\"{column}\" IS ?{}", index + 1))
                .collect();
            let sql = format!("DELETE FROM \"{table}\" WHERE {}", tests.join(" AND "));
            conn.prepare_cached(&sql)
                .and_then(|mut statement| {
                    statement.execute(params_from_iter(pairs.iter().map(|(_, value)| value)))
                })
                .map_err(|error| failed(format!("deleting from {table}: {error}")))?;
        }
    }
    Ok(())
}

/// A primary-key or unique-constraint collision - the one insert failure that is tolerated.
fn is_duplicate(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(inner, _) if matches!(
            inner.extended_code,
            rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY | rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
        )
    )
}

fn update(conn: &Connection, table: &str, operation: &Element, watch: Option<&Watch>) -> Result<(), String> {
    let mut sets = Vec::new();
    let mut conditions = Vec::new();
    for child in &operation.children {
        match child.name.as_str() {
            "Set" => sets.extend(pairs_of(child, table)?),
            "Where" => conditions.extend(pairs_of(child, table)?),
            other => {
                return Err(format!(
                    "unexpected <{other}> inside <Update> of table {table}"
                ));
            }
        }
    }
    if sets.is_empty() {
        return Err(format!("<Update> on table {table} has no <Set>"));
    }

    let assignments: Vec<String> = sets
        .iter()
        .enumerate()
        .map(|(index, (column, _))| format!("\"{column}\" = ?{}", index + 1))
        .collect();
    let mut sql = format!("UPDATE \"{table}\" SET {}", assignments.join(", "));
    if !conditions.is_empty() {
        let tests: Vec<String> = conditions
            .iter()
            .enumerate()
            .map(|(index, (column, _))| format!("\"{column}\" = ?{}", sets.len() + index + 1))
            .collect();
        sql.push_str(" WHERE ");
        sql.push_str(&tests.join(" AND "));
    }

    let values = sets.iter().chain(conditions.iter()).map(|(_, value)| value);
    // Zero rows matched is fine - the game tolerates updates aimed at content that is not
    // installed. A missing table is not: execute fails and the merge stops.
    let mut statement = conn
        .prepare_cached(&sql)
        .map_err(|error| format!("updating {table}: {error}"))?;
    if let Some(watch) = watch {
        watch.before_step(conn)?;
    }
    statement
        .execute(params_from_iter(values))
        .map(|_| ())
        .map_err(|error| format!("updating {table}: {error}"))
}

fn delete(conn: &Connection, table: &str, operation: &Element) -> Result<(), String> {
    let conditions = pairs_of(operation, table)?;
    let sql = if conditions.is_empty() {
        format!("DELETE FROM \"{table}\"")
    } else {
        let tests: Vec<String> = conditions
            .iter()
            .enumerate()
            .map(|(index, (column, _))| format!("\"{column}\" = ?{}", index + 1))
            .collect();
        format!("DELETE FROM \"{table}\" WHERE {}", tests.join(" AND "))
    };
    conn.prepare_cached(&sql)
        .and_then(|mut statement| {
            statement.execute(params_from_iter(conditions.iter().map(|(_, value)| value)))
        })
        .map(|_| ())
    .map_err(|error| format!("deleting from {table}: {error}"))
}
