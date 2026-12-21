//! Which mod changed which value: while a watched update runs, every value an UPDATE changes in
//! the gameplay database is recorded in memory with the mod it belongs to, so two of the player's
//! mods changing the same value can be told apart from two that only meet in a file name.
//!
//! SQLite's `update_hook` feeds row inserts, deletes and touched-update rowids straight into
//! Rust memory - zero temporary triggers on hundreds of tables, zero trigger-compilation overhead,
//! and zero temp-table I/O. Only when a watched update file actually executes a SQL `UPDATE` on
//! `main` do we diff those exact touched `(table, rowid)` rows against a fast in-memory
//! pre-update snapshot (~0.4 ms for a ~3.5 MB gameplay DB).
//!
//! Rows a watched update adds are recorded with a row-level sentinel column so [`Watcher::written_by`]
//! knows whose row Database Validation found broken. A row removed is recorded as nobody's, so a
//! row added later in its place is not attributed to the removed one's owner. A row whose rowid
//! changes during the DLL's `ID` renumbering carries its history along via [`Watcher::remap_rowids`].
//!
//! Three things the hook alone does not see, handled by an authorizer installed with it:
//! - a table emptied at once (`DELETE FROM T`), which SQLite clears without reporting its rows:
//!   the authorizer answers such a delete with "ignore", which makes SQLite delete row by row;
//! - a row whose id a mod's statement changes, which the hook reports only at its new id: a
//!   statement that sets an id column has a small temporary trigger put on its table, between
//!   its preparing and its running ([`Watcher::before_step`]), that tells the old id;
//! - a value a trigger of the game's data changes for a mod's rows: every watched file has a
//!   snapshot to compare with, not only one that says `UPDATE`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use civ5vp_core::OverwrittenValue;
use rusqlite::hooks::{Action, AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::fallible_iterator::FallibleIterator;
use rusqlite::{Connection, MAIN_DB};

/// Column sentinel for row-level events (insert by a watched mod, or delete by anyone).
const COL_ROW_EVENT: i32 = -1;
/// Owner sentinel for a removed row (clears previous ownership).
const OWNER_NONE: u32 = u32::MAX;

struct Change {
    table_id: u32,
    rid: i64,
    col_idx: i32,
    owner: u32,
    tombstone: bool,
}

#[derive(Default)]
struct State {
    current_owner: Option<u32>,
    owners: Vec<String>,
    owner_ids: BTreeMap<String, u32>,
    tables: Vec<String>,
    table_ids: BTreeMap<String, u32>,
    /// One-slot cache for the most recently seen table name to avoid repeated map lookups.
    last_table: (String, u32),
    changes: Vec<Change>,
    /// Per table_id: rowid -> indices into `changes` currently living at that rowid.
    by_row: Vec<BTreeMap<i64, Vec<usize>>>,
    /// `(table_id, rowid)` updated during the current watched file, in execution order.
    pending_updates: Vec<(u32, i64)>,
}

impl State {
    fn intern_owner(&mut self, owner: &str) -> u32 {
        if let Some(&id) = self.owner_ids.get(owner) {
            return id;
        }
        let id = self.owners.len() as u32;
        self.owners.push(owner.to_owned());
        self.owner_ids.insert(owner.to_owned(), id);
        id
    }

    fn lookup_table(&self, table: &str) -> Option<u32> {
        if !self.tables.is_empty() && self.last_table.0 == table {
            return Some(self.last_table.1);
        }
        self.table_ids.get(table).copied()
    }

    fn intern_table(&mut self, table: &str) -> u32 {
        if !self.tables.is_empty() && self.last_table.0 == table {
            return self.last_table.1;
        }
        if let Some(&id) = self.table_ids.get(table) {
            self.last_table.0.clear();
            self.last_table.0.push_str(table);
            self.last_table.1 = id;
            return id;
        }
        let id = self.tables.len() as u32;
        let owned = table.to_owned();
        self.tables.push(owned.clone());
        self.table_ids.insert(owned.clone(), id);
        self.by_row.push(BTreeMap::new());
        self.last_table = (owned, id);
        id
    }

    fn push_change(&mut self, table_id: u32, rid: i64, col_idx: i32, owner: u32) {
        let idx = self.changes.len();
        self.changes.push(Change {
            table_id,
            rid,
            col_idx,
            owner,
            tombstone: false,
        });
        self.by_row[table_id as usize]
            .entry(rid)
            .or_default()
            .push(idx);
    }

    fn move_rowid(&mut self, table_id: u32, old_rid: i64, new_rid: i64, drop_dest: bool) {
        let rows = &mut self.by_row[table_id as usize];
        if drop_dest && let Some(stale) = rows.remove(&new_rid) {
            for idx in stale {
                self.changes[idx].tombstone = true;
            }
        }
        if let Some(moved) = rows.remove(&old_rid) {
            for &idx in &moved {
                self.changes[idx].rid = new_rid;
            }
            rows.entry(new_rid).or_default().extend(moved);
        }
    }

    fn on_update(&mut self, action: Action, db: &str, table: &str, rowid: i64) {
        if db != "main" {
            return;
        }
        match action {
            Action::SQLITE_INSERT => {
                let Some(owner) = self.current_owner else {
                    return;
                };
                let table_id = self.intern_table(table);
                self.push_change(table_id, rowid, COL_ROW_EVENT, owner);
            }
            Action::SQLITE_DELETE => {
                let Some(table_id) = self.lookup_table(table) else {
                    return;
                };
                self.push_change(table_id, rowid, COL_ROW_EVENT, OWNER_NONE);
            }
            Action::SQLITE_UPDATE => {
                if self.current_owner.is_none() {
                    return;
                }
                let table_id = self.intern_table(table);
                self.pending_updates.push((table_id, rowid));
            }
            _ => {}
        }
    }
}

/// SQLite's `OLD.col IS NEW.col` equivalence on two `ValueRef`s.
fn sqlite_values_is(a: ValueRef<'_>, b: ValueRef<'_>) -> bool {
    match (a, b) {
        (ValueRef::Null, ValueRef::Null) => true,
        (ValueRef::Integer(x), ValueRef::Integer(y)) => x == y,
        (ValueRef::Real(x), ValueRef::Real(y)) => x == y,
        (ValueRef::Integer(i), ValueRef::Real(f)) | (ValueRef::Real(f), ValueRef::Integer(i)) => {
            int_equals_real(i, f)
        }
        (ValueRef::Text(x), ValueRef::Text(y)) => x == y,
        (ValueRef::Blob(x), ValueRef::Blob(y)) => x == y,
        _ => false,
    }
}

/// Exact SQLite numeric comparison between a 64-bit integer and an IEEE-754 f64.
fn int_equals_real(i: i64, f: f64) -> bool {
    if !f.is_finite() || f.fract() != 0.0 {
        return false;
    }
    const MIN_I64_F64: f64 = -9223372036854775808.0; // -2^63
    const MAX_I64_EXACT_NEXT: f64 = 9223372036854775808.0; // +2^63 (strictly > i64::MAX)
    if !(MIN_I64_F64..MAX_I64_EXACT_NEXT).contains(&f) {
        return false;
    }
    (f as i64) == i
}

/// Serialized `main` snapshot taken only before a watched update file that may run `UPDATE`.
pub(crate) struct UpdateSnapshot {
    bytes: Vec<u8>,
    owner_id: u32,
}

/// The temporary table the move triggers write each `(table, old id, new id)` to.
const MOVES_TABLE: &str = "civ5vp_moves";

/// What the watch had recorded at a moment: [`Watcher::forget_since`] goes back to it.
pub(crate) struct WatchMark {
    changes: usize,
    /// For a mark a whole file may be taken back to, the move triggers there were then.
    triggers: Option<TriggersMade>,
}

/// The tables with a move trigger, and the `(table, column)` pairs looked at for one.
type TriggersMade = (BTreeSet<String>, BTreeSet<(String, String)>);

/// Handle to the in-memory watch state attached to a gameplay SQLite connection.
pub(crate) struct Watcher {
    state: Arc<Mutex<State>>,
    hooked: bool,
    /// `(table, column)` pairs of `main` that statements prepared since the last look set: the
    /// authorizer's notes. Apart from `state`: the authorizer runs while statements are
    /// prepared, and the hook while they run, so neither waits for the other.
    set_columns: Arc<Mutex<BTreeSet<(String, String)>>>,
    /// The pairs looked at already, and the tables with a move trigger.
    looked_at: RefCell<BTreeSet<(String, String)>>,
    moving: RefCell<BTreeSet<String>>,
}

impl Watcher {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
            hooked: false,
            set_columns: Arc::new(Mutex::new(BTreeSet::new())),
            looked_at: RefCell::new(BTreeSet::new()),
            moving: RefCell::new(BTreeSet::new()),
        }
    }

    /// Between preparing a statement and running it: a move trigger on each table whose id
    /// column a statement prepared since the last call sets. Creating one changes the schema,
    /// so SQLite prepares the statement again, with the trigger, when it runs.
    pub(crate) fn before_step(&self, conn: &Connection) -> Result<(), String> {
        let set = {
            let Ok(mut set) = self.set_columns.lock() else {
                return Err("watch state mutex poisoned".to_owned());
            };
            if set.is_empty() {
                return Ok(());
            }
            std::mem::take(&mut *set)
        };
        for (table, column) in set {
            if self.moving.borrow().contains(&table) || !self.looked_at.borrow_mut().insert((table.clone(), column.clone())) {
                continue;
            }
            if !sets_row_id(conn, &table, &column)? {
                continue;
            }
            let number = self.moving.borrow().len();
            let literal = format!("'{}'", table.replace('\'', "''"));
            conn.execute_batch(&format!(
                "CREATE TEMP TABLE IF NOT EXISTS {MOVES_TABLE} (tbl TEXT NOT NULL, old INTEGER, new INTEGER);
                 CREATE TEMP TRIGGER civ5vp_moved_{number} AFTER UPDATE ON main.{quoted}
                 WHEN OLD.rowid IS NOT NEW.rowid
                 BEGIN INSERT INTO {MOVES_TABLE} VALUES ({literal}, OLD.rowid, NEW.rowid); END;",
                quoted = quote(&table),
            ))
            .map_err(|error| format!("watch the ids of {table}: {error}"))?;
            self.moving.borrow_mut().insert(table);
        }
        Ok(())
    }

    /// The rows the move triggers saw change id since the last call, in order.
    fn take_moves(&self, conn: &Connection) -> Result<Vec<(String, i64, i64)>, String> {
        if self.moving.borrow().is_empty() {
            return Ok(Vec::new());
        }
        let moves = conn
            .prepare_cached(&format!("SELECT tbl, old, new FROM temp.{MOVES_TABLE} ORDER BY rowid"))
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                    .and_then(Iterator::collect)
            })
            .map_err(|error| format!("read the watched id changes: {error}"))?;
        conn.execute_batch(&format!("DELETE FROM temp.{MOVES_TABLE}"))
            .map_err(|error| format!("clear the watched id changes: {error}"))?;
        Ok(moves)
    }

    /// Prepare to watch one update file. Installs SQLite's `update_hook` lazily on the first
    /// watched update, and takes an in-memory snapshot of `main` only when the update belongs
    /// to a watched mod AND may execute an `UPDATE` on a gameplay table.
    pub(crate) fn begin_update(
        &mut self,
        conn: &Connection,
        in_tx: &mut bool,
        owner: Option<&str>,
    ) -> Result<Option<UpdateSnapshot>, String> {
        let Some(name) = owner else {
            if let Ok(mut state) = self.state.lock() {
                state.current_owner = None;
                state.pending_updates.clear();
            }
            return Ok(None);
        };

        if !self.hooked {
            let state = Arc::clone(&self.state);
            conn.update_hook(Some(move |action: Action, db: &str, table: &str, rowid: i64| {
                if let Ok(mut guard) = state.lock() {
                    guard.on_update(action, db, table, rowid);
                }
            }));
            let set_columns = Arc::clone(&self.set_columns);
            let mut after_drop = false;
            conn.authorizer(Some(move |context: AuthContext<'_>| {
                let dropping = std::mem::replace(&mut after_drop, is_drop(&context.action));
                match context.action {
                    // A drop asks about deleting from its table or the schema too; "ignore"
                    // there would cancel the drop. Elsewhere it only stops SQLite emptying a
                    // table at once, past the hook.
                    AuthAction::Delete { table_name }
                        if !dropping && !is_schema_table(table_name) =>
                    {
                        Authorization::Ignore
                    }
                    AuthAction::Update { table_name, column_name }
                        if context.database_name == Some("main") =>
                    {
                        if let Ok(mut set) = set_columns.lock() {
                            set.insert((table_name.to_owned(), column_name.to_owned()));
                        }
                        Authorization::Allow
                    }
                    _ => Authorization::Allow,
                }
            }));
            // Statements prepared before have not met the authorizer.
            conn.flush_prepared_statement_cache();
            self.hooked = true;
        }

        let owner_id = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "watch state mutex poisoned".to_owned())?;
            let id = state.intern_owner(name);
            state.current_owner = Some(id);
            state.pending_updates.clear();
            id
        };

        // Any file may change values: by UPDATE, or by a trigger of the data for the rows it
        // adds. A snapshot of the gameplay data is a millisecond.
        if *in_tx {
            conn.execute_batch("COMMIT")
                .map_err(|error| format!("commit before watch snapshot: {error}"))?;
            *in_tx = false;
        }
        let data = conn
            .serialize(MAIN_DB)
            .map_err(|error| format!("snapshot gameplay for watch: {error}"))?;
        Ok(Some(UpdateSnapshot {
            bytes: data.to_vec(),
            owner_id,
        }))
    }

    /// Diff only the `(table, rowid)` rows actually touched by SQL `UPDATE` during the just-
    /// applied file against its pre-update snapshot.
    pub(crate) fn end_update(
        &mut self,
        conn: &Connection,
        snapshot: Option<UpdateSnapshot>,
    ) -> Result<(), String> {
        let moves = self.take_moves(conn)?;
        // Where each row that changed id during the file was before it.
        let mut came_from: BTreeMap<(u32, i64), i64> = BTreeMap::new();
        let pending = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "watch state mutex poisoned".to_owned())?;
            for (table, old, new) in moves {
                let table_id = state.intern_table(&table);
                state.move_rowid(table_id, old, new, true);
                let first = came_from.remove(&(table_id, old)).unwrap_or(old);
                came_from.insert((table_id, new), first);
            }
            std::mem::take(&mut state.pending_updates)
        };
        if pending.is_empty() {
            return Ok(());
        }
        let Some(snapshot) = snapshot else {
            return Ok(());
        };

        // Deduplicate `(table_id, rowid)` preserving order of first update.
        let mut seen: BTreeSet<(u32, i64)> = BTreeSet::new();
        let mut unique: Vec<(u32, i64)> = Vec::with_capacity(pending.len());
        for pair in pending {
            if seen.insert(pair) {
                unique.push(pair);
            }
        }

        let pre_conn = crate::dump::open_readonly_memory(&snapshot.bytes)
            .map_err(|error| error.detail().to_owned())?;

        // Snapshot table names so we don't hold the mutex while querying SQLite.
        let table_names: Vec<String> = {
            let state = self
                .state
                .lock()
                .map_err(|_| "watch state mutex poisoned".to_owned())?;
            state.tables.clone()
        };

        let mut detected: Vec<(u32, i64, i32)> = Vec::new();
        for (table_id, rid) in unique {
            let table = &table_names[table_id as usize];
            let sql = format!("SELECT * FROM main.{} WHERE rowid = ?1", quote(table));
            let Ok(mut pre_stmt) = pre_conn.prepare_cached(&sql) else {
                continue;
            };
            let Ok(mut cur_stmt) = conn.prepare_cached(&sql) else {
                continue;
            };
            let col_count = pre_stmt.column_count().min(cur_stmt.column_count());
            let before = came_from.get(&(table_id, rid)).copied().unwrap_or(rid);
            let Ok(mut pre_rows) = pre_stmt.query([before]) else {
                continue;
            };
            let Ok(Some(pre_row)) = pre_rows.next() else {
                // Row did not exist before this file (e.g. inserted then updated in same file).
                continue;
            };
            let Ok(mut cur_rows) = cur_stmt.query([rid]) else {
                continue;
            };
            let Ok(Some(cur_row)) = cur_rows.next() else {
                continue;
            };
            for col_idx in 0..col_count {
                let Ok(old_val) = pre_row.get_ref(col_idx) else {
                    continue;
                };
                let Ok(new_val) = cur_row.get_ref(col_idx) else {
                    continue;
                };
                if !sqlite_values_is(old_val, new_val) {
                    detected.push((table_id, rid, col_idx as i32));
                }
            }
        }

        if !detected.is_empty() {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "watch state mutex poisoned".to_owned())?;
            for (table_id, rid, col_idx) in detected {
                state.push_change(table_id, rid, col_idx, snapshot.owner_id);
            }
        }
        Ok(())
    }

    /// Detach the SQLite hook (e.g. before post-processing, which remaps IDs directly).
    pub(crate) fn detach(&mut self, conn: &Connection) {
        if self.hooked {
            conn.update_hook(None::<fn(Action, &str, &str, i64)>);
            conn.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
            self.hooked = false;
        }
        for number in 0..self.moving.borrow().len() {
            let _dropped = conn.execute_batch(&format!("DROP TRIGGER IF EXISTS temp.civ5vp_moved_{number}"));
        }
        self.moving.borrow_mut().clear();
        if let Ok(mut state) = self.state.lock() {
            state.current_owner = None;
            state.pending_updates.clear();
        }
    }

    /// Where the records stand before a file, for [`Self::forget_since`] when the file is
    /// taken back whole: the move triggers it makes go with it.
    pub(crate) fn mark(&self) -> WatchMark {
        WatchMark {
            triggers: Some((self.moving.borrow().clone(), self.looked_at.borrow().clone())),
            ..self.mark_rows()
        }
    }

    /// Where the records of rows stand before a statement, its triggers made already.
    fn mark_rows(&self) -> WatchMark {
        WatchMark {
            changes: self.state.lock().map_or(0, |state| state.changes.len()),
            triggers: None,
        }
    }

    /// Forget what was recorded since `mark`: SQLite took it back, with a failing statement or
    /// a file taken back whole (ADR-0046). A row recorded there no longer exists, and a row
    /// added later with its id is not the one recorded. Move triggers made since went with a
    /// file, so their tables are looked at again when a statement sets their ids next.
    pub(crate) fn forget_since(&self, mark: WatchMark) {
        if let Ok(mut state) = self.state.lock()
            && state.changes.len() > mark.changes
        {
            state.changes.truncate(mark.changes);
            for rows in &mut state.by_row {
                rows.retain(|_, indices| {
                    indices.retain(|&index| index < mark.changes);
                    !indices.is_empty()
                });
            }
        }
        if let Some((moving, looked_at)) = mark.triggers {
            *self.moving.borrow_mut() = moving;
            *self.looked_at.borrow_mut() = looked_at;
        }
    }

    /// Carry recorded row ownership along when post-processing renumbers a table's `ID`s.
    pub(crate) fn remap_rowids(&mut self, table: &str, moves: &[(i64, i64)]) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let Some(table_id) = state.lookup_table(table) else {
            return;
        };
        for &(old_rid, new_rid) in moves {
            state.move_rowid(table_id, old_rid, new_rid, true);
        }
    }

    /// Every value a later mod changed after an earlier, different one had: one entry per
    /// earlier mod and value, the value as the last mod left it. In the order the values were
    /// first changed.
    pub(crate) fn overwritten(&self, conn: &Connection) -> Result<Vec<OverwrittenValue>, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "watch state mutex poisoned".to_owned())?;
        if state.changes.is_empty() {
            return Ok(Vec::new());
        }

        let mut without_rowid: Vec<bool> = vec![false; state.tables.len()];
        let mut table_columns: Vec<Vec<String>> = vec![Vec::new(); state.tables.len()];
        for (tid, table) in state.tables.iter().enumerate() {
            without_rowid[tid] = is_without_rowid(conn, table)?;
            if !without_rowid[tid] {
                table_columns[tid] = columns_of(conn, table)?;
            }
        }

        let mut cells: Vec<((u32, i64, i32), Vec<u32>)> = Vec::new();
        let mut index: BTreeMap<(u32, i64, i32), usize> = BTreeMap::new();
        for change in &state.changes {
            if change.tombstone
                || change.col_idx == COL_ROW_EVENT
                || change.owner == OWNER_NONE
                || without_rowid[change.table_id as usize]
            {
                continue;
            }
            let key = (change.table_id, change.rid, change.col_idx);
            let at = *index.entry(key).or_insert_with(|| {
                cells.push((key, Vec::new()));
                cells.len() - 1
            });
            let owners = &mut cells[at].1;
            owners.retain(|earlier| *earlier != change.owner);
            owners.push(change.owner);
        }

        let mut naming_cache: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        let mut found = Vec::new();
        for ((table_id, row, col_idx), owners) in cells {
            let Some((&later, earlier)) = owners.split_last() else {
                continue;
            };
            if earlier.is_empty() {
                continue;
            }
            let table = &state.tables[table_id as usize];
            let Some(column) = table_columns[table_id as usize].get(col_idx as usize) else {
                continue;
            };
            let naming = naming_cache
                .entry(table_id)
                .or_insert_with(|| naming_columns(&table_columns[table_id as usize]));
            let label = row_label(conn, table, naming, row);
            let later_name = &state.owners[later as usize];
            for &earlier_id in earlier {
                found.push(OverwrittenValue {
                    earlier: state.owners[earlier_id as usize].clone(),
                    later: later_name.clone(),
                    table: table.clone(),
                    row: label.clone(),
                    column: column.clone(),
                });
            }
        }
        Ok(found)
    }

    /// For each line of the Database Validation, the watched mods that wrote what it is about,
    /// in the order their rows are: whoever last added the row or set its value.
    pub(crate) fn written_by(
        &self,
        conn: &Connection,
        lines: &[String],
    ) -> Result<Vec<Vec<String>>, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "watch state mutex poisoned".to_owned())?;
        if lines.is_empty() || state.changes.is_empty() {
            return Ok(vec![Vec::new(); lines.len()]);
        }

        let mut col_cache: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        let mut found = Vec::with_capacity(lines.len());
        for line in lines {
            let mut owners: Vec<String> = Vec::new();
            if let Some((table, column, value)) = crate::validate::subject(line)
                && let Some(table_id) = state.lookup_table(&table)
                && !is_without_rowid(conn, &table)?
            {
                let columns = match col_cache.get(&table_id) {
                    Some(cols) => cols,
                    None => {
                        let cols = columns_of(conn, &table)?;
                        col_cache.insert(table_id, cols);
                        &col_cache[&table_id]
                    }
                };
                let target_col = columns
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(&column))
                    .map(|idx| idx as i32);

                let rows: Vec<i64> = conn
                    .prepare_cached(&format!(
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

                let by_row = &state.by_row[table_id as usize];
                for rid in rows {
                    let Some(indices) = by_row.get(&rid) else {
                        continue;
                    };
                    let last = indices.iter().rev().find_map(|&idx| {
                        let ch = &state.changes[idx];
                        if ch.tombstone {
                            return None;
                        }
                        if ch.col_idx == COL_ROW_EVENT || Some(ch.col_idx) == target_col {
                            Some(ch.owner)
                        } else {
                            None
                        }
                    });
                    if let Some(owner_id) = last
                        && owner_id != OWNER_NONE
                    {
                        let name = &state.owners[owner_id as usize];
                        if !owners.contains(name) {
                            owners.push(name.clone());
                        }
                    }
                }
            }
            found.push(owners);
        }
        Ok(found)
    }
}

