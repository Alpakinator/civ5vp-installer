//! Applying one mod update file to the working databases.
//!
//! `.sql` files run as plain SQLite batches against the gameplay connection (with the
//! localization database attached as schema `localization`). `.xml` files are the game's
//! GameData format: a root - `<GameData>`, or any other, which the game applies the same -
//! whose children either declare a table (`<Table name="…">`)
//! or carry operations for one (`<Row>`, `<InsertOrAbort>`, `<Replace>`, `<InsertOrIgnore>`,
//! `<Update>`, `<Delete>`), or are a `<DeleteMissingReferences table="…" column="…"/>`
//! cleanup. `Language_*` tables route to `localization`, everything else to `main`.
//!
//! A file that fails is applied as the game applies it, and the merge goes on with the next
//! (ADR-0046): an `.sql` keeps what ran before its failing statement, an `.xml` is taken back
//! whole. A file the merge cannot read as the game does stops the build instead.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use civ5vp_core::{BoundaryError, FailedUpdate, ProgressReporter, Stage};
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, params_from_iter};

use crate::gamedata::{self, Element};
use crate::watch::{WatchMark, Watcher};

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

/// Why applying a file stopped before its end.
enum Stop {
    /// One of its own statements failed, as it would in the game, which goes on with the next
    /// file.
    File(String),
    /// The work of the merge around the file failed. The game does nothing like it, so the
    /// build stops.
    Merge(String),
}

/// One step of a pre-split `.sql` update file.
pub(crate) enum SqlStep {
    /// Raw SQL batch to pass straight to SQLite.
    Raw(String),
    /// Consecutive plain `ALTER TABLE <T> ADD [COLUMN] <col_def>` statements eligible for
    /// single-reload schema batching.
    AlterAdds(Vec<AlterAdd>),
    /// Plain `ALTER TABLE <old> RENAME TO <new>` eligible for batched schema reload.
    AlterRename(AlterRename),
}

/// A parsed `ALTER TABLE <table> ADD [COLUMN] <col_def>` statement.
pub(crate) struct AlterAdd {
    table: String,
    col_name: String,
    col_def: String,
    raw_stmt: String,
}

/// A parsed `ALTER TABLE <old> RENAME TO <new>` statement.
pub(crate) struct AlterRename {
    old_name: String,
    new_name: String,
    raw_stmt: String,
}

/// An update file already read from disk and (if XML) parsed into its element tree, ready to
/// apply on the SQLite connection thread. Produced on worker threads in parallel.
pub(crate) enum PreparedUpdate {
    Sql {
        name: String,
        steps: Vec<SqlStep>,
        needs_own_tx: bool,
    },
    Xml {
        name: String,
        document: Element,
    },
    Skipped {
        name: String,
    },
    /// The merge could not read it as the game reads it. The game would load it, or at least
    /// some of it, so the merge cannot go on as the game does: the build stops and names it.
    Unread {
        name: String,
        detail: String,
        why: Unread,
    },
}

/// Why the merge could not read a file as the game does.
pub(crate) enum Unread {
    /// The disk would not give it: another program holds it, or it went away.
    Disk,
    /// Reading it failed in the merge itself.
    Panic,
    /// XML that the game drops part of, or crashes on, in a way the merge does not copy.
    Xml,
}

/// Read and parse one update file off the SQLite thread.
pub(crate) fn prepare_update(path: &Path) -> PreparedUpdate {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());

    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);

    match extension.as_deref() {
        Some("sql") => match fs::read(path) {
            Ok(bytes) => {
                let sql = game_text(&bytes);
                let needs_own_tx = needs_own_transaction(&sql);
                let steps = if needs_own_tx {
                    vec![SqlStep::Raw(sql)]
                } else {
                    split_sql_steps(&sql)
                };
                PreparedUpdate::Sql {
                    name,
                    steps,
                    needs_own_tx,
                }
            }
            Err(error) => PreparedUpdate::Unread {
                name,
                detail: format!("read: {error}"),
                why: Unread::Disk,
            },
        },
        Some("xml") => match fs::read(path) {
            Ok(bytes) => match gamedata::parse(&bytes) {
                Ok(document) => PreparedUpdate::Xml { name, document },
                Err(detail) => PreparedUpdate::Unread {
                    name,
                    detail,
                    why: Unread::Xml,
                },
            },
            Err(error) => PreparedUpdate::Unread {
                name,
                detail: format!("read: {error}"),
                why: Unread::Disk,
            },
        },
        _ => PreparedUpdate::Skipped { name },
    }
}

/// What a reader thread hands over for `path` when reading it panicked.
pub(crate) fn panicked(path: &Path) -> PreparedUpdate {
    PreparedUpdate::Unread {
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string()),
        detail: "reading it failed unexpectedly".to_owned(),
        why: Unread::Panic,
    }
}

/// A `.sql` as the game runs it. The game hands SQLite the file's bytes as they are, so a mod
/// saved in the Windows code page runs as well as one in UTF-8 (More Wonders for VP's
/// Civilopedia texts carry Windows-1252 dashes). Here SQL is text: what is UTF-8 is read as
/// UTF-8, and each byte that is not as the Windows-1252 character it stands for - the code page
/// those mods were written in - so the text of the pack holds the dash the mod meant. An `.xml`
/// that is not UTF-8 is read the same way: the reader of the game stores its bytes as they are
/// too (ADR-0046).
pub(crate) fn game_text(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|&byte| windows_1252(byte)));
    }
    text
}

