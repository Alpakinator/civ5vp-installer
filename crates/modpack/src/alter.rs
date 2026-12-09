//! A mod's `.sql` file, run as `execute_batch` runs it - with its runs of plain
//! `ALTER TABLE … ADD COLUMN` taken together.
//!
//! SQLite reloads the whole schema of a database after every `ADD COLUMN`, and the game's has
//! over a thousand tables and indexes: some 3 ms a statement. Vox Populi's `…TableChanges.sql`
//! files are nothing but `ADD COLUMN`s, 1067 of them, and took 4 of the merge's 7.5 s.
//!
//! So a run of them is run by SQLite itself, but in a scratch database holding only the tables
//! they change, where a reload costs nothing. What it leaves as each table's `CREATE TABLE` is
//! what the same statements leave in the real one - an `ADD COLUMN` changes nothing but that
//! text: rows written before it simply lack the column, and read its default. The new texts go
//! into the real schema together, and it is reloaded once.
//!
//! Only what that holds for is taken together: `ADD [COLUMN] name type [DEFAULT literal]
//! [REFERENCES table (column)]`, on a table of `main` that `temp` does not hide. `NOT NULL`,
//! `CHECK` and generated columns check the rows already there, which the scratch table has not
//! got, so they run as they are, as does anything else; so does a run the scratch database
//! refuses - and fails, or not, in the real one with the real error.

use rusqlite::Connection;
use rusqlite::fallible_iterator::FallibleIterator;

use crate::watch::Watch;

/// Run `sql` against `conn`, statement by statement as `execute_batch` would - in one
/// transaction where the file does not handle transactions itself: each of its statements
/// committing on its own wrote the pages it changed to the disk, 25 000 times a build.
///
/// With a `watch`, the file is a mod's, and each statement is run on its own, its written
/// tables watched before it runs.
pub(crate) fn execute(conn: &Connection, sql: &str, watch: Option<&Watch>) -> rusqlite::Result<()> {
    let spans = statements(sql);
    let handles_transactions = spans.iter().any(|&(start, end)| {
        words(&sql[start..end]).is_none_or(|words| {
            words.first().is_some_and(|first| {
                ["BEGIN", "COMMIT", "END", "ROLLBACK", "SAVEPOINT", "RELEASE"]
                    .iter()
                    .any(|keyword| first.eq_ignore_ascii_case(keyword))
            })
        })
    });
    if handles_transactions || !conn.is_autocommit() {
        return execute_statements(conn, sql, &spans, watch);
    }
    conn.execute_batch("SAVEPOINT civ5vp_file")?;
    execute_statements(conn, sql, &spans, watch)?;
    conn.execute_batch("RELEASE civ5vp_file")
}

fn execute_statements(
    conn: &Connection,
    sql: &str,
    spans: &[(usize, usize)],
    watch: Option<&Watch>,
) -> rusqlite::Result<()> {
    let mut pending: Vec<(&str, String)> = Vec::new();
    // The bytes from here on not yet run, which hold no plain ADD COLUMN.
    let mut plain_from: Option<usize> = None;
    for &(start, end) in spans {
        let text = &sql[start..end];
        if let Some((old, new)) = plain_rename(text) {
            add_columns(conn, &std::mem::take(&mut pending))?;
            if let Some(from) = plain_from.take() {
                run(conn, &sql[from..start], watch)?;
            }
            if !rename(conn, &old, &new)? {
                conn.execute_batch(text)?;
            }
            continue;
        }
        match plain_add_column(text) {
            Some(table) => {
                if let Some(from) = plain_from.take() {
                    run(conn, &sql[from..start], watch)?;
                }
                pending.push((text, table));
            }
            None => {
                add_columns(conn, &std::mem::take(&mut pending))?;
                plain_from.get_or_insert(start);
            }
        }
    }
    add_columns(conn, &pending)?;
    if let Some(from) = plain_from {
        run(conn, &sql[from..], watch)?;
    }
    Ok(())
}