/// Run `sql` as `execute_batch` does, statement by statement, giving the watch its turn
/// between preparing each statement and running it. A statement that fails takes back what it
/// did, and the watch forgets what it saw it do.
pub(crate) fn execute(conn: &Connection, sql: &str, watch: Option<&Watcher>) -> Result<(), String> {
    let Some(watch) = watch.filter(|watch| watch.hooked) else {
        return conn.execute_batch(sql).map_err(|error| error.to_string());
    };
    let mut batch = rusqlite::Batch::new(conn, sql);
    while let Some(mut statement) = batch.next().map_err(|error| error.to_string())? {
        watch.before_step(conn)?;
        let mark = watch.mark_rows();
        if let Err(error) = statement.raw_query().next() {
            watch.forget_since(mark);
            return Err(error.to_string());
        }
    }
    Ok(())
}

fn is_drop(action: &AuthAction<'_>) -> bool {
    matches!(
        action,
        AuthAction::DropTable { .. }
            | AuthAction::DropTempTable { .. }
            | AuthAction::DropIndex { .. }
            | AuthAction::DropTempIndex { .. }
            | AuthAction::DropTrigger { .. }
            | AuthAction::DropTempTrigger { .. }
            | AuthAction::DropView { .. }
            | AuthAction::DropTempView { .. }
            | AuthAction::DropVtable { .. }
    )
}

