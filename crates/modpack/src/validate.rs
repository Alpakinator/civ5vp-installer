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
//! (the game says it on a line before), a missing 2D script the table it is missing from. The
//! game's vanilla data already fails (nine `ArtDefine_Landmarks.LayoutHandler` references, one
//! barbarian unit without a 2D script), so [`added`] keeps only what the mods brought.
//!
//! Performance: instead of executing ~700 separate `NOT IN (SELECT ...)` subqueries (which
//! re-scan `Language_en_US` / `LocalizedText` 68+ times and scan multi-FK tables once per FK),
//! each referenced `(parent, to)` column is loaded once into a compact in-memory lookup table,
//! and each child table is scanned once across all its FK columns in a single `SELECT`,
//! preserving exact output order and falling back to the exact SQLite query for any non-trivial
//! collation or mixed-type column.

use std::collections::BTreeMap;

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
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for line in before {
        *counts.entry(line.as_str()).or_insert(0) += 1;
    }
    after
        .into_iter()
        .filter(|line| {
            if let Some(count) = counts.get_mut(line.as_str())
                && *count > 0
            {
                *count -= 1;
                false
            } else {
                true
            }
        })
        .collect()
}

/// Compact open-addressed set of byte slices stored in a single arena, using FNV-1a.
/// Membership-only (never iterated), so hash order can never affect output determinism.
struct TextSet {
    arena: Vec<u8>,
    entries: Vec<(u32, u32)>,
    /// Table of `entry_index + 1` (0 = empty slot), power-of-two length.
    slots: Vec<u32>,
    mask: usize,
}

impl TextSet {
    fn from_arena(arena: Vec<u8>, entries: Vec<(u32, u32)>) -> Self {
        let cap = (entries.len().saturating_mul(2).max(16)).next_power_of_two();
        let mask = cap - 1;
        let mut slots = vec![0u32; cap];
        for (idx, &(start, len)) in entries.iter().enumerate() {
            let slice = &arena[start as usize..(start + len) as usize];
            let mut pos = (fnv1a64(slice) as usize) & mask;
            loop {
                let slot = slots[pos];
                if slot == 0 {
                    slots[pos] = (idx as u32) + 1;
                    break;
                }
                let (es, el) = entries[(slot - 1) as usize];
                if &arena[es as usize..(es + el) as usize] == slice {
                    break;
                }
                pos = (pos + 1) & mask;
            }
        }
        Self {
            arena,
            entries,
            slots,
            mask,
        }
    }

    #[inline]
    fn contains(&self, needle: &[u8]) -> bool {
        let mut pos = (fnv1a64(needle) as usize) & self.mask;
        loop {
            let slot = self.slots[pos];
            if slot == 0 {
                return false;
            }
            let (start, len) = self.entries[(slot - 1) as usize];
            if &self.arena[start as usize..(start + len) as usize] == needle {
                return true;
            }
            pos = (pos + 1) & self.mask;
        }
    }
}

#[inline]
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

enum ParentValues {
    /// Reading `SELECT "{to}" FROM {parent}` failed.
    Failed,
    /// Parent column contained at least one NULL, so SQLite `NOT IN` never matches any row.
    ContainsNull,
    /// Parent column is empty (and has no NULL): every non-null child value is invalid.
    Empty,
    /// All rows in parent column are TEXT.
    TextOnly(TextSet),
    /// All rows in parent column are INTEGER (sorted & deduplicated).
    IntOnly(Vec<i64>),
    /// Mixed types or non-binary collation: fall back to SQLite's exact `NOT IN` query.
    Fallback,
}

fn load_parent(conn: &Connection, parent: &str, to: &str, has_nocase: bool) -> ParentValues {
    if has_nocase {
        return ParentValues::Fallback;
    }
    let query = format!("select \"{to}\" from {parent};");
    let Ok(mut stmt) = conn.prepare(&query) else {
        return ParentValues::Failed;
    };
    let Ok(mut rows) = stmt.query([]) else {
        return ParentValues::Failed;
    };

    enum Mode {
        Empty,
        Text {
            arena: Vec<u8>,
            entries: Vec<(u32, u32)>,
        },
        Int(Vec<i64>),
        Mixed,
    }
    let mut mode = Mode::Empty;

    loop {
        match rows.next() {
            Ok(Some(row)) => {
                let Ok(val) = row.get_ref(0) else {
                    return ParentValues::Fallback;
                };
                match val {
                    ValueRef::Null => return ParentValues::ContainsNull,
                    ValueRef::Text(bytes) => match &mut mode {
                        Mode::Empty => {
                            let mut arena = Vec::with_capacity(bytes.len().max(256));
                            arena.extend_from_slice(bytes);
                            let entries = vec![(0u32, bytes.len() as u32)];
                            mode = Mode::Text { arena, entries };
                        }
                        Mode::Text { arena, entries } => {
                            let Some(start) = u32::try_from(arena.len()).ok() else {
                                return ParentValues::Fallback;
                            };
                            let Some(len) = u32::try_from(bytes.len()).ok() else {
                                return ParentValues::Fallback;
                            };
                            arena.extend_from_slice(bytes);
                            entries.push((start, len));
                        }
                        Mode::Int(_) | Mode::Mixed => mode = Mode::Mixed,
                    },
                    ValueRef::Integer(n) => match &mut mode {
                        Mode::Empty => mode = Mode::Int(vec![n]),
                        Mode::Int(ints) => ints.push(n),
                        Mode::Text { .. } | Mode::Mixed => mode = Mode::Mixed,
                    },
                    ValueRef::Real(_) | ValueRef::Blob(_) => mode = Mode::Mixed,
                }
            }
            Ok(None) => break,
            Err(_) => return ParentValues::Failed,
        }
    }

    match mode {
        Mode::Empty => ParentValues::Empty,
        Mode::Text { arena, entries } => ParentValues::TextOnly(TextSet::from_arena(arena, entries)),
        Mode::Int(mut ints) => {
            ints.sort_unstable();
            ints.dedup();
            ParentValues::IntOnly(ints)
        }
        Mode::Mixed => ParentValues::Fallback,
    }
}