/// `sql` run as `execute_batch` runs it - each statement compiled, then stepped once - with
/// the watch told of each before it steps.
fn run(conn: &Connection, sql: &str, watch: Option<&Watch>) -> rusqlite::Result<()> {
    let Some(watch) = watch else {
        return conn.execute_batch(sql);
    };
    let mut batch = rusqlite::Batch::new(conn, sql);
    while let Some(mut statement) = batch.next()? {
        watch.before_step(conn).map_err(|detail| {
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
                Some(detail),
            )
        })?;
        statement.raw_query().next()?;
    }
    Ok(())
}

/// The byte spans of `sql` cut after each `;` outside a quote or a comment. A trigger's body
/// is cut too: none of its parts is an `ALTER`, so the parts are run again as one.
fn statements(sql: &str) -> Vec<(usize, usize)> {
    let bytes = sql.as_bytes();
    let mut spans = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            quote @ (b'\'' | b'"' | b'`') => {
                at += 1;
                while at < bytes.len() {
                    if bytes[at] == quote {
                        // A doubled quote is one quote inside.
                        if bytes.get(at + 1) == Some(&quote) {
                            at += 2;
                            continue;
                        }
                        break;
                    }
                    at += 1;
                }
            }
            b'[' => {
                while at < bytes.len() && bytes[at] != b']' {
                    at += 1;
                }
            }
            b'-' if bytes.get(at + 1) == Some(&b'-') => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at += 2;
                while at < bytes.len() && !(bytes[at] == b'*' && bytes.get(at + 1) == Some(&b'/')) {
                    at += 1;
                }
                at += 1;
            }
            b';' => {
                spans.push((start, at + 1));
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    if start < bytes.len() {
        spans.push((start, bytes.len()));
    }
    spans
}

/// The words of `text` outside comments, a quoted string as one word with its quotes.
fn words(text: &str) -> Option<Vec<&str>> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte.is_ascii_whitespace() || byte == b';' {
            at += 1;
        } else if byte == b'-' && bytes.get(at + 1) == Some(&b'-') {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
        } else if byte == b'/' && bytes.get(at + 1) == Some(&b'*') {
            let end = text[at + 2..].find("*/")?;
            at += end + 4;
        } else if byte == b'\'' {
            let start = at;
            at += 1;
            loop {
                match bytes.get(at) {
                    None => return None,
                    Some(b'\'') if bytes.get(at + 1) == Some(&b'\'') => at += 2,
                    Some(b'\'') => break,
                    Some(_) => at += 1,
                }
            }
            at += 1;
            found.push(&text[start..at]);
        } else if matches!(byte, b'(' | b')' | b',') {
            found.push(&text[at..=at]);
            at += 1;
        } else if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'+') {
            let start = at;
            while at < bytes.len()
                && (bytes[at].is_ascii_alphanumeric() || matches!(bytes[at], b'_' | b'.' | b'-' | b'+'))
            {
                at += 1;
            }
            found.push(&text[start..at]);
        } else {
            // Anything else - a quoted name, an operator - is not the plain shape.
            return None;
        }
    }
    Some(found)
}