/// The character a byte stands for in Windows-1252. The five bytes it leaves undefined map to
/// the control characters of the same number, as Windows' own conversion does.
fn windows_1252(byte: u8) -> char {
    const FROM_0X80: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
        '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
    ];
    match byte {
        0x80..=0x9F => FROM_0X80[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Cached table/view existence per schema (`main` and `localization`), avoiding repeated
/// `sqlite_master` lookups for every `<Language_*>` block.
#[derive(Default)]
pub(crate) struct TableCache {
    main_tables: Option<BTreeSet<String>>,
    loc_tables: Option<BTreeSet<String>>,
}

impl TableCache {
    pub(crate) fn invalidate(&mut self) {
        self.main_tables = None;
        self.loc_tables = None;
    }

    fn note_created(&mut self, schema: &str, table: &str) {
        let lower = table.to_ascii_lowercase();
        let slot = if schema == "localization" {
            &mut self.loc_tables
        } else {
            &mut self.main_tables
        };
        if let Some(set) = slot {
            set.insert(lower);
        }
    }

    fn has_table(&mut self, conn: &Connection, schema: &str, table: &str) -> Result<bool, String> {
        let slot = if schema == "localization" {
            &mut self.loc_tables
        } else {
            &mut self.main_tables
        };
        if slot.is_none() {
            let query = format!(
                "SELECT name FROM {schema}.sqlite_master WHERE type IN ('table', 'view')"
            );
            let mut stmt = conn
                .prepare(&query)
                .map_err(|error| format!("listing tables in {schema}: {error}"))?;
            let names: BTreeSet<String> = stmt
                .query_map([], |row| Ok(row.get::<_, String>(0)?.to_ascii_lowercase()))
                .and_then(Iterator::collect)
                .map_err(|error| format!("listing tables in {schema}: {error}"))?;
            *slot = Some(names);
        }
        Ok(slot
            .as_ref()
            .is_some_and(|set| set.contains(&table.to_ascii_lowercase())))
    }
}

/// Reusable SQL formatting buffer to avoid per-row heap allocations.
#[derive(Default)]
pub(crate) struct SqlScratch {
    buf: String,
    last_verb: &'static str,
    last_schema: &'static str,
    last_table: String,
    last_cols: Vec<String>,
}

impl SqlScratch {
    fn insert_sql(
        &mut self,
        verb: &'static str,
        schema: &'static str,
        table: &str,
        pairs: &[(&str, ValueRef<'_>)],
    ) -> &str {
        let same_shape = self.last_verb == verb
            && self.last_schema == schema
            && self.last_table == table
            && self.last_cols.len() == pairs.len()
            && self
                .last_cols
                .iter()
                .zip(pairs.iter())
                .all(|(prev, (col, _))| prev == col);
        if same_shape && !self.buf.is_empty() {
            return &self.buf;
        }
        self.buf.clear();
        if pairs.is_empty() {
            let _ = write!(self.buf, "{verb} INTO {schema}.\"{table}\" DEFAULT VALUES");
        } else {
            let _ = write!(self.buf, "{verb} INTO {schema}.\"{table}\" (");
            for (i, (col, _)) in pairs.iter().enumerate() {
                if i > 0 {
                    self.buf.push_str(", ");
                }
                self.buf.push('"');
                self.buf.push_str(col);
                self.buf.push('"');
            }
            self.buf.push_str(") VALUES (");
            for i in 1..=pairs.len() {
                if i > 1 {
                    self.buf.push_str(", ");
                }
                let _ = write!(self.buf, "?{i}");
            }
            self.buf.push(')');
        }
        self.last_verb = verb;
        self.last_schema = schema;
        self.last_table.clear();
        self.last_table.push_str(table);
        self.last_cols.clear();
        self.last_cols.extend(pairs.iter().map(|(c, _)| (*c).to_owned()));
        &self.buf
    }

    fn invalidate_shape(&mut self) {
        self.buf.clear();
        self.last_table.clear();
        self.last_cols.clear();
    }
}

struct QueuedRename {
    canonical_old: String,
    new_name: String,
    new_sql: String,
}

/// Batches consecutive `ALTER TABLE <T> ADD [COLUMN] <col_def>` and independent
/// `ALTER TABLE <old> RENAME TO <new>` statements into a single `sqlite_master` update +
/// `PRAGMA writable_schema = RESET`.
///
/// SQLite's `ALTER TABLE` reloads and re-parses the entire schema (~370 tables) on every
/// single statement. Vox Populi executes ~1,040 `ALTER TABLE ADD` and ~25 `ALTER TABLE RENAME`
/// statements, which otherwise spend >5 seconds re-parsing the same schema over a thousand times.
#[derive(Default)]
pub(crate) struct PendingAlters {
    /// Canonical table name -> column additions queued in exact order.
    edits: BTreeMap<String, Vec<String>>,
    /// Lowercase table names present in `edits` for fast dependency checks.
    edit_names: BTreeSet<String>,
    /// Queued `ALTER TABLE old RENAME TO new` edits.
    renames: Vec<QueuedRename>,
    /// Lowercase names involved in pending renames (both `old` and `new`) for dependency checks.
    rename_names: BTreeSet<String>,
    /// Lowercase table name -> `(canonical_name, current_sql)` snapshot of `main.sqlite_master`.
    tables: Option<BTreeMap<String, (String, String)>>,
    /// Canonical table name -> lowercase existing + queued column names (for duplicate checks).
    existing_cols: BTreeMap<String, BTreeSet<String>>,
}

impl PendingAlters {
    pub(crate) fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.renames.is_empty()
    }

    pub(crate) fn invalidate_metadata(&mut self) {
        self.tables = None;
        let edits = &self.edits;
        self.existing_cols.retain(|table, _| edits.contains_key(table));
    }

    /// Does `sql` (outside comments and string literals, ignoring `REFERENCES <table_name>`
    /// since `foreign_keys = OFF`) reference any table with pending schema edits/renames, or
    /// execute a statement that requires a coherent schema?
    fn raw_touches_pending(&self, sql: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        let has_edits = !self.edit_names.is_empty();
        let has_renames = !self.rename_names.is_empty();
        let bytes = sql.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let mut after_references = false;

        let check_ident = |ident: &str, after_ref: bool| -> bool {
            if after_ref {
                return false;
            }
            let lower = ident.to_ascii_lowercase();
            if has_edits && self.edit_names.contains(&lower) {
                return true;
            }
            if has_renames && self.rename_names.contains(&lower) {
                return true;
            }
            false
        };

        while i < len {
            match bytes[i] {
                b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                    i += 2;
                    while i < len && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
                b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                    i += 2;
                    while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i = (i + 2).min(len);
                }
                b'\'' => {
                    i += 1;
                    while i < len {
                        if bytes[i] == b'\'' {
                            i += 1;
                            if i < len && bytes[i] == b'\'' {
                                i += 1;
                                continue;
                            }
                            break;
                        }
                        i += 1;
                    }
                    after_references = false;
                }
                b'"' | b'`' => {
                    let quote = bytes[i];
                    let start = i + 1;
                    i += 1;
                    while i < len {
                        if bytes[i] == quote {
                            let end = i;
                            i += 1;
                            if i < len && bytes[i] == quote {
                                i += 1;
                                continue;
                            }
                            if check_ident(&sql[start..end], after_references) {
                                return true;
                            }
                            break;
                        }
                        i += 1;
                    }
                    after_references = false;
                }
                b'[' => {
                    let start = i + 1;
                    i += 1;
                    while i < len && bytes[i] != b']' {
                        i += 1;
                    }
                    if check_ident(&sql[start..i], after_references) {
                        return true;
                    }
                    if i < len {
                        i += 1;
                    }
                    after_references = false;
                }
                b if b.is_ascii_alphabetic() || b == b'_' => {
                    let start = i;
                    i += 1;
                    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                        i += 1;
                    }
                    let word = &sql[start..i];
                    if word.eq_ignore_ascii_case("references") {
                        after_references = true;
                        continue;
                    }
                    if word.eq_ignore_ascii_case("pragma")
                        || word.eq_ignore_ascii_case("vacuum")
                        || word.eq_ignore_ascii_case("attach")
                        || word.eq_ignore_ascii_case("detach")
                        || word.eq_ignore_ascii_case("trigger")
                        || word.eq_ignore_ascii_case("view")
                        || word.eq_ignore_ascii_case("sqlite_master")
                        || word.eq_ignore_ascii_case("sqlite_schema")
                        || (has_edits && word.eq_ignore_ascii_case("index"))
                    {
                        return true;
                    }
                    if check_ident(word, after_references) {
                        return true;
                    }
                    after_references = false;
                }
                b if b.is_ascii_whitespace() => {
                    i += 1;
                }
                _ => {
                    after_references = false;
                    i += 1;
                }
            }
        }
        false
    }

    /// Does an XML `<GameData>` document read, write, or declare any table with pending schema
    /// edits/renames? Pure `Language_*` text files and unrelated `<Table>` declarations do not.
    fn xml_touches_pending(&self, document: &Element) -> bool {
        if self.is_empty() {
            return false;
        }
        for child in &document.children {
            match child.name.as_str() {
                "DeleteMissingReferences" => return true,
                "Table" => {
                    if let Some(name) = child.attribute("name") {
                        let lower = name.to_ascii_lowercase();
                        if self.edit_names.contains(&lower) || self.rename_names.contains(&lower) {
                            return true;
                        }
                    }
                }
                table if table.starts_with("Language_") => {}
                table => {
                    let lower = table.to_ascii_lowercase();
                    if self.edit_names.contains(&lower) || self.rename_names.contains(&lower) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Flush all queued `ALTER TABLE ADD` and `ALTER TABLE RENAME` edits with a single SQLite
    /// schema reload.
    pub(crate) fn flush(
        &mut self,
        conn: &Connection,
        table_cache: &mut TableCache,
    ) -> Result<(), String> {
        if self.edits.is_empty() && self.renames.is_empty() {
            return Ok(());
        }
        let edits = std::mem::take(&mut self.edits);
        self.edit_names.clear();
        let renames = std::mem::take(&mut self.renames);
        self.rename_names.clear();
        let tables = self.tables.take().unwrap_or_default();
        self.existing_cols.clear();

        let mut sql_by_name: BTreeMap<String, String> = BTreeMap::new();
        for (_, (canonical, sql)) in tables {
            sql_by_name.insert(canonical, sql);
        }

        conn.execute_batch("PRAGMA writable_schema = ON;")
            .map_err(|error| format!("enable writable_schema: {error}"))?;

        let update_res = (|| -> Result<(), String> {
            if !edits.is_empty() {
                let mut lookup = conn
                    .prepare(
                        "SELECT COALESCE(sql, '') FROM main.sqlite_master \
                         WHERE type = 'table' AND name = ?1",
                    )
                    .map_err(|error| format!("prepare schema lookup: {error}"))?;
                let mut stmt = conn
                    .prepare(
                        "UPDATE main.sqlite_master SET sql = ?1 WHERE type = 'table' AND name = ?2",
                    )
                    .map_err(|error| format!("prepare schema update: {error}"))?;
                for (table, col_defs) in edits {
                    let fetched;
                    let orig_sql = match sql_by_name.get(&table) {
                        Some(sql) => sql.as_str(),
                        None => {
                            fetched = lookup
                                .query_row([&table], |row| row.get::<_, String>(0))
                                .map_err(|error| {
                                    format!("table {table} disappeared before schema flush: {error}")
                                })?;
                            fetched.as_str()
                        }
                    };
                    let Some(insert_at) = column_insert_offset(orig_sql) else {
                        return Err(format!("unexpected CREATE TABLE layout for {table}"));
                    };
                    let extra_len: usize = col_defs.iter().map(|c| c.len() + 2).sum();
                    let mut new_sql = String::with_capacity(orig_sql.len() + extra_len);
                    new_sql.push_str(&orig_sql[..insert_at]);
                    for def in &col_defs {
                        new_sql.push_str(", ");
                        new_sql.push_str(def);
                    }
                    new_sql.push_str(&orig_sql[insert_at..]);
                    stmt.execute([&new_sql, &table])
                        .map_err(|error| format!("updating schema of {table}: {error}"))?;
                }
            }

            if !renames.is_empty() {
                let has_sequence: bool = conn
                    .query_row(
                        "SELECT COUNT(*) FROM main.sqlite_master WHERE type = 'table' AND name = 'sqlite_sequence'",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap_or(0)
                    > 0;
                let mut upd_table = conn
                    .prepare(
                        "UPDATE main.sqlite_master SET name = ?1, tbl_name = ?1, sql = ?2 \
                         WHERE type = 'table' AND name = ?3",
                    )
                    .map_err(|error| format!("prepare rename update: {error}"))?;
                let mut list_auto = conn
                    .prepare(
                        "SELECT name FROM main.sqlite_master \
                         WHERE type = 'index' AND tbl_name = ?1 AND sql IS NULL",
                    )
                    .map_err(|error| format!("prepare autoindex list: {error}"))?;
                let mut upd_auto = conn
                    .prepare(
                        "UPDATE main.sqlite_master SET name = ?1, tbl_name = ?2 \
                         WHERE type = 'index' AND name = ?3",
                    )
                    .map_err(|error| format!("prepare autoindex update: {error}"))?;

                for rename in renames {
                    upd_table
                        .execute([&rename.new_name, &rename.new_sql, &rename.canonical_old])
                        .map_err(|error| {
                            format!(
                                "renaming {} to {}: {error}",
                                rename.canonical_old, rename.new_name
                            )
                        })?;
                    let autoindexes: Vec<String> = list_auto
                        .query_map([&rename.canonical_old], |row| row.get(0))
                        .and_then(Iterator::collect)
                        .map_err(|error| format!("listing autoindexes: {error}"))?;
                    let old_prefix = format!("sqlite_autoindex_{}_", rename.canonical_old);
                    for idx_name in autoindexes {
                        if let Some(suffix) = idx_name.strip_prefix(&old_prefix) {
                            let new_idx = format!("sqlite_autoindex_{}_{suffix}", rename.new_name);
                            upd_auto
                                .execute([&new_idx, &rename.new_name, &idx_name])
                                .map_err(|error| format!("renaming autoindex {idx_name}: {error}"))?;
                        }
                    }
                    if has_sequence {
                        let _ = conn.execute(
                            "UPDATE main.sqlite_sequence SET name = ?1 WHERE name = ?2",
                            [&rename.new_name, &rename.canonical_old],
                        );
                    }
                }
            }
            Ok(())
        })();

        // Always reset writable_schema so SQLite reloads and validates the updated DDL.
        let reset_res = conn
            .execute_batch("PRAGMA writable_schema = RESET;")
            .map_err(|error| format!("reload schema after ALTER TABLE batch: {error}"));
        table_cache.invalidate();
        update_res?;
        reset_res
    }

    /// Queue `rename`, or run it at once where it cannot be queued. Only a rename SQLite would
    /// make is queued, so one that fails, fails here, at its own statement.
    fn apply_rename(
        &mut self,
        conn: &Connection,
        rename: AlterRename,
        table_cache: &mut TableCache,
    ) -> Result<(), Stop> {
        let old_lower = rename.old_name.to_ascii_lowercase();
        let new_lower = rename.new_name.to_ascii_lowercase();
        if self.edit_names.contains(&old_lower)
            || self.edit_names.contains(&new_lower)
            || self.rename_names.contains(&old_lower)
            || self.rename_names.contains(&new_lower)
        {
            self.flush(conn, table_cache).map_err(Stop::Merge)?;
        }

        // Look up live `main.sqlite_master` directly for `old_name` and check no conflict on `new_name`.
        let old_row: Option<(String, String)> = conn
            .prepare_cached(
                "SELECT name, COALESCE(sql, '') FROM main.sqlite_master \
                 WHERE type = 'table' AND name = ?1 COLLATE NOCASE",
            )
            .and_then(|mut stmt| {
                stmt.query_row([&rename.old_name], |row| Ok((row.get(0)?, row.get(1)?)))
            })
            .ok();
        let new_exists: bool = conn
            .prepare_cached(
                "SELECT COUNT(*) FROM main.sqlite_master \
                 WHERE type IN ('table', 'view') AND name = ?1 COLLATE NOCASE",
            )
            .and_then(|mut stmt| stmt.query_row([&rename.new_name], |row| row.get::<_, i64>(0)))
            .unwrap_or(1)
            > 0;

        let can_batch = if let Some((ref canonical_old, ref old_sql)) = old_row
            && !new_exists
        {
            let has_explicit_objects: bool = conn
                .prepare_cached(
                    // A temporary trigger on the table (the watch's) counts too.
                    "SELECT (SELECT COUNT(*) FROM main.sqlite_master \
                     WHERE tbl_name = ?1 AND ((type = 'index' AND sql IS NOT NULL) OR type = 'trigger')) \
                     + (SELECT COUNT(*) FROM temp.sqlite_master WHERE tbl_name = ?1 AND type = 'trigger')",
                )
                .and_then(|mut stmt| stmt.query_row([canonical_old], |row| row.get::<_, i64>(0)))
                .unwrap_or(1)
                > 0;
            if has_explicit_objects {
                None
            } else {
                rename_table_in_create_sql(old_sql, canonical_old, &rename.new_name)
                    .map(|new_sql| (canonical_old.clone(), new_sql))
            }
        } else {
            None
        };

        if let Some((canonical_old, new_sql)) = can_batch {
            self.rename_names.insert(old_lower);
            self.rename_names.insert(new_lower);
            self.renames.push(QueuedRename {
                canonical_old,
                new_name: rename.new_name,
                new_sql,
            });
            Ok(())
        } else {
            self.flush(conn, table_cache).map_err(Stop::Merge)?;
            let ran = conn.execute_batch(&rename.raw_stmt);
            self.invalidate_metadata();
            table_cache.invalidate();
            ran.map_err(|error| Stop::File(error.to_string()))
        }
    }

    fn ensure_tables(&mut self, conn: &Connection) -> Result<(), String> {
        if self.tables.is_some() {
            return Ok(());
        }
        let mut stmt = conn
            .prepare("SELECT name, COALESCE(sql, '') FROM main.sqlite_master WHERE type = 'table'")
            .map_err(|error| format!("reading main schema: {error}"))?;
        let mut map = BTreeMap::new();
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|error| format!("reading main schema: {error}"))?;
        for row in rows {
            let (name, sql) = row.map_err(|error| format!("reading main schema: {error}"))?;
            map.insert(name.to_ascii_lowercase(), (name, sql));
        }
        self.tables = Some(map);
        Ok(())
    }

    fn has_column(
        &mut self,
        conn: &Connection,
        canonical_table: &str,
        col_lower: &str,
    ) -> Result<bool, String> {
        if !self.existing_cols.contains_key(canonical_table) {
            let mut stmt = conn
                .prepare(&format!("PRAGMA main.table_info({})", quoted(canonical_table)))
                .map_err(|error| format!("reading columns of {canonical_table}: {error}"))?;
            let cols: BTreeSet<String> = stmt
                .query_map([], |row| Ok(row.get::<_, String>(1)?.to_ascii_lowercase()))
                .and_then(Iterator::collect)
                .map_err(|error| format!("reading columns of {canonical_table}: {error}"))?;
            self.existing_cols.insert(canonical_table.to_owned(), cols);
        }
        Ok(self
            .existing_cols
            .get(canonical_table)
            .is_some_and(|set| set.contains(col_lower)))
    }

    /// Queue each of `alters`, or run it at once where it cannot be queued. Only a column SQLite
    /// would add is queued, so a statement that fails, fails here, at its own place in the file.
    fn apply_alters(
        &mut self,
        conn: &Connection,
        alters: Vec<AlterAdd>,
        table_cache: &mut TableCache,
    ) -> Result<(), Stop> {
        self.ensure_tables(conn).map_err(Stop::Merge)?;
        for alter in alters {
            let table_lower = alter.table.to_ascii_lowercase();
            if self.rename_names.contains(&table_lower) {
                self.flush(conn, table_cache).map_err(Stop::Merge)?;
                self.ensure_tables(conn).map_err(Stop::Merge)?;
            }
            let candidate = self
                .tables
                .as_ref()
                .and_then(|map| map.get(&table_lower))
                .and_then(|(canonical, sql)| {
                    column_insert_offset(sql).map(|_| canonical.clone())
                });
            let queued = match candidate {
                Some(canonical) => {
                    let col_lower = alter.col_name.to_ascii_lowercase();
                    // A duplicate column name is not queued: SQLite says its own error.
                    let duplicate = self
                        .has_column(conn, &canonical, &col_lower)
                        .map_err(Stop::Merge)?;
                    if !duplicate {
                        if let Some(cols) = self.existing_cols.get_mut(&canonical) {
                            cols.insert(col_lower);
                        }
                        self.edit_names.insert(table_lower);
                        self.edits
                            .entry(canonical)
                            .or_default()
                            .push(alter.col_def);
                    }
                    !duplicate
                }
                // Missing table or non-standard DDL (e.g. WITHOUT ROWID): SQLite runs it.
                None => false,
            };
            if !queued {
                self.flush(conn, table_cache).map_err(Stop::Merge)?;
                let ran = conn.execute_batch(&alter.raw_stmt);
                self.invalidate_metadata();
                table_cache.invalidate();
                ran.map_err(|error| Stop::File(error.to_string()))?;
                self.ensure_tables(conn).map_err(Stop::Merge)?;
            }
        }
        Ok(())
    }
}

/// The transaction the files are applied in, kept as the game would have it (ADR-0046).
///
/// The game runs each statement of an `.sql` on its own and each `.xml` in a transaction of
/// its own. The merge applies them in one transaction of its own, which is much faster, and
/// gives the same database while a failing statement takes back only itself - SQLite takes it
/// back alone inside a transaction too - and a failing `.xml` only itself, through a savepoint.
/// Two things make a failure take back more, and then the merge does what the game does:
/// a schema that can roll back, and a transaction a mod left open.
pub(crate) struct Tx {
    /// A transaction is open.
    pub(crate) open: bool,
    /// The open transaction is one an `.sql` of a mod began and did not end, as `BEGIN; ...;
    /// COMMIT;` does when it fails between the two. The game goes on in it with the next files,
    /// so the merge does too. Measured in its loader: an `.xml` that fails in it takes back all
    /// of it, and the `BEGIN` of a later file fails.
    by_mod: Option<ModTx>,
    /// The schema has a table declared `ON CONFLICT ROLLBACK`, or a trigger that raises
    /// `ROLLBACK`. A statement meeting one takes back the whole transaction it is in, so the
    /// files run as the game runs them, outside the transaction of the merge. Only a file with
    /// the word `ROLLBACK` in it can make one, and such a file runs on its own
    /// ([`needs_own_transaction`]), so it is looked at again after each of those.
    can_roll_back: bool,
}

/// A transaction an `.sql` of a mod began and did not end.
struct ModTx {
    /// The file that began it.
    file: String,
    /// What the watch had recorded when it began.
    mark: Option<WatchMark>,
}

impl Tx {
    /// No transaction open, the schema of `conn` looked at.
    pub(crate) fn new(conn: &Connection) -> Result<Self, String> {
        Ok(Self {
            open: false,
            by_mod: None,
            can_roll_back: schema_can_roll_back(conn)?,
        })
    }

    /// End the open transaction, keeping what it did, so a snapshot or a file that must run on
    /// its own starts from all of it. A transaction a mod left open ends here too: the game
    /// keeps what its own session ran in it, and the files after it no longer run in it.
    pub(crate) fn commit(&mut self, conn: &Connection) -> Result<(), String> {
        if self.open {
            conn.execute_batch("COMMIT")
                .map_err(|error| format!("commit: {error}"))?;
            self.open = false;
        }
        self.by_mod = None;
        Ok(())
    }

    fn begin(&mut self, conn: &Connection) -> Result<(), String> {
        if !self.open {
            conn.execute_batch("BEGIN")
                .map_err(|error| format!("begin: {error}"))?;
            self.open = true;
        }
        Ok(())
    }

    /// Whether files run as the game runs them, statement by statement, rather than in the
    /// transaction of the merge.
    fn as_the_game(&self) -> bool {
        self.by_mod.is_some() || self.can_roll_back
    }
}

/// Whether a table in the schema of `conn` is declared `ON CONFLICT ROLLBACK`, or a trigger
/// raises `ROLLBACK`. Neither base on this machine, nor Vox Populi 5.5.1, nor a mod on this
/// machine has either (searched 2026-12-21).
fn schema_can_roll_back(conn: &Connection) -> Result<bool, String> {
    let mut can = false;
    for schema in ["main", "localization"] {
        let found: i64 = conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM {schema}.sqlite_master \
                     WHERE type IN ('table', 'trigger') AND sql LIKE '%rollback%'"
                ),
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("look at the {schema} schema for ROLLBACK: {error}"))?;
        can |= found > 0;
    }
    Ok(can)
}

/// Apply one pre-parsed update file on the unified SQLite connection (`main` + `localization`)
/// as the game applies it (ADR-0046). An `.sql` runs up to its first failing statement and
/// keeps what ran before it; an `.xml` that fails anywhere is taken back whole. The game goes on
/// with the next file after either, so either comes back as `Ok(Some(..))`, the file that
/// failed. `Err` is what the game does not do: the merge could not read a file as the game
/// does, or its own work around a file failed. The build stops there.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_prepared(
    path: &Path,
    prepared: PreparedUpdate,
    owner: Option<&str>,
    conn: &Connection,
    watch: Option<&Watcher>,
    tx: &mut Tx,
    table_cache: &mut TableCache,
    pending_alters: &mut PendingAlters,
    scratch: &mut SqlScratch,
    progress: &Reporter<'_>,
) -> Result<Option<FailedUpdate>, BoundaryError> {
    let failed = |kept_before: bool, reason: String, detail: String| {
        Some(FailedUpdate {
            path: path.to_path_buf(),
            owner: owner.map(str::to_owned),
            kept_before,
            reason,
            detail,
        })
    };
    match prepared {
        PreparedUpdate::Sql {
            name,
            steps,
            needs_own_tx,
        } => {
            progress.report(format!("Applying {name}."));
            let merge = |detail: String| merge_error(&name, detail);
            if !needs_own_tx && !tx.as_the_game() {
                tx.begin(conn).map_err(merge)?;
                let ran = apply_sql_steps(conn, steps, watch, table_cache, pending_alters);
                // Only a schema that can roll back takes back more than the failing statement,
                // and with one the file would have run as the game runs it, below.
                if matches!(ran, Err(Stop::File(_))) && conn.is_autocommit() {
                    tx.open = false;
                    return Err(merge(
                        "a failing statement took back the whole transaction".to_owned(),
                    ));
                }
                return match ran {
                    Ok(()) => Ok(None),
                    Err(Stop::File(detail)) => {
                        Ok(failed(true, plain_reason(&detail).to_owned(), detail))
                    }
                    Err(Stop::Merge(detail)) => Err(merge(detail)),
                };
            }

            // As the game runs it: each statement on its own, or in the transaction a mod left
            // open, and nothing queued, so a statement that takes back more takes back what the
            // game loses.
            pending_alters.flush(conn, table_cache).map_err(merge)?;
            if tx.by_mod.is_none() {
                tx.commit(conn).map_err(merge)?;
            }
            let mark = match (&tx.by_mod, needs_own_tx) {
                (None, true) => watch.map(Watcher::mark),
                _ => None,
            };
            let ran = run_as_the_game(conn, steps, watch);
            table_cache.invalidate();
            pending_alters.invalidate_metadata();
            if needs_own_tx {
                tx.can_roll_back = schema_can_roll_back(conn).map_err(merge)?;
            }
            let open = !conn.is_autocommit();
            tx.open = open;
            let taken_back = match (open, tx.by_mod.take()) {
                (true, Some(mod_tx)) => {
                    tx.by_mod = Some(mod_tx);
                    None
                }
                (true, None) => {
                    tx.by_mod = Some(ModTx {
                        file: name.clone(),
                        mark,
                    });
                    None
                }
                // A file of its own ended it, by its COMMIT.
                (false, Some(_)) if needs_own_tx => None,
                // Anything else that ends it is a statement that took back all of it.
                (false, Some(mod_tx)) => {
                    forget_since(watch, mod_tx.mark);
                    Some(mod_tx.file)
                }
                (false, None) => None,
            };
            match ran {
                Ok(()) => Ok(None),
                Err(detail) => Ok(failed(
                    taken_back.is_none(),
                    with_taken_back(plain_reason(&detail), taken_back.as_deref()),
                    detail,
                )),
            }
        }
        PreparedUpdate::Xml { name, document } => {
            progress.report(format!("Applying {name}."));
            let merge = |detail: String| merge_error(&name, detail);
            // Queued schema edits of the files before go in ahead of the savepoint of this one,
            // so that taking this file back does not take them back too.
            if tx.as_the_game() || pending_alters.xml_touches_pending(&document) {
                pending_alters.flush(conn, table_cache).map_err(merge)?;
            }
            if tx.by_mod.is_none() {
                // With a schema that can roll back, the file runs in a transaction of its own,
                // as in the game: the savepoint begins it.
                if tx.can_roll_back {
                    tx.commit(conn).map_err(merge)?;
                } else {
                    tx.begin(conn).map_err(merge)?;
                }
            }
            conn.execute_batch("SAVEPOINT civ5vp_file")
                .map_err(|error| merge(error.to_string()))?;
            let mark = watch.map(Watcher::mark);
            let applied = apply_gamedata(&document, conn, watch, table_cache, scratch);
            let outcome = match applied {
                Ok(created_main_table) => {
                    conn.execute_batch("RELEASE civ5vp_file")
                        .map_err(|error| merge(error.to_string()))?;
                    if created_main_table {
                        pending_alters.invalidate_metadata();
                    }
                    None
                }
                Err(detail) => {
                    let taken_back = match tx.by_mod.take() {
                        // Measured: the game takes back the whole transaction a mod left open.
                        Some(mod_tx) => {
                            if !conn.is_autocommit() {
                                conn.execute_batch("ROLLBACK").map_err(|error| {
                                    merge(format!("taking back after {detail}: {error}"))
                                })?;
                            }
                            forget_since(watch, mod_tx.mark);
                            Some(mod_tx.file)
                        }
                        None => {
                            // A statement that meets a schema that can roll back ends the
                            // transaction the savepoint began, and the file with it.
                            if !conn.is_autocommit() {
                                conn.execute_batch("ROLLBACK TO civ5vp_file; RELEASE civ5vp_file")
                                    .map_err(|error| {
                                        merge(format!("taking back after {detail}: {error}"))
                                    })?;
                            }
                            forget_since(watch, mark);
                            None
                        }
                    };
                    // Tables it created are gone again.
                    table_cache.invalidate();
                    pending_alters.invalidate_metadata();
                    failed(
                        false,
                        with_taken_back(plain_reason(&detail), taken_back.as_deref()),
                        detail,
                    )
                }
            };
            tx.open = !conn.is_autocommit();
            Ok(outcome)
        }
        PreparedUpdate::Skipped { name } => {
            progress.report(format!("{name} is not a database update, so it is skipped."));
            Ok(None)
        }
        PreparedUpdate::Unread { name, detail, why } => {
            Err(unread_error(path, &name, owner, why, detail))
        }
    }
}

fn forget_since(watch: Option<&Watcher>, mark: Option<WatchMark>) {
    if let (Some(watch), Some(mark)) = (watch, mark) {
        watch.forget_since(mark);
    }
}

/// The reason a file failed, and that the transaction `taken_back` began went with it.
fn with_taken_back(reason: &str, taken_back: Option<&str>) -> String {
    match (reason.is_empty(), taken_back) {
        (_, None) => reason.to_owned(),
        (true, Some(file)) => format!(
            "with it, the game takes back all that was loaded since {file}, which left a \
             transaction open"
        ),
        (false, Some(file)) => format!(
            "{reason}; with it, the game takes back all that was loaded since {file}, which \
             left a transaction open"
        ),
    }
}

/// The statements of an `.sql` one by one, as the game runs them, until one fails. Nothing is
/// queued: a queued column would outlive a transaction that a later statement takes back.
fn run_as_the_game(
    conn: &Connection,
    steps: Vec<SqlStep>,
    watch: Option<&Watcher>,
) -> Result<(), String> {
    for step in steps {
        match step {
            SqlStep::Raw(sql) => crate::watch::execute(conn, &sql, watch)?,
            SqlStep::AlterAdds(alters) => {
                for alter in alters {
                    crate::watch::execute(conn, &alter.raw_stmt, watch)?;
                }
            }
            SqlStep::AlterRename(rename) => crate::watch::execute(conn, &rename.raw_stmt, watch)?,
        }
    }
    Ok(())
}

/// The steps of an `.sql` in order, until one fails: the statements before it stay, as in the
/// game, and the rest of the file is not run.
fn apply_sql_steps(
    conn: &Connection,
    steps: Vec<SqlStep>,
    watch: Option<&Watcher>,
    table_cache: &mut TableCache,
    pending_alters: &mut PendingAlters,
) -> Result<(), Stop> {
    for step in steps {
        match step {
            SqlStep::AlterAdds(alters) => pending_alters.apply_alters(conn, alters, table_cache)?,
            SqlStep::AlterRename(rename) => {
                pending_alters.apply_rename(conn, rename, table_cache)?;
            }
            SqlStep::Raw(sql) => {
                if pending_alters.raw_touches_pending(&sql) {
                    pending_alters.flush(conn, table_cache).map_err(Stop::Merge)?;
                }
                let ran = crate::watch::execute(conn, &sql, watch);
                // What ran before a failing statement may have changed the schema too.
                table_cache.invalidate();
                pending_alters.invalidate_metadata();
                ran.map_err(Stop::File)?;
            }
        }
    }
    Ok(())
}

/// Split a SQL file into raw SQL batches and coalesced `ALTER TABLE ... ADD ...` runs.
fn split_sql_steps(sql: &str) -> Vec<SqlStep> {
    if !contains_ascii_ci(sql.as_bytes(), b"alter") {
        return vec![SqlStep::Raw(sql.to_owned())];
    }

    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut stmt_start = 0;
    let mut trigger_depth: usize = 0;
    let mut in_create_trigger = false;
    let mut seen_create = false;
    let mut steps: Vec<SqlStep> = Vec::new();

    let push_stmt = |steps: &mut Vec<SqlStep>, stmt: &str| {
        if stmt.trim().is_empty() {
            return;
        }
        if let Some(alter) = parse_safe_alter_add(stmt) {
            if let Some(SqlStep::AlterAdds(list)) = steps.last_mut() {
                list.push(alter);
            } else {
                steps.push(SqlStep::AlterAdds(vec![alter]));
            }
        } else if let Some(rename) = parse_safe_alter_rename(stmt) {
            steps.push(SqlStep::AlterRename(rename));
        } else if let Some(SqlStep::Raw(buf)) = steps.last_mut() {
            buf.push_str(stmt);
            buf.push(';');
            buf.push('\n');
        } else {
            let mut buf = String::with_capacity(stmt.len() + 2);
            buf.push_str(stmt);
            buf.push(';');
            buf.push('\n');
            steps.push(SqlStep::Raw(buf));
        }
    };

    while i < len {
        match bytes[i] {
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'\'' | b'"' | b'`' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == quote {
                        i += 1;
                        if i < len && bytes[i] == quote {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            b'[' => {
                i += 1;
                while i < len && bytes[i] != b']' {
                    i += 1;
                }
                if i < len {
                    i += 1;
                }
            }
            b';' => {
                if trigger_depth == 0 {
                    push_stmt(&mut steps, &sql[stmt_start..i]);
                    stmt_start = i + 1;
                    in_create_trigger = false;
                    seen_create = false;
                }
                i += 1;
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &bytes[start..i];
                if word.eq_ignore_ascii_case(b"create") {
                    seen_create = true;
                } else if seen_create && word.eq_ignore_ascii_case(b"trigger") {
                    in_create_trigger = true;
                } else if (in_create_trigger && word.eq_ignore_ascii_case(b"begin"))
                    || (trigger_depth > 0 && word.eq_ignore_ascii_case(b"case"))
                {
                    trigger_depth += 1;
                } else if trigger_depth > 0 && word.eq_ignore_ascii_case(b"end") {
                    trigger_depth -= 1;
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    if stmt_start < len {
        push_stmt(&mut steps, &sql[stmt_start..]);
    }
    steps
}

/// Parse a single SQL statement if and only if it is a plain `ALTER TABLE <name> ADD [COLUMN] <col_def>`
/// targeting a `main` table with no constraints requiring SQLite's full ALTER validation.
fn parse_safe_alter_add(stmt: &str) -> Option<AlterAdd> {
    let cleaned = strip_sql_comments(stmt);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut pos = 0;

    let kw1 = next_word(bytes, &mut pos)?;
    if !kw1.eq_ignore_ascii_case(b"alter") {
        return None;
    }
    let kw2 = next_word(bytes, &mut pos)?;
    if !kw2.eq_ignore_ascii_case(b"table") {
        return None;
    }
    let table = next_ident(trimmed, &mut pos)?;
    // Reject schema-qualified `db.table` or localization tables.
    skip_ws(bytes, &mut pos);
    if bytes.get(pos) == Some(&b'.') || table.starts_with("Language_") {
        return None;
    }
    let kw3 = next_word(bytes, &mut pos)?;
    if !kw3.eq_ignore_ascii_case(b"add") {
        return None;
    }
    let after_add = pos;
    let maybe_col = next_word(bytes, &mut pos)?;
    if !maybe_col.eq_ignore_ascii_case(b"column") {
        pos = after_add;
    }
    skip_ws(bytes, &mut pos);
    let col_def_start = pos;
    let col_name = next_ident(trimmed, &mut pos)?;
    let col_def = trimmed[col_def_start..].trim();
    if col_def.is_empty() || !is_safe_column_def(col_def) {
        return None;
    }
    Some(AlterAdd {
        table,
        col_name,
        col_def: col_def.to_owned(),
        raw_stmt: format!("{stmt};"),
    })
}

/// Parse a single SQL statement if and only if it is `ALTER TABLE <old> RENAME TO <new>`
/// targeting a `main` table with plain identifiers.
fn parse_safe_alter_rename(stmt: &str) -> Option<AlterRename> {
    let cleaned = strip_sql_comments(stmt);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut pos = 0;

    if !next_word(bytes, &mut pos)?.eq_ignore_ascii_case(b"alter") {
        return None;
    }
    if !next_word(bytes, &mut pos)?.eq_ignore_ascii_case(b"table") {
        return None;
    }
    let old_name = next_ident(trimmed, &mut pos)?;
    skip_ws(bytes, &mut pos);
    if bytes.get(pos) == Some(&b'.') || old_name.starts_with("Language_") {
        return None;
    }
    if !next_word(bytes, &mut pos)?.eq_ignore_ascii_case(b"rename") {
        return None;
    }
    if !next_word(bytes, &mut pos)?.eq_ignore_ascii_case(b"to") {
        return None;
    }
    let new_name = next_ident(trimmed, &mut pos)?;
    if new_name.starts_with("Language_") {
        return None;
    }
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return None;
    }
    Some(AlterRename {
        old_name,
        new_name,
        raw_stmt: format!("{stmt};"),
    })
}

/// Replace the table name inside `CREATE TABLE <old> (...)` with `"{new}"`, matching SQLite's
/// `ALTER TABLE RENAME TO` DDL rewrite.
fn rename_table_in_create_sql(sql: &str, canonical_old: &str, new_name: &str) -> Option<String> {
    let bytes = sql.as_bytes();
    let mut pos = 0;
    if !next_word(bytes, &mut pos)?.eq_ignore_ascii_case(b"create") {
        return None;
    }
    if !next_word(bytes, &mut pos)?.eq_ignore_ascii_case(b"table") {
        return None;
    }
    skip_ws(bytes, &mut pos);
    let name_start = pos;
    let found = next_ident(sql, &mut pos)?;
    if !found.eq_ignore_ascii_case(canonical_old) {
        return None;
    }
    let name_end = pos;
    let mut out = String::with_capacity(sql.len() + new_name.len() + 4);
    out.push_str(&sql[..name_start]);
    out.push_str(&quoted(new_name));
    out.push_str(&sql[name_end..]);
    Some(out)
}

/// Strip `--` and `/* */` comments outside quoted strings/identifiers, replacing them with spaces.
fn strip_sql_comments(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut copy_from = 0;
    while i < len {
        match bytes[i] {
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                out.push_str(&sql[copy_from..i]);
                out.push(' ');
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                copy_from = i;
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                out.push_str(&sql[copy_from..i]);
                out.push(' ');
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                copy_from = i;
            }
            b'\'' | b'"' | b'`' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == quote {
                        i += 1;
                        if i < len && bytes[i] == quote {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            b'[' => {
                i += 1;
                while i < len && bytes[i] != b']' {
                    i += 1;
                }
                if i < len {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out.push_str(&sql[copy_from..]);
    out
}

/// Reject column definitions that have constraints or non-constant defaults requiring SQLite's
/// native `ALTER TABLE` checks.
fn is_safe_column_def(col_def: &str) -> bool {
    let bytes = col_def.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut paren_depth: i32 = 0;
    while i < len {
        match bytes[i] {
            b'\'' | b'"' | b'`' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == quote {
                        i += 1;
                        if i < len && bytes[i] == quote {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            b'[' => {
                i += 1;
                while i < len && bytes[i] != b']' {
                    i += 1;
                }
                if i < len {
                    i += 1;
                }
            }
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return false;
                }
                i += 1;
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let w = &bytes[start..i];
                if w.eq_ignore_ascii_case(b"primary")
                    || w.eq_ignore_ascii_case(b"unique")
                    || w.eq_ignore_ascii_case(b"check")
                    || w.eq_ignore_ascii_case(b"not")
                    || w.eq_ignore_ascii_case(b"generated")
                    || w.eq_ignore_ascii_case(b"as")
                    || w.eq_ignore_ascii_case(b"current_time")
                    || w.eq_ignore_ascii_case(b"current_date")
                    || w.eq_ignore_ascii_case(b"current_timestamp")
                {
                    return false;
                }
            }
            _ => i += 1,
        }
    }
    paren_depth == 0
}

fn skip_ws(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

fn next_word<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    skip_ws(bytes, pos);
    let start = *pos;
    if start >= bytes.len() || !(bytes[start].is_ascii_alphabetic() || bytes[start] == b'_') {
        return None;
    }
    *pos += 1;
    while *pos < bytes.len() && (bytes[*pos].is_ascii_alphanumeric() || bytes[*pos] == b'_') {
        *pos += 1;
    }
    Some(&bytes[start..*pos])
}

fn next_ident(text: &str, pos: &mut usize) -> Option<String> {
    let bytes = text.as_bytes();
    skip_ws(bytes, pos);
    if *pos >= bytes.len() {
        return None;
    }
    match bytes[*pos] {
        b'"' | b'`' | b'\'' => {
            let quote = bytes[*pos];
            *pos += 1;
            let mut out = String::new();
            while *pos < bytes.len() {
                if bytes[*pos] == quote {
                    *pos += 1;
                    if *pos < bytes.len() && bytes[*pos] == quote {
                        out.push(quote as char);
                        *pos += 1;
                        continue;
                    }
                    return (!out.is_empty()).then_some(out);
                }
                let start = *pos;
                *pos += 1;
                while *pos < bytes.len() && bytes[*pos] != quote {
                    *pos += 1;
                }
                out.push_str(&text[start..*pos]);
            }
            None
        }
        b'[' => {
            *pos += 1;
            let start = *pos;
            while *pos < bytes.len() && bytes[*pos] != b']' {
                *pos += 1;
            }
            if *pos >= bytes.len() || *pos == start {
                return None;
            }
            let ident = text[start..*pos].to_owned();
            *pos += 1;
            Some(ident)
        }
        b if b.is_ascii_alphabetic() || b == b'_' => {
            let start = *pos;
            *pos += 1;
            while *pos < bytes.len() && (bytes[*pos].is_ascii_alphanumeric() || bytes[*pos] == b'_')
            {
                *pos += 1;
            }
            Some(text[start..*pos].to_owned())
        }
        _ => None,
    }
}

fn contains_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

/// Find the byte offset in a `CREATE TABLE (...)` statement where SQLite's `ALTER TABLE ADD`
/// splices a new `, <col_def>`: right before the comma preceding the first top-level table
/// constraint (`CONSTRAINT`, `PRIMARY`, `UNIQUE`, `CHECK`, `FOREIGN`), or right before the
/// closing `)` if there are no table constraints. Returns `None` for non-standard tails such
/// as `WITHOUT ROWID` or `STRICT`.
fn column_insert_offset(sql: &str) -> Option<usize> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    // Locate the opening `(` of the column list, skipping comments and quoted names.
    while i < len {
        match bytes[i] {
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'\'' | b'"' | b'`' => {
                let q = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == q {
                        i += 1;
                        if i < len && bytes[i] == q {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            b'[' => {
                i += 1;
                while i < len && bytes[i] != b']' {
                    i += 1;
                }
                i = (i + 1).min(len);
            }
            b'(' => {
                i += 1;
                break;
            }
            _ => i += 1,
        }
    }
    if i >= len {
        return None;
    }

    let mut depth: usize = 1;
    let mut first_constraint_comma: Option<usize> = None;
    let mut last_comma: Option<usize> = None;
    let mut at_item_start = true;
    let mut close_paren: Option<usize> = None;

    while i < len {
        match bytes[i] {
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'\'' | b'"' | b'`' => {
                at_item_start = false;
                let q = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == q {
                        i += 1;
                        if i < len && bytes[i] == q {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            b'[' => {
                at_item_start = false;
                i += 1;
                while i < len && bytes[i] != b']' {
                    i += 1;
                }
                i = (i + 1).min(len);
            }
            b'(' => {
                at_item_start = false;
                depth += 1;
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    close_paren = Some(i);
                    i += 1;
                    break;
                }
                i += 1;
            }
            b',' if depth == 1 => {
                last_comma = Some(i);
                at_item_start = true;
                i += 1;
            }
            b if b.is_ascii_whitespace() => {
                i += 1;
            }
            b if depth == 1 && at_item_start && (b.is_ascii_alphabetic() || b == b'_') => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &bytes[start..i];
                at_item_start = false;
                if first_constraint_comma.is_none()
                    && (word.eq_ignore_ascii_case(b"constraint")
                        || word.eq_ignore_ascii_case(b"primary")
                        || word.eq_ignore_ascii_case(b"unique")
                        || word.eq_ignore_ascii_case(b"check")
                        || word.eq_ignore_ascii_case(b"foreign"))
                {
                    // Must follow at least one column definition.
                    first_constraint_comma = Some(last_comma?);
                }
            }
            _ => {
                at_item_start = false;
                i += 1;
            }
        }
    }

    let close = close_paren?;
    // Reject `WITHOUT ROWID`, `STRICT`, or anything non-whitespace after closing `)`.
    if !strip_sql_comments(&sql[i..]).trim().is_empty() {
        return None;
    }
    Some(first_constraint_comma.unwrap_or(close))
}

/// Whether `sql`, outside comments and string literals, controls transactions itself or has
/// a `VACUUM` or `PRAGMA`: such a file runs outside the transaction the files around it share.
fn needs_own_transaction(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut after_begin = false;
    let mut needs_own_tx = false;
    while i < len {
        match bytes[i] {
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'\'' | b'"' => {
                let quote = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == quote {
                        i += 1;
                        if i < len && bytes[i] == quote {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                after_begin = false;
            }
            b';' => {
                if after_begin {
                    needs_own_tx = true;
                    after_begin = false;
                }
                i += 1;
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &bytes[start..i];
                if after_begin {
                    if word.eq_ignore_ascii_case(b"transaction")
                        || word.eq_ignore_ascii_case(b"deferred")
                        || word.eq_ignore_ascii_case(b"immediate")
                        || word.eq_ignore_ascii_case(b"exclusive")
                    {
                        needs_own_tx = true;
                    }
                    after_begin = false;
                }
                if word.eq_ignore_ascii_case(b"begin") {
                    after_begin = true;
                } else if word.eq_ignore_ascii_case(b"commit")
                    || word.eq_ignore_ascii_case(b"rollback")
                    || word.eq_ignore_ascii_case(b"savepoint")
                    || word.eq_ignore_ascii_case(b"release")
                    || word.eq_ignore_ascii_case(b"vacuum")
                    || word.eq_ignore_ascii_case(b"pragma")
                {
                    needs_own_tx = true;
                }
            }
            b if b.is_ascii_whitespace() => {
                i += 1;
            }
            _ => {
                after_begin = false;
                i += 1;
            }
        }
    }
    if after_begin {
        needs_own_tx = true;
    }
    needs_own_tx
}

/// The work of the merge around `file_name` failed: nothing a mod or the player did.
fn merge_error(file_name: &str, detail: String) -> BoundaryError {
    BoundaryError::new(
        "Could not merge the data of the mods. Try again, and report it if it keeps happening.",
        format!("{file_name}: {detail}"),
    )
}

/// The merge could not read `file_name` as the game does, so it cannot load the files after it
/// as the game does either: the build stops, naming the file and whose it is.
fn unread_error(
    path: &Path,
    file_name: &str,
    owner: Option<&str>,
    why: Unread,
    detail: String,
) -> BoundaryError {
    let whose = match owner {
        Some(owner) => format!("the mod \"{owner}\""),
        None => installed_part(path),
    };
    let message = match why {
        Unread::Disk => format!(
            "Could not read {file_name} in {whose}. Close any program that has it open, then \
             try again."
        ),
        Unread::Panic => format!(
            "Reading {file_name} in {whose} failed unexpectedly. Try again, and report it if it \
             keeps happening."
        ),
        Unread::Xml => {
            let step = match owner {
                Some(_) => "Untick that mod, or ask its author to fix the file, then try again.",
                None => "Report it to the makers of that mod.",
            };
            format!(
                "{file_name} in {whose} has XML that the game cannot read either: it drops part \
                 of the file, or crashes. {step}"
            )
        }
    };
    BoundaryError::new(message, format!("{}: {detail}", path.display()))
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

/// The steps that take a new copy of the game's data for the pack to be built on.
pub const FRESH_BASE_STEPS: &str = "The modpack is built on a copy of the game data that the \
    launcher took from the game once. If that copy already holds part of Vox Populi or another \
    mod, Vox Populi fails on it. To take a new copy:\n\
    1. Press 'Clear stored data' under 'More options', 'Storage'. The game is not touched.\n\
    2. Start Civilization V once without mods or modpacks, wait for the main menu, and quit. \
    To take out a modpack the launcher built, press 'Uninstall' under 'More options'.\n\
    3. Press 'Build the modpack' again.";

/// What a complaint of SQLite means, in a player's words; nothing for the rest.
fn plain_reason(detail: &str) -> &'static str {
    if detail.contains("UNIQUE constraint failed") {
        "it adds rows that are already there"
    } else if detail.contains("duplicate column name") {
        "it adds a column that is already there"
    } else if detail.contains("table") && detail.contains("already exists") {
        "it adds a table that is already there"
    } else if detail.contains("no such table: Language_")
        || detail.contains("no such table: localization.Language_")
    {
        "it has text for a language this game does not have"
    } else if detail.contains("no such table") {
        "a table it needs is not there"
    } else if detail.contains("no such column") || detail.contains("has no column named") {
        "a column it needs is not there"
    } else if detail.contains("syntax error") {
        "it is not valid SQL"
    } else if detail.contains("Duplicate column names") {
        "a row of it names a column twice"
    } else if detail.contains("cannot start a transaction within a transaction") {
        "a file before it left a transaction open"
    } else {
        ""
    }
}

#[inline]
fn schema_for(table: &str) -> &'static str {
    if table.starts_with("Language_") {
        "localization"
    } else {
        "main"
    }
}

fn apply_gamedata(
    document: &Element,
    conn: &Connection,
    watch: Option<&Watcher>,
    table_cache: &mut TableCache,
    scratch: &mut SqlScratch,
) -> Result<bool, String> {
    // The game applies the children of any root as it applies those of <GameData>: a file
    // with <GameInfo> loads (ADR-0046).
    let mut created_main_table = false;
    for child in &document.children {
        match child.name.as_str() {
            "Table" => {
                let table = child
                    .attribute("name")
                    .ok_or_else(|| "<Table> without a name attribute".to_string())?;
                valid_name(table)?;
                let schema = schema_for(table);
                create_table(conn, schema, table, child)?;
                table_cache.note_created(schema, table);
                if schema == "main" {
                    created_main_table = true;
                }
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
                delete_missing_references(conn, schema_for(table), table, column, table_cache)?;
            }
            table => {
                valid_name(table)?;
                // Text for a language the game does not have fails as any missing table
                // does, and takes the file back with it (ADR-0046).
                let schema = schema_for(table);
                apply_operations(conn, watch, schema, table, child, scratch)?;
            }
        }
    }
    Ok(created_main_table)
}

/// `<DeleteMissingReferences table="…" column="…"/>`: every row that refers, through a
/// declared foreign key, to a `table.column` value no longer there is deleted.
fn delete_missing_references(
    conn: &Connection,
    schema: &str,
    table: &str,
    column: &str,
    table_cache: &mut TableCache,
) -> Result<(), String> {
    if !table_cache.has_table(conn, schema, table)? {
        return Err(format!(
            "<DeleteMissingReferences> names {table}, which does not exist"
        ));
    }
    let context = |error: rusqlite::Error| format!("deleting references to {table}: {error}");
    let tables: Vec<String> = conn
        .prepare(&format!(
            "SELECT name FROM {schema}.sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'"
        ))
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()
        })
        .map_err(context)?;
    for referring in tables {
        let keys: Vec<(String, String, Option<String>)> = conn
            .prepare(&format!("PRAGMA {schema}.foreign_key_list({})", quoted(&referring)))
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| Ok((row.get(2)?, row.get(3)?, row.get(4)?)))?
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
                    "DELETE FROM {schema}.{} WHERE {} NOT IN (SELECT \"{column}\" FROM {schema}.\"{table}\")",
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

/// A name read back out of the schema, quoted for splicing into SQL.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Table and column names get spliced into SQL (they cannot be bound), so only the character
/// set the game's own tables use is allowed through.
#[inline]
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

/// `CREATE TABLE` from a `<Table name="…">` declaration. One of a table that is there already
/// fails, as in the game, which takes back the file (measured, ADR-0046): nothing the merge
/// does before the files of the mods creates a table.
fn create_table(
    conn: &Connection,
    schema: &str,
    table: &str,
    declaration: &Element,
) -> Result<(), String> {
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
        if let Some((parent, parent_column)) =
            child.attribute("reference").and_then(parse_reference)
        {
            references.push(format!(
                "FOREIGN KEY (\"{name}\") REFERENCES \"{parent}\"(\"{parent_column}\")"
            ));
        }
    }

    let primary_keys: Vec<&Column> = columns.iter().filter(|column| column.primary_key).collect();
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
        "CREATE TABLE {schema}.\"{table}\" ({})",
        definitions.join(", ")
    ))
    .map_err(|error| format!("creating table {table}: {error}"))
}

fn parse_reference(reference: &str) -> Option<(&str, &str)> {
    let (parent, rest) = reference.split_once('(')?;
    let parent_column = rest.strip_suffix(')')?;
    (valid_name(parent).is_ok() && valid_name(parent_column).is_ok())
        .then_some((parent, parent_column))
}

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
    watch: Option<&Watcher>,
    schema: &'static str,
    table: &str,
    container: &Element,
    scratch: &mut SqlScratch,
) -> Result<(), String> {
    let mut pairs: Vec<(&str, ValueRef<'_>)> = Vec::with_capacity(16);
    let mut sets: Vec<(&str, ValueRef<'_>)> = Vec::with_capacity(8);
    let mut conditions: Vec<(&str, ValueRef<'_>)> = Vec::with_capacity(8);
    // Keep the prepared statement hot across consecutive same-shape rows in the same table
    // block, avoiding per-row SQL cache hashing and LRU churn.
    let mut active_insert: Option<(InsertKind, Vec<&str>, rusqlite::CachedStatement<'_>)> = None;

    for operation in &container.children {
        match operation.name.as_str() {
            "Row" | "InsertOrAbort" => insert_reusing(
                conn,
                schema,
                table,
                operation,
                InsertKind::Plain,
                &mut pairs,
                &mut active_insert,
                scratch,
            )?,
            "Replace" => insert_reusing(
                conn,
                schema,
                table,
                operation,
                InsertKind::Replace,
                &mut pairs,
                &mut active_insert,
                scratch,
            )?,
            "InsertOrIgnore" => insert_reusing(
                conn,
                schema,
                table,
                operation,
                InsertKind::Ignore,
                &mut pairs,
                &mut active_insert,
                scratch,
            )?,
            "Update" => {
                active_insert = None;
                update(conn, watch, schema, table, operation, &mut sets, &mut conditions, scratch)?;
            }
            "Delete" => {
                active_insert = None;
                delete(conn, schema, table, operation, &mut conditions, scratch)?;
            }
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

/// Borrowed column/value pairs of one operation element: attributes first, then child elements.
/// Zero heap allocations per row.
///
/// The game reads a child element as its first piece of text, whatever follows it inside
/// ([`gamedata::parse`]), and fails the file on a column named twice, which SQLite would take
/// (measured, ADR-0046).
fn fill_pairs<'a>(
    element: &'a Element,
    table: &str,
    out: &mut Vec<(&'a str, ValueRef<'a>)>,
) -> Result<(), String> {
    let first = out.len();
    let columns = element
        .attributes
        .iter()
        .map(|(column, value)| (column.as_str(), value.as_str()))
        .chain(
            element
                .children
                .iter()
                .map(|child| (child.name.as_str(), child.text.trim_ascii())),
        );
    for (column, value) in columns {
        valid_name(column)?;
        if out[first..].iter().any(|(named, _)| *named == column) {
            return Err(format!(
                "Duplicate column names detected in <{}>: {column} of table {table}",
                element.name
            ));
        }
        out.push((column, convert_ref(value)));
    }
    Ok(())
}

#[inline]
fn convert_ref(value: &str) -> ValueRef<'_> {
    if value.is_empty() || value == "NULL" {
        return ValueRef::Null;
    }
    if value.eq_ignore_ascii_case("true") {
        return ValueRef::Integer(1);
    }
    if value.eq_ignore_ascii_case("false") {
        return ValueRef::Integer(0);
    }
    ValueRef::Text(value.as_bytes())
}

#[derive(Clone, Copy, PartialEq)]
enum InsertKind {
    Plain,
    Replace,
    Ignore,
}

#[allow(clippy::too_many_arguments)]
fn insert_reusing<'a, 'c>(
    conn: &'c Connection,
    schema: &'static str,
    table: &str,
    operation: &'a Element,
    kind: InsertKind,
    pairs: &mut Vec<(&'a str, ValueRef<'a>)>,
    active: &mut Option<(InsertKind, Vec<&'a str>, rusqlite::CachedStatement<'c>)>,
    scratch: &mut SqlScratch,
) -> Result<(), String> {
    pairs.clear();
    fill_pairs(operation, table, pairs)?;

    let matches_active = active.as_ref().is_some_and(|(prev_kind, prev_cols, _)| {
        *prev_kind == kind
            && prev_cols.len() == pairs.len()
            && prev_cols
                .iter()
                .zip(pairs.iter())
                .all(|(prev, (col, _))| prev == col)
    });

    if !matches_active {
        *active = None;
        let verb = match kind {
            InsertKind::Plain => "INSERT",
            InsertKind::Replace => "INSERT OR REPLACE",
            InsertKind::Ignore => "INSERT OR IGNORE",
        };
        let sql = scratch.insert_sql(verb, schema, table, pairs);
        let stmt = conn
            .prepare_cached(sql)
            .map_err(|error| format!("inserting into {table}: {error}"))?;
        let cols: Vec<&'a str> = pairs.iter().map(|(c, _)| *c).collect();
        *active = Some((kind, cols, stmt));
    }

    // A row that is already there fails its file, as every failing row does: the game takes
    // such a file back whole (ADR-0046).
    match active.as_mut() {
        Some((_, _, stmt)) => stmt
            .execute(params_from_iter(
                pairs.iter().map(|(_, v)| ToSqlOutput::Borrowed(*v)),
            ))
            .map(|_| ())
            .map_err(|error| format!("inserting into {table}: {error}")),
        None => Err(format!("inserting into {table}: missing prepared statement")),
    }
}

/// Take out of the working databases the rows a blocked DLC's data file put in (ADR-0039).
/// Returns whether any `localization` (`Language_*`) rows were touched.
pub(crate) fn withdraw(
    path: &Path,
    conn: &Connection,
    table_cache: &mut TableCache,
    progress: &Reporter<'_>,
) -> Result<bool, BoundaryError> {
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
    let mut pairs: Vec<(&str, ValueRef<'_>)> = Vec::with_capacity(16);
    let mut sql = String::with_capacity(128);
    let mut touched_localization = false;
    for child in &document.children {
        let table = child.name.as_str();
        if table == "Table" || table == "DeleteMissingReferences" {
            progress.report(format!("A <{table}> in {name} was left as it is."));
            continue;
        }
        valid_name(table).map_err(&failed)?;
        let schema = schema_for(table);
        if !table_cache.has_table(conn, schema, table).map_err(&failed)? {
            continue;
        }
        if schema == "localization" {
            touched_localization = true;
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
            pairs.clear();
            fill_pairs(operation, table, &mut pairs).map_err(&failed)?;
            if pairs.is_empty() {
                continue;
            }
            sql.clear();
            let _ = write!(sql, "DELETE FROM {schema}.\"{table}\" WHERE ");
            for (index, (column, _)) in pairs.iter().enumerate() {
                if index > 0 {
                    sql.push_str(" AND ");
                }
                let _ = write!(sql, "\"{column}\" IS ?{}", index + 1);
            }
            conn.prepare_cached(&sql)
                .and_then(|mut stmt| {
                    stmt.execute(params_from_iter(
                        pairs.iter().map(|(_, v)| ToSqlOutput::Borrowed(*v)),
                    ))
                })
                .map_err(|error| failed(format!("deleting from {table}: {error}")))?;
        }
    }
    Ok(touched_localization)
}

#[allow(clippy::too_many_arguments)]
fn update<'a>(
    conn: &Connection,
    watch: Option<&Watcher>,
    schema: &str,
    table: &str,
    operation: &'a Element,
    sets: &mut Vec<(&'a str, ValueRef<'a>)>,
    conditions: &mut Vec<(&'a str, ValueRef<'a>)>,
    scratch: &mut SqlScratch,
) -> Result<(), String> {
    sets.clear();
    conditions.clear();
    for child in &operation.children {
        match child.name.as_str() {
            "Set" => fill_pairs(child, table, sets)?,
            "Where" => fill_pairs(child, table, conditions)?,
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

    scratch.invalidate_shape();
    let sql = &mut scratch.buf;
    let _ = write!(sql, "UPDATE {schema}.\"{table}\" SET ");
    for (index, (column, _)) in sets.iter().enumerate() {
        if index > 0 {
            sql.push_str(", ");
        }
        let _ = write!(sql, "\"{column}\" = ?{}", index + 1);
    }
    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        for (index, (column, _)) in conditions.iter().enumerate() {
            if index > 0 {
                sql.push_str(" AND ");
            }
            let _ = write!(sql, "\"{column}\" = ?{}", sets.len() + index + 1);
        }
    }

    let values = sets
        .iter()
        .chain(conditions.iter())
        .map(|(_, value)| ToSqlOutput::Borrowed(*value));
    let mut statement = conn
        .prepare_cached(sql)
        .map_err(|error| format!("updating {table}: {error}"))?;
    if let Some(watch) = watch {
        // A <Set> of a row's ID: the watch follows the row to its new ID.
        watch.before_step(conn)?;
    }
    statement
        .execute(params_from_iter(values))
        .map(|_| ())
        .map_err(|error| format!("updating {table}: {error}"))
}

fn delete<'a>(
    conn: &Connection,
    schema: &str,
    table: &str,
    operation: &'a Element,
    conditions: &mut Vec<(&'a str, ValueRef<'a>)>,
    scratch: &mut SqlScratch,
) -> Result<(), String> {
    conditions.clear();
    fill_pairs(operation, table, conditions)?;
    scratch.invalidate_shape();
    let sql = &mut scratch.buf;
    let _ = write!(sql, "DELETE FROM {schema}.\"{table}\"");
    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        for (index, (column, _)) in conditions.iter().enumerate() {
            if index > 0 {
                sql.push_str(" AND ");
            }
            let _ = write!(sql, "\"{column}\" = ?{}", index + 1);
        }
    }
    conn.prepare_cached(sql)
        .and_then(|mut stmt| {
            stmt.execute(params_from_iter(
                conditions.iter().map(|(_, value)| ToSqlOutput::Borrowed(*value)),
            ))
        })
        .map(|_| ())
        .map_err(|error| format!("deleting from {table}: {error}"))
}