fn is_schema_table(table: &str) -> bool {
    ["sqlite_master", "sqlite_temp_master", "sqlite_schema", "sqlite_temp_schema"]
        .iter()
        .any(|schema| table.eq_ignore_ascii_case(schema))
}

/// Whether setting `column` of `table` changes the row's id: it is the table's `INTEGER
/// PRIMARY KEY`, or one of the id's own names no column takes.
fn sets_row_id(conn: &Connection, table: &str, column: &str) -> Result<bool, String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA main.table_info({})", quote(table)))
        .map_err(|error| error.to_string())?;
    let columns: Vec<(String, String, i64)> = statement
        .query_map([], |row| Ok((row.get(1)?, row.get(2)?, row.get(5)?)))
        .and_then(Iterator::collect)
        .map_err(|error| error.to_string())?;
    if let Some((_, kind, key)) = columns.iter().find(|(name, _, _)| name.eq_ignore_ascii_case(column)) {
        let keys = columns.iter().filter(|(_, _, key)| *key > 0).count();
        return Ok(*key > 0 && keys == 1 && kind.eq_ignore_ascii_case("INTEGER") && !is_without_rowid(conn, table)?);
    }
    Ok(["rowid", "oid", "_rowid_"].iter().any(|name| column.eq_ignore_ascii_case(name)))
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn is_without_rowid(conn: &Connection, table: &str) -> Result<bool, String> {
    let sql: Option<String> = conn
        .prepare_cached(
            "SELECT sql FROM main.sqlite_master WHERE type = 'table' AND name = ?1",
        )
        .and_then(|mut stmt| stmt.query_row([table], |row| row.get(0)))
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(other),
        })
        .map_err(|error| error.to_string())?;
    Ok(sql.is_some_and(|sql| sql.to_ascii_uppercase().contains("WITHOUT ROWID")))
}