fn is_name(word: &str) -> bool {
    word.bytes().next().is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && word.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn is_literal(word: &str) -> bool {
    (word.starts_with('\'') && word.len() >= 2)
        || word.eq_ignore_ascii_case("NULL")
        || word.eq_ignore_ascii_case("TRUE")
        || word.eq_ignore_ascii_case("FALSE")
        || word.parse::<f64>().is_ok_and(f64::is_finite)
}

/// The table of a plain `ADD COLUMN` (see the module docs), or `None` for any other statement.
fn plain_add_column(text: &str) -> Option<String> {
    let words = words(text)?;
    let (table, mut tail) = match words.as_slice() {
        [alter, table_word, table, add, rest @ ..]
            if alter.eq_ignore_ascii_case("ALTER")
                && table_word.eq_ignore_ascii_case("TABLE")
                && add.eq_ignore_ascii_case("ADD")
                && is_name(table) =>
        {
            (*table, rest)
        }
        _ => return None,
    };
    if let [column_word, after @ ..] = tail
        && column_word.eq_ignore_ascii_case("COLUMN")
    {
        tail = after;
    }
    let [column, after @ ..] = tail else {
        return None;
    };
    if !is_name(column) {
        return None;
    }
    tail = after;
    // The type: plain words, and a `(n)` or `(n, m)` after them.
    while let [word, after @ ..] = tail
        && is_name(word)
        && !word.eq_ignore_ascii_case("DEFAULT")
        && !word.eq_ignore_ascii_case("REFERENCES")
    {
        if is_constraint_word(word) {
            return None;
        }
        tail = after;
    }
    if let ["(", size, ")", after @ ..] = tail
        && is_literal(size)
    {
        tail = after;
    } else if let ["(", size, ",", scale, ")", after @ ..] = tail
        && is_literal(size)
        && is_literal(scale)
    {
        tail = after;
    }
    if let [default, value, after @ ..] = tail
        && default.eq_ignore_ascii_case("DEFAULT")
        && is_literal(value)
    {
        tail = after;
    }
    if let [references, parent, "(", parent_column, ")", after @ ..] = tail
        && references.eq_ignore_ascii_case("REFERENCES")
        && is_name(parent)
        && is_name(parent_column)
    {
        tail = after;
    }
    tail.is_empty().then(|| table.to_owned())
}

/// A row of `sqlite_master`: type, name, table name and text.
type SchemaRow = (String, String, String, Option<String>);

/// The two names of `ALTER TABLE old RENAME TO new`, both plain, or `None`.
fn plain_rename(text: &str) -> Option<(String, String)> {
    match words(text)?.as_slice() {
        [alter, table_word, old, rename, to, new]
            if alter.eq_ignore_ascii_case("ALTER")
                && table_word.eq_ignore_ascii_case("TABLE")
                && rename.eq_ignore_ascii_case("RENAME")
                && to.eq_ignore_ascii_case("TO")
                && is_name(old)
                && is_name(new) =>
        {
            Some(((*old).to_owned(), (*new).to_owned()))
        }
        _ => None,
    }
}

/// `ALTER TABLE old RENAME TO new` the way [`add_columns_together`] adds columns: run by
/// SQLite in a scratch database holding the table, its indexes and its triggers, the rows it
/// leaves written back. `false`, with nothing changed, where that would not be the same.
///
/// The same where the merge runs as the game does - legacy `ALTER TABLE`, foreign keys off -
/// for then a rename rewrites the schema rows of the table and nothing else: no view, no
/// other table's `REFERENCES`, no other table's trigger. Each rename otherwise parsed every
/// statement of the schema, a thousand of them, then read it all again: 12 ms.
fn rename(conn: &Connection, old: &str, new: &str) -> rusqlite::Result<bool> {
    let flag = |pragma: &str| conn.query_row(&format!("PRAGMA {pragma}"), [], |row| row.get::<_, i64>(0));
    if flag("legacy_alter_table")? != 1 || flag("foreign_keys")? != 0 {
        return Ok(false);
    }
    let count = |query: &str, name: &str| -> rusqlite::Result<i64> {
        conn.prepare_cached(query)?.query_row([name], |row| row.get(0))
    };
    // Nothing of `temp` a rename would rewrite, no clash with the new name, and the old one a
    // plain table of `main`. (`sqlite_stat1` keeps the old name: a rename leaves it as it is.)
    if count("SELECT count(*) FROM temp.sqlite_master WHERE type IN ('view', 'trigger') OR name = ?1 COLLATE NOCASE", old)? > 0
        || count("SELECT count(*) FROM temp.sqlite_master WHERE name = ?1 COLLATE NOCASE", new)? > 0
        || count("SELECT count(*) FROM main.sqlite_master WHERE name = ?1 COLLATE NOCASE", new)? > 0
    {
        return Ok(false);
    }
    let rows: Vec<(String, String, Option<String>)> = conn
        .prepare_cached(
            "SELECT type, name, sql FROM main.sqlite_master              WHERE tbl_name = ?1 COLLATE NOCASE AND type IN ('table', 'index', 'trigger') ORDER BY rowid",
        )?
        .query_map([old], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let plain_table = rows.iter().filter(|(kind, ..)| kind == "table").count() == 1
        && rows.iter().any(|(kind, _, sql)| {
            kind == "table"
                && sql.as_deref().is_some_and(|sql| {
                    sql.trim_start().get(..12).is_some_and(|start| start.eq_ignore_ascii_case("CREATE TABLE"))
                })
        });
    let Some((_, table_name, _)) = rows.iter().find(|(kind, ..)| kind == "table").filter(|_| plain_table) else {
        return Ok(false);
    };

    let scratch = Connection::open_in_memory()?;
    scratch.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA legacy_alter_table = ON;")?;
    // The table first, its indexes and triggers after; an index of its own constraints
    // (no text) comes with the table.
    let mut ordered: Vec<&(String, String, Option<String>)> = rows.iter().filter(|(kind, ..)| kind == "table").collect();
    ordered.extend(rows.iter().filter(|(kind, ..)| kind != "table"));
    for (_, _, sql) in &ordered {
        if let Some(sql) = sql
            && scratch.execute_batch(sql).is_err()
        {
            return Ok(false);
        }
    }
    let schema = |db: &Connection| -> rusqlite::Result<Vec<SchemaRow>> {
        // Without the `sqlite_sequence` an AUTOINCREMENT table brings into the scratch one.
        db.prepare(
            "SELECT type, name, tbl_name, sql FROM sqlite_master \
             WHERE name <> 'sqlite_sequence' ORDER BY rowid",
        )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .collect()
    };
    let before = schema(&scratch)?;
    // Every row of the table's in the real schema, and only those, are in the scratch one.
    let same_rows = before.len() == rows.len()
        && rows.iter().all(|(kind, name, _)| before.iter().any(|(k, n, ..)| k == kind && n == name));
    if !same_rows || scratch.execute_batch(&format!("ALTER TABLE \"{old}\" RENAME TO \"{new}\"")).is_err() {
        return Ok(false);
    }
    let after = schema(&scratch)?;
    if after.len() != before.len() {
        return Ok(false);
    }

    let version: i64 = conn.query_row("PRAGMA main.schema_version", [], |row| row.get(0))?;
    conn.execute_batch("PRAGMA writable_schema = ON")?;
    let written = (|| {
        for ((kind, name, ..), (_, new_name, new_table, new_sql)) in before.iter().zip(&after) {
            conn.execute(
                "UPDATE main.sqlite_master SET name = ?1, tbl_name = ?2, sql = ?3 WHERE type = ?4 AND name = ?5",
                rusqlite::params![new_name, new_table, new_sql, kind, name],
            )?;
        }
        conn.execute_batch(&format!("PRAGMA main.schema_version = {}", version + 1))
    })();
    conn.execute_batch("PRAGMA writable_schema = RESET")?;
    written?;
    // As the rename itself does: the AUTOINCREMENT counter goes with the table.
    let sequence: i64 = conn.query_row(
        "SELECT count(*) FROM main.sqlite_master WHERE name = 'sqlite_sequence'",
        [],
        |row| row.get(0),
    )?;
    if sequence > 0 {
        conn.execute(
            "UPDATE main.sqlite_sequence SET name = ?1 WHERE name = ?2",
            [new, table_name.as_str()],
        )?;
    }
    Ok(true)
}

/// Words that start a constraint the rows already there are checked against, or one the
/// scratch database could not judge alike.
fn is_constraint_word(word: &str) -> bool {
    ["NOT", "NULL", "CHECK", "PRIMARY", "UNIQUE", "COLLATE", "GENERATED", "AS", "CONSTRAINT"]
        .iter()
        .any(|keyword| word.eq_ignore_ascii_case(keyword))
}

/// Run `statements`, each a plain `ADD COLUMN` on its table, in order.
fn add_columns(conn: &Connection, statements: &[(&str, String)]) -> rusqlite::Result<()> {
    match statements {
        [] => Ok(()),
        [(only, _)] => conn.execute_batch(only),
        _ => {
            if !add_columns_together(conn, statements)? {
                for (statement, _) in statements {
                    conn.execute_batch(statement)?;
                }
            }
            Ok(())
        }
    }
}

/// The run done in a scratch database and written back at once; `false`, with nothing changed,
/// where it cannot be: a table not plainly in `main`, or a statement the scratch one refuses.
fn add_columns_together(conn: &Connection, statements: &[(&str, String)]) -> rusqlite::Result<bool> {
    let mut tables: Vec<(String, String)> = Vec::new();
    for (_, table) in statements {
        if tables.iter().any(|(name, _)| name.eq_ignore_ascii_case(table)) {
            continue;
        }
        let hidden: i64 = conn
            .prepare_cached("SELECT count(*) FROM temp.sqlite_master WHERE name = ?1 COLLATE NOCASE")?
            .query_row([table], |row| row.get(0))?;
        if hidden > 0 {
            return Ok(false);
        }
        let found: Vec<(String, Option<String>)> = conn
            .prepare_cached(
                "SELECT name, sql FROM main.sqlite_master WHERE type = 'table' AND name = ?1 COLLATE NOCASE",
            )?
            .query_map([table], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let [(name, Some(sql))] = found.as_slice() else {
            return Ok(false);
        };
        if !sql.trim_start().get(..12).is_some_and(|start| start.eq_ignore_ascii_case("CREATE TABLE")) {
            return Ok(false);
        }
        tables.push((name.clone(), sql.clone()));
    }

    let scratch = Connection::open_in_memory()?;
    scratch.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA legacy_alter_table = ON;")?;
    for (_, sql) in &tables {
        if scratch.execute_batch(sql).is_err() {
            return Ok(false);
        }
    }
    for (statement, _) in statements {
        if scratch.execute_batch(statement).is_err() {
            return Ok(false);
        }
    }
    let mut changed = Vec::with_capacity(tables.len());
    for (name, _) in &tables {
        let sql: String = scratch.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get(0),
        )?;
        changed.push((name, sql));
    }

    // What `ADD COLUMN` itself does to the schema - a new text for the table, the schema's
    // version one up - once for the run. `RESET` reads the schema again.
    let version: i64 = conn.query_row("PRAGMA main.schema_version", [], |row| row.get(0))?;
    conn.execute_batch("PRAGMA writable_schema = ON")?;
    let written = (|| {
        for (name, sql) in &changed {
            conn.execute(
                "UPDATE main.sqlite_master SET sql = ?1 WHERE type = 'table' AND name = ?2",
                [sql.as_str(), name.as_str()],
            )?;
        }
        conn.execute_batch(&format!("PRAGMA main.schema_version = {}", version + 1))
    })();
    conn.execute_batch("PRAGMA writable_schema = RESET")?;
    written?;
    Ok(true)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::{execute, plain_add_column, statements};
    use rusqlite::Connection;

    /// Everything a schema and its rows are: what SQLite's own ALTER leaves must be what the
    /// runs taken together leave.
    fn state(conn: &Connection) -> Vec<String> {
        let mut found: Vec<String> = conn
            .prepare("SELECT type || '|' || name || '|' || tbl_name || '|' || COALESCE(sql, '') FROM sqlite_master ORDER BY type, name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for table in tables {
            let mut statement = conn.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid")).unwrap();
            let columns = statement.column_count();
            let rows = statement
                .query_map([], |row| {
                    (0..columns)
                        .map(|at| row.get::<_, rusqlite::types::Value>(at).map(|value| format!("{value:?}")))
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap();
            for row in rows {
                found.push(format!("{table}: {}", row.unwrap().join(", ")));
            }
        }
        found
    }

    fn database() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF; PRAGMA legacy_alter_table = ON;
             CREATE TABLE Units (ID integer PRIMARY KEY AUTOINCREMENT, Type text UNIQUE, Cost integer, Combat integer REFERENCES Other(Type));
             CREATE INDEX UnitsByCost ON Units (Cost);
             CREATE TABLE Log (Type text);
             CREATE TRIGGER UnitsAdded AFTER INSERT ON Units BEGIN INSERT INTO Log VALUES (NEW.Type); END;
             CREATE TABLE Leaders (ID integer PRIMARY KEY AUTOINCREMENT, Type text UNIQUE NOT NULL, Boldness integer);
             CREATE VIEW Bold AS SELECT Type FROM Leaders WHERE Boldness > 5;
             INSERT INTO Units (Type, Cost) VALUES ('UNIT_A', 40), ('UNIT_B', 60);
             INSERT INTO Leaders (Type, Boldness) VALUES ('LEADER_A', 7);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn runs_taken_together_leave_what_sqlite_leaves() {
        let sql = "
            ALTER TABLE Units ADD Moves integer DEFAULT 2;
            ALTER TABLE Leaders ADD COLUMN Flavor text DEFAULT 'x';
            ALTER TABLE Units ADD Policy text REFERENCES Policies (Type);
            ALTER TABLE Units ADD Strong boolean DEFAULT true; -- a comment after
            UPDATE Units SET Moves = 3 WHERE Type = 'UNIT_B';
            INSERT INTO Units (Type, Cost) VALUES ('UNIT_C', 80);
            ALTER TABLE Units ADD Strength integer NOT NULL DEFAULT 1;
            CREATE TABLE Leaders_NEW (ID integer PRIMARY KEY AUTOINCREMENT, Type text UNIQUE, Boldness integer, Flavor text);
            INSERT INTO Leaders_NEW SELECT ID, Type, Boldness, Flavor FROM Leaders;
            DROP TABLE Leaders;
            ALTER TABLE Leaders_NEW RENAME TO Leaders;
            INSERT INTO Leaders (Type, Boldness) VALUES ('LEADER_B', 2);
            ALTER TABLE Units RENAME TO Units_Old;
            ALTER TABLE Units_Old RENAME TO Units;
            INSERT INTO Units (Type, Cost) VALUES ('UNIT_D', 90);
        ";
        let together = database();
        execute(&together, sql, None).unwrap();
        let alone = database();
        alone.execute_batch(sql).unwrap();
        assert_eq!(state(&together), state(&alone));
    }

    #[test]
    fn a_failing_alter_fails_as_sqlite_fails_it() {
        let sql = "ALTER TABLE Units ADD Cost integer; ALTER TABLE Units ADD Other integer;";
        let together = database();
        let alone = database();
        assert_eq!(
            execute(&together, sql, None).unwrap_err().to_string(),
            alone.execute_batch(sql).unwrap_err().to_string()
        );
        let rename = "ALTER TABLE Units RENAME TO Leaders;";
        assert_eq!(
            execute(&together, rename, None).unwrap_err().to_string(),
            alone.execute_batch(rename).unwrap_err().to_string()
        );
    }

    #[test]
    fn the_plain_shapes_are_taken_together_and_the_rest_run_alone() {
        for plain in [
            "ALTER TABLE HandicapInfos ADD StartingGold integer DEFAULT 0;",
            "\n-- a comment\nALTER TABLE Buildings ADD COLUMN PolicyType text REFERENCES Policies (Type);",
            "ALTER TABLE Units ADD Name varchar(64) DEFAULT 'x''y';",
            "ALTER TABLE Units ADD Flag boolean DEFAULT false",
            "ALTER TABLE Units ADD Value REAL DEFAULT -0.5;",
            "ALTER TABLE Units ADD Bare;",
        ] {
            assert!(plain_add_column(plain).is_some(), "{plain}");
        }
        for other in [
            "ALTER TABLE Units_FIX RENAME TO Units;",
            "ALTER TABLE Units ADD Strength integer NOT NULL DEFAULT 1;",
            "ALTER TABLE Units ADD Strength integer CHECK (Strength > 0);",
            "ALTER TABLE main.Units ADD Strength integer;",
            "ALTER TABLE Units ADD Strength integer DEFAULT (1 + 1);",
            "ALTER TABLE \"Units\" ADD Strength integer;",
            "UPDATE Units SET Cost = 1;",
            "ALTER TABLE Units ADD Strength integer UNIQUE;",
        ] {
            assert!(plain_add_column(other).is_none(), "{other}");
        }
    }

    #[test]
    fn statements_end_at_semicolons_outside_quotes_and_comments() {
        let sql = "A 'x;y' \"q;\"; -- c;\nB /* ; */; C";
        let parts: Vec<&str> = statements(sql).into_iter().map(|(start, end)| &sql[start..end]).collect();
        assert_eq!(parts, ["A 'x;y' \"q;\";", " -- c;\nB /* ; */;", " C"]);
    }
}