fn foreign_key_problems(conn: &Connection) -> Result<Vec<String>, String> {
    // Read every table in `main` together with whether its DDL mentions NOCASE.
    let tables: Vec<(String, bool)> = {
        let mut stmt = conn
            .prepare("select name, coalesce(sql, '') from sqlite_master where type = 'table'")
            .map_err(|error| format!("listing tables: {error}"))?;
        stmt.query_map([], |row| {
            let name: String = row.get(0)?;
            let sql: String = row.get(1)?;
            Ok((name, contains_ascii_nocase(&sql)))
        })
        .and_then(Iterator::collect)
        .map_err(|error| format!("listing tables: {error}"))?
    };

    // Map lowercase table/view name -> whether its DDL mentions NOCASE (including localization).
    let mut nocase_tables: BTreeMap<String, bool> = BTreeMap::new();
    for (name, has_nocase) in &tables {
        nocase_tables.insert(name.to_ascii_lowercase(), *has_nocase);
    }
    if let Ok(mut stmt) = conn.prepare(
        "select name, coalesce(sql, '') from localization.sqlite_master where type in ('table', 'view')",
    ) && let Ok(rows) = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) {
        for row in rows.flatten() {
            nocase_tables
                .entry(row.0.to_ascii_lowercase())
                .or_insert_with(|| contains_ascii_nocase(&row.1));
        }
    }

    let mut parents: BTreeMap<(String, String), ParentValues> = BTreeMap::new();
    let mut found = Vec::new();

    for (table, child_nocase) in &tables {
        let fks = foreign_keys(conn, table)?;
        if fks.is_empty() {
            continue;
        }

        // Ensure every referenced parent column is loaded once.
        for (parent, _, to) in &fks {
            let key = (parent.clone(), to.clone());
            parents.entry(key).or_insert_with(|| {
                let parent_nocase = nocase_tables
                    .get(&parent.to_ascii_lowercase())
                    .copied()
                    .unwrap_or(false);
                load_parent(conn, parent, to, parent_nocase)
            });
        }

        // Fast path: scan the child table ONCE for all FKs whose parent loaded cleanly and
        // neither table uses NOCASE.
        let mut fast_indices: Vec<usize> = Vec::new();
        if !child_nocase {
            for (idx, (parent, _, to)) in fks.iter().enumerate() {
                let key = (parent.clone(), to.clone());
                if matches!(
                    parents.get(&key),
                    Some(
                        ParentValues::Empty
                            | ParentValues::TextOnly(_)
                            | ParentValues::IntOnly(_)
                    )
                ) {
                    fast_indices.push(idx);
                }
            }
        }

        // Per-FK collected invalid values (for fast-scanned FKs) and fallback flags.
        let mut per_fk_invalid: Vec<Vec<String>> = vec![Vec::new(); fks.len()];
        let mut needs_fallback: Vec<bool> = vec![false; fks.len()];
        for (idx, (parent, _, to)) in fks.iter().enumerate() {
            if *child_nocase {
                needs_fallback[idx] = true;
                continue;
            }
            match parents.get(&(parent.clone(), to.clone())) {
                Some(ParentValues::Fallback) => needs_fallback[idx] = true,
                Some(ParentValues::ContainsNull | ParentValues::Failed) => {}
                Some(
                    ParentValues::Empty | ParentValues::TextOnly(_) | ParentValues::IntOnly(_),
                ) => {}
                None => needs_fallback[idx] = true,
            }
        }

        if !fast_indices.is_empty() {
            let fast_parents: Vec<&ParentValues> = fast_indices
                .iter()
                .map(|&fk_idx| {
                    let (parent, _, to) = &fks[fk_idx];
                    &parents[&(parent.clone(), to.clone())]
                })
                .collect();
            let select_cols: String = fast_indices
                .iter()
                .map(|&idx| format!("\"{}\"", fks[idx].1))
                .collect::<Vec<_>>()
                .join(", ");
            let query = format!("select {select_cols} from {table};");
            match conn.prepare(&query).and_then(|mut stmt| {
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    for (col_pos, (&fk_idx, &parent_vals)) in
                        fast_indices.iter().zip(fast_parents.iter()).enumerate()
                    {
                        if needs_fallback[fk_idx] {
                            continue;
                        }
                        let val = row.get_ref(col_pos)?;
                        if matches!(val, ValueRef::Null) {
                            continue;
                        }
                        match (parent_vals, val) {
                            (ParentValues::Empty, other) => {
                                if let Some(s) = value_as_game_text(other) {
                                    per_fk_invalid[fk_idx].push(s);
                                }
                            }
                            (ParentValues::TextOnly(set), ValueRef::Text(bytes)) => {
                                if !set.contains(bytes) {
                                    per_fk_invalid[fk_idx]
                                        .push(String::from_utf8_lossy(bytes).into_owned());
                                }
                            }
                            (ParentValues::IntOnly(ints), ValueRef::Integer(n)) => {
                                if ints.binary_search(&n).is_err() {
                                    per_fk_invalid[fk_idx].push(n.to_string());
                                }
                            }
                            _ => {
                                // Type mismatch between child cell and parent column: let SQLite
                                // apply its exact affinity rules for this FK.
                                per_fk_invalid[fk_idx].clear();
                                needs_fallback[fk_idx] = true;
                            }
                        }
                    }
                }
                Ok(())
            }) {
                Ok(()) => {}
                Err(_) => {
                    // One of the child columns failed to read: fall back per FK so each reports
                    // accurately.
                    for &fk_idx in &fast_indices {
                        per_fk_invalid[fk_idx].clear();
                        needs_fallback[fk_idx] = true;
                    }
                }
            }
        }

        // Emit findings in exact FK order.
        for (idx, (parent, from, to)) in fks.iter().enumerate() {
            if needs_fallback[idx] {
                let query = format!(
                    "select \"{from}\" from {table} where {from} not null and {from} not in \
                     (select \"{to}\" from {parent});"
                );
                match values(conn, &query) {
                    Ok(invalid) => found.extend(invalid.into_iter().map(|value| {
                        format!(
                            "Invalid Reference on {table}.{from} - \"{value}\" does not exist in {parent}"
                        )
                    })),
                    Err(_) => found.push(format!(
                        "Failure to check references for foreign key {parent}({to})."
                    )),
                }
                continue;
            }
            match parents.get(&(parent.clone(), to.clone())) {
                Some(ParentValues::Failed) => {
                    found.push(format!(
                        "Failure to check references for foreign key {parent}({to})."
                    ));
                }
                Some(ParentValues::ContainsNull) => {}
                _ => {
                    for value in std::mem::take(&mut per_fk_invalid[idx]) {
                        found.push(format!(
                            "Invalid Reference on {table}.{from} - \"{value}\" does not exist in {parent}"
                        ));
                    }
                }
            }
        }
    }
    Ok(found)
}