fn columns_of(conn: &Connection, table: &str) -> Result<Vec<String>, String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA main.table_info({})", quote(table)))
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| row.get(1))
        .and_then(Iterator::collect)
        .map_err(|error| error.to_string())
}

fn naming_columns(columns: &[String]) -> Vec<String> {
    if let Some(column) = columns.iter().find(|column| column.as_str() == "Type") {
        return vec![column.clone()];
    }
    let types: Vec<String> = columns
        .iter()
        .filter(|column| column.ends_with("Type"))
        .cloned()
        .collect();
    if !types.is_empty() {
        return types;
    }
    columns
        .iter()
        .filter(|column| column.as_str() == "ID")
        .cloned()
        .collect()
}

/// What a player would call the row: its `Type`, or the types it joins (`UNIT_SWORDSMAN,
/// FLAVOR_OFFENSE` for a `Unit_Flavors` row), else its `ID`, else its place.
fn row_label(conn: &Connection, table: &str, naming: &[String], row: i64) -> String {
    let parts: Vec<String> = naming
        .iter()
        .filter_map(|column| {
            conn.prepare_cached(&format!(
                "SELECT CAST({} AS TEXT) FROM main.{} WHERE rowid = ?1",
                quote(column),
                quote(table)
            ))
            .and_then(|mut stmt| stmt.query_row([row], |found| found.get::<_, Option<String>>(0)))
            .ok()
            .flatten()
        })
        .collect();
    if parts.is_empty() {
        format!("row {row}")
    } else {
        parts.join(", ")
    }
}