fn contains_ascii_nocase(sql: &str) -> bool {
    sql.as_bytes()
        .windows(6)
        .any(|w| w.eq_ignore_ascii_case(b"nocase"))
}

fn value_as_game_text(val: ValueRef<'_>) -> Option<String> {
    match val {
        ValueRef::Null => None,
        ValueRef::Integer(value) => Some(value.to_string()),
        ValueRef::Real(value) => Some(value.to_string()),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
    }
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
        let Ok(mut stmt) = conn.prepare(&query) else {
            continue;
        };
        let Ok(mut rows) = stmt.query([]) else {
            continue;
        };
        while let Ok(Some(row)) = rows.next() {
            let Ok(val) = row.get_ref(0) else {
                break;
            };
            // Fast path: check raw UTF-8 text bytes without allocating any String for valid tags.
            let bytes: &[u8] = match val {
                ValueRef::Null => continue,
                ValueRef::Text(b) | ValueRef::Blob(b) => b,
                ValueRef::Integer(n) => {
                    check_tag_str(&table, &n.to_string(), &mut found);
                    continue;
                }
                ValueRef::Real(n) => {
                    check_tag_str(&table, &n.to_string(), &mut found);
                    continue;
                }
            };
            if bytes.len() <= 128
                && bytes.starts_with(b"TXT_KEY_")
                && bytes[8..]
                    .iter()
                    .all(|&b| b == b'_' || b.is_ascii_uppercase() || b.is_ascii_digit())
            {
                continue;
            }
            let tag = String::from_utf8_lossy(bytes);
            check_tag_str(&table, &tag, &mut found);
        }
    }
    Ok(found)
}

fn check_tag_str(table: &str, tag: &str, found: &mut Vec<String>) {
    if tag.len() > 128 {
        found.push(format!(
            "In table {table}: Tag ({tag}) has size greater than 127 characters."
        ));
        return;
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
    let rows = statement.query_map([], |row| Ok(value_as_game_text(row.get_ref(0)?)))?;
    let mut found = Vec::new();
    for row in rows {
        found.extend(row?);
    }
    Ok(found)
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
