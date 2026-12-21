//! The Modpack's database engine.
//!
//! The Modpack install mode generates a DLC folder in which the game finds, instead of the
//! mods themselves, two XML dumps of the *merged* databases: every mod's `.sql` and `.xml`
//! update applied, in activation order, on top of the game's own merged vanilla bases
//! (`cache/Civ5DebugDatabase.db` and `cache/Localization-Merged.db`). This crate does exactly
//! that part - load the bases into memory, apply the updates, dump both databases - and
//! nothing else; the Core stages every plain file of the Modpack itself.
//!
//! The dump format is not ours to design. The in-game "Modpack Maker for VP" Lua
//! (`ModpackMaker.lua`, azum4roll) already produces dumps the game demonstrably loads, so
//! [`dump`] replicates its output byte for byte - including its quirks, like the blank lines
//! its line-buffered writer leaves behind. See that module for the details.
//!
//! It is a separate crate from the Core for one reason: the Core has no dependencies and must
//! keep having none, while this needs a SQLite engine and an XML parser. The Core consumes it
//! through the [`ModpackAssembler`] boundary. Nothing here depends on egui either.

// Everything in this crate is reachable from the UI, so nothing may panic.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unreachable,
    clippy::unimplemented,
    reason = "rule 9: a panic leaves the player's game in an unknown state; return a typed error"
)]
#![deny(
    unsafe_code,
    clippy::undocumented_unsafe_blocks,
    reason = "rule 18: `unsafe` only in a platform adapter, under #[expect(unsafe_code)] and a // SAFETY: comment"
)]

/// The steps that take a new copy of the game data, said with a copy that holds the Community
/// Patch already.
pub use apply::FRESH_BASE_STEPS;
mod apply;
mod audio;
mod cache;
mod digest;
mod dump;
mod gamedata;
mod kept;
mod postprocess;
mod ticks;
mod validate;
mod watch;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use civ5vp_core::{
    BoundaryError, CacheState, FailedUpdate, MergeReport, ModRegistration, ModTick,
    ModpackAssembler, ModpackDatabaseJob, ModsTableRow, ModsUnticked, ProgressReporter,
    TicksWritten,
};
use rusqlite::{Connection, MAIN_DB, OpenFlags};

/// The real modpack assembler: rusqlite in-memory against copies of the game's own databases.
///
/// Stateless - every call carries its paths in. Construct one and hand it to the Core.
pub struct SqliteModpackAssembler;

impl SqliteModpackAssembler {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SqliteModpackAssembler {
    fn default() -> Self {
        Self::new()
    }
}

impl ModpackAssembler for SqliteModpackAssembler {
    fn cache_state(&self, gameplay_db: &Path) -> Result<CacheState, BoundaryError> {
        cache::cache_state(gameplay_db)
    }

    fn table_digests(&self, database: &Path) -> Result<Vec<(String, String)>, BoundaryError> {
        digest::table_digests(database)
    }

    fn merge_and_dump(
        &self,
        job: &ModpackDatabaseJob,
        progress: &ProgressReporter,
    ) -> Result<MergeReport, BoundaryError> {
        fs::create_dir_all(&job.scratch_dir).map_err(|error| {
            scratch_error(
                format!("create scratch directory {}", job.scratch_dir.display()),
                &error,
            )
        })?;

        let reporter = apply::Reporter {
            progress,
            stage: job.stage,
        };
        let mut table_cache = apply::TableCache::default();
        let watching = job.owners.iter().any(Option::is_some);
        let mut watcher = watch::Watcher::new();

        // The installed mods' updates come first and nobody's; the player's mods after them.
        // While the bases, withdrawn DLCs, installed updates, and launcher binary are unchanged,
        // restore the serialized post-installed databases straight into memory instead of
        // re-applying all 400+ files and base validation.
        let installed = (0..job.updates.len())
            .take_while(|&at| job.owners.get(at).is_none_or(Option::is_none))
            .count();
        let kept_key = job.kept.as_ref().and_then(|_| kept::key(job, installed));
        let restored = match (&job.kept, &kept_key) {
            (Some(dir), Some(key)) => kept::restore(dir, key),
            _ => None,
        };

        let merged_installed = match restored {
            Some((kept_gameplay, kept_text, base_problems)) => {
                let conn = open_in_memory_bases(&kept_gameplay, &kept_text)?;
                progress.report(
                    job.stage,
                    "The data of what the launcher installs is as in the last build, so it is \
                     not merged again.",
                );
                let base_present_texts =
                    existing_base_texts_from_file(&job.text_base, &job.text_tags)?;
                // Their data is kept only where none of their files failed: nothing to say.
                (conn, base_present_texts, base_problems, Vec::new(), None)
            }
            None => {
                // Load both base databases directly into a single in-memory SQLite connection:
                // `main` holds gameplay, `localization` holds text. Zero scratch file copying,
                // zero cross-connection page-cache invalidation, and zero journaling/fsync I/O.
                let conn = open_in_memory_bases(&job.gameplay_base, &job.text_base)?;
                cache::refuse_a_base_with_the_community_patch(&conn)?;

                // Record which requested map-script text tags already exist in the pristine base
                // so `added_texts` never has to re-open the 49 MB `text_base` file at the end.
                let base_present_texts = existing_base_texts(&conn, &job.text_tags)?;

                // What the game drops before it activates the mods: a DLC one of them blocks.
                let mut withdrew_localization = false;
                if !job.withdrawn.is_empty() {
                    conn.execute_batch("BEGIN")
                        .map_err(|error| open_error(format!("begin withdraw: {error}")))?;
                    for withdrawn in &job.withdrawn {
                        if apply::withdraw(withdrawn, &conn, &mut table_cache, &reporter)? {
                            withdrew_localization = true;
                        }
                    }
                    conn.execute_batch("COMMIT")
                        .map_err(|error| open_error(format!("commit withdraw: {error}")))?;
                }

                // The game's vanilla data already fails its own validation, so the bases are
                // checked before the first update too, and only the difference is reported.
                // When `withdraw` did not modify `localization`, run base validation on a
                // background thread over an owned (~3 MB) base snapshot + read-only `text_base`
                // so applying the installed mods starts immediately with zero blocking.
                let (base_problems, installed_failed) = if !withdrew_localization {
                    // Copy serialized base bytes into an owned `Vec<u8>` so they are detached
                    // from `conn`'s live memdb buffer before updates mutate `conn`.
                    let base_gameplay_bytes: Vec<u8> = conn
                        .serialize(MAIN_DB)
                        .map_err(|error| open_error(format!("serialize base gameplay: {error}")))?
                        .to_vec();
                    let text_base_path = &job.text_base;

                    let (base_res, apply_res) = std::thread::scope(|scope| {
                        let base_bytes = base_gameplay_bytes.as_slice();
                        let base_handle = scope
                            .spawn(move || -> Result<Vec<String>, BoundaryError> {
                                validate_base_snapshot(base_bytes, text_base_path)
                            });
                        let apply_res = apply_updates_range(
                            job,
                            0..installed,
                            &conn,
                            false,
                            &mut watcher,
                            &mut table_cache,
                            &reporter,
                        );
                        let base_res = base_handle.join().unwrap_or_else(|_| {
                            Err(validation_error(
                                "base validation thread panicked".to_owned(),
                            ))
                        });
                        (base_res, apply_res)
                    });
                    let installed_failed = apply_res?;
                    (base_res?, installed_failed)
                } else {
                    let base_problems = validate::problems(&conn).map_err(validation_error)?;
                    let installed_failed = apply_updates_range(
                        job,
                        0..installed,
                        &conn,
                        false,
                        &mut watcher,
                        &mut table_cache,
                        &reporter,
                    )?;
                    (base_problems, installed_failed)
                };

                // Snapshot the post-installed databases into owned buffers so persisting the
                // checkpoint to disk runs asynchronously in the background while extra mods,
                // post-processing, validation, and XML dumps proceed without waiting. Not where
                // a file of the installed mods failed: a build from the checkpoint would not say
                // so, and the next build would merge from the start all the same.
                let pending_save = if let (Some(dir), Some(key), true) =
                    (&job.kept, &kept_key, installed_failed.is_empty())
                {
                    let kept_gp = conn
                        .serialize(MAIN_DB)
                        .map_err(|error| open_error(format!("serialize kept gameplay: {error}")))?
                        .to_vec();
                    let kept_loc = conn
                        .serialize(c"localization")
                        .map_err(|error| {
                            open_error(format!("serialize kept localization: {error}"))
                        })?
                        .to_vec();
                    Some((dir.as_path(), key.as_str(), kept_gp, kept_loc))
                } else {
                    None
                };

                (conn, base_present_texts, base_problems, installed_failed, pending_save)
            }
        };
        let (conn, base_present_texts, base_problems, installed_failed, pending_save) =
            merged_installed;

        std::thread::scope(|outer| -> Result<MergeReport, BoundaryError> {
            if let Some((dir, key, kept_gp, kept_loc)) = pending_save {
                let problems_ref = &base_problems;
                outer.spawn(move || {
                    kept::save_bytes(dir, key, &kept_gp, &kept_loc, problems_ref);
                });
            }

            let mut failed = installed_failed;
            failed.extend(apply_updates_range(
                job,
                installed..job.updates.len(),
                &conn,
                watching,
                &mut watcher,
                &mut table_cache,
                &reporter,
            )?);

            let overwritten = if watching {
                watcher.detach(&conn);
                watcher.overwritten(&conn).map_err(validation_error)?
            } else {
                Vec::new()
            };

            // What the pack's DLL would do at load, so the dump already holds it.
            if let Some(post) = &job.post_processing {
                progress.report(
                    job.stage,
                    "Changing the data as the game DLL does when it loads.",
                );
                postprocess::apply(&conn, post, watching.then_some(&mut watcher))
                    .map_err(validation_error)?;
            }

            // `main` and `localization` are now final. Read audio rows on the already-open `conn`
            // (< 1 ms), serialize both databases zero-copy, and run gameplay XML dumping
            // (multi-threaded), localization XML dumping (multi-threaded), audio override +
            // scratch `gameplay.db` writes, and merged validation + `written_by` concurrently.
            let gameplay_tables = dump::gameplay_table_names(&conn)?;
            let prepared_audio = match &job.audio {
                Some(_) => Some(audio::read_entries(&conn)?),
                None => None,
            };
            let gameplay_data = conn
                .serialize(MAIN_DB)
                .map_err(|error| open_error(format!("serialize gameplay database: {error}")))?;
            let gameplay_bytes: &[u8] = &gameplay_data;
            let text_data = conn
                .serialize(c"localization")
                .map_err(|error| open_error(format!("serialize localization database: {error}")))?;
            let text_bytes: &[u8] = &text_data;

            let gameplay_copy = job.scratch_dir.join("gameplay.db");
            let (gameplay_res, text_res, side_res, main_res) = std::thread::scope(|scope| {
                let gameplay_handle = scope.spawn(|| {
                    dump::dump_gameplay_from_bytes(
                        gameplay_bytes,
                        &gameplay_tables,
                        &job.gameplay_dump,
                    )
                });
                let text_handle = scope.spawn(|| {
                    dump::dump_text_from_bytes(text_bytes, &job.text_dump, &job.text_tags)
                });
                let side_handle = scope.spawn(|| -> Result<(), BoundaryError> {
                    if let (Some(audio), Some(prepared)) = (&job.audio, &prepared_audio) {
                        audio::write_prepared(prepared, audio)?;
                    }
                    write_scratch_gameplay(&gameplay_copy, gameplay_bytes)
                });
                type ValidationPair = (Vec<String>, Vec<Vec<String>>);
                let main_res = (|| -> Result<ValidationPair, BoundaryError> {
                    let merged_problems = validate::problems(&conn).map_err(validation_error)?;
                    let validation = validate::added(&base_problems, merged_problems);
                    let written_by = if watching {
                        watcher
                            .written_by(&conn, &validation)
                            .map_err(validation_error)?
                    } else {
                        vec![Vec::new(); validation.len()]
                    };
                    Ok((validation, written_by))
                })();

                let gameplay_res = gameplay_handle.join().unwrap_or_else(|_| {
                    Err(open_error("gameplay dump thread panicked".to_owned()))
                });
                let text_res = text_handle
                    .join()
                    .unwrap_or_else(|_| Err(open_error("text dump thread panicked".to_owned())));
                let side_res = side_handle.join().unwrap_or_else(|_| {
                    Err(open_error("audio/scratch thread panicked".to_owned()))
                });
                (gameplay_res, text_res, side_res, main_res)
            });
            gameplay_res?;
            let candidates = text_res?;
            side_res?;
            let (validation, written_by) = main_res?;
            let added_texts = candidates
                .into_iter()
                .filter(|item| {
                    !base_present_texts.contains(&(item.language.as_str(), item.tag.as_str()))
                })
                .collect();

            Ok(MergeReport {
                added_texts,
                validation,
                written_by,
                overwritten,
                failed,
            })
        })
    }

    fn read_mod_ticks(&self, mods_database: &Path) -> Result<Option<Vec<ModTick>>, BoundaryError> {
        ticks::read(mods_database)
    }

    fn mods_table(&self, mods_database: &Path) -> Result<Option<Vec<ModsTableRow>>, BoundaryError> {
        ticks::mods_table(mods_database)
    }

    fn write_mod_ticks(
        &self,
        mods_database: &Path,
        ticked: &[ModRegistration],
    ) -> Result<TicksWritten, BoundaryError> {
        ticks::write(mods_database, ticked)
    }

    fn order_mod_ticks(&self, mods_database: &Path) -> Result<bool, BoundaryError> {
        ticks::order(mods_database)
    }

    fn untick_mods(
        &self,
        mods_database: &Path,
        held: &[String],
        kept: &[ModRegistration],
    ) -> Result<ModsUnticked, BoundaryError> {
        ticks::untick(mods_database, held, kept)
    }
}

/// Apply `job.updates[range]` in exact activation order while reading and XML-parsing files
/// ahead on worker threads so disk I/O and XML parsing overlap completely with SQLite execution.
/// Returns the files that failed, each applied as the game applies it (ADR-0046).
fn apply_updates_range(
    job: &ModpackDatabaseJob,
    range: Range<usize>,
    conn: &Connection,
    watching: bool,
    watcher: &mut watch::Watcher,
    table_cache: &mut apply::TableCache,
    reporter: &apply::Reporter<'_>,
) -> Result<Vec<FailedUpdate>, BoundaryError> {
    let start = range.start;
    let slice = &job.updates[range];
    let count = slice.len();
    let mut failed = Vec::new();
    if count == 0 {
        return Ok(failed);
    }
    let mut in_tx = false;
    let mut scratch = apply::SqlScratch::default();
    let mut pending_alters = apply::PendingAlters::default();

    let result = if count < 8 {
        let mut res = Ok(());
        for (offset, update) in slice.iter().enumerate() {
            let index = start + offset;
            let owner = job.owners.get(index).and_then(Option::as_deref);
            let prepared = apply::prepare_update(update);
            if watching
                && owner.is_some()
                && !pending_alters.is_empty()
                && let Err(err) = pending_alters
                    .flush(conn, table_cache)
                    .map_err(validation_error)
            {
                res = Err(err);
                break;
            }
            let snapshot = if watching {
                watcher
                    .begin_update(conn, &mut in_tx, owner)
                    .map_err(validation_error)?
            } else {
                None
            };
            match apply::apply_prepared(
                update,
                prepared,
                owner,
                conn,
                watching.then_some(&*watcher),
                &mut in_tx,
                table_cache,
                &mut pending_alters,
                &mut scratch,
                reporter,
            ) {
                Ok(failure) => failed.extend(failure),
                Err(err) => {
                    res = Err(err);
                    break;
                }
            }
            if watching
                && let Err(err) = watcher.end_update(conn, snapshot).map_err(validation_error)
            {
                res = Err(err);
                break;
            }
        }
        res
    } else {
        let worker_count = std::thread::available_parallelism()
            .map(|n| n.get().saturating_sub(1).clamp(1, 6))
            .unwrap_or(2)
            .min(count);
        let slots: Vec<(Mutex<Option<apply::PreparedUpdate>>, Condvar)> = (0..count)
            .map(|_| (Mutex::new(None), Condvar::new()))
            .collect();
        let next = AtomicUsize::new(0);
        let abort = AtomicBool::new(false);

        std::thread::scope(|scope| {
            for _ in 0..worker_count {
                scope.spawn(|| {
                    while !abort.load(Ordering::Relaxed) {
                        let offset = next.fetch_add(1, Ordering::Relaxed);
                        if offset >= count {
                            break;
                        }
                        // Whatever happens reading a file, its slot is filled: the merge
                        // waits for each one in turn.
                        let prepared = std::panic::catch_unwind(|| apply::prepare_update(&slice[offset]))
                            .unwrap_or_else(|_| apply::PreparedUpdate::Failed {
                                detail: "reading it failed unexpectedly".to_owned(),
                                reason: "it could not be read",
                            });
                        let (lock, cvar) = &slots[offset];
                        if let Ok(mut guard) = lock.lock() {
                            *guard = Some(prepared);
                            cvar.notify_one();
                        }
                    }
                });
            }

            let mut res = Ok(());
            for (offset, update) in slice.iter().enumerate() {
                let prepared = {
                    let (lock, cvar) = &slots[offset];
                    let mut guard = match lock.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    loop {
                        if let Some(item) = guard.take() {
                            break item;
                        }
                        guard = match cvar.wait(guard) {
                            Ok(g) => g,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                    }
                };
                let index = start + offset;
                let owner = job.owners.get(index).and_then(Option::as_deref);
                    if watching
                    && owner.is_some()
                        && !pending_alters.is_empty()
                    && let Err(err) = pending_alters
                        .flush(conn, table_cache)
                        .map_err(validation_error)
                {
                    abort.store(true, Ordering::Relaxed);
                    res = Err(err);
                    break;
                }
                let snapshot = if watching {
                    match watcher
                        .begin_update(conn, &mut in_tx, owner)
                        .map_err(validation_error)
                    {
                        Ok(snap) => snap,
                        Err(err) => {
                            abort.store(true, Ordering::Relaxed);
                            res = Err(err);
                            break;
                        }
                    }
                } else {
                    None
                };
                match apply::apply_prepared(
                    update,
                    prepared,
                    owner,
                    conn,
                    watching.then_some(&*watcher),
                    &mut in_tx,
                    table_cache,
                    &mut pending_alters,
                    &mut scratch,
                    reporter,
                ) {
                    Ok(failure) => failed.extend(failure),
                    Err(err) => {
                        abort.store(true, Ordering::Relaxed);
                        res = Err(err);
                        break;
                    }
                }
                if watching
                    && let Err(err) = watcher.end_update(conn, snapshot).map_err(validation_error)
                {
                    abort.store(true, Ordering::Relaxed);
                    res = Err(err);
                    break;
                }
            }
            res
        })
    };

    result?;
    pending_alters
        .flush(conn, table_cache)
        .map_err(validation_error)?;
    if in_tx {
        conn.execute_batch("COMMIT")
            .map_err(|error| open_error(format!("commit updates: {error}")))?;
    }
    Ok(failed)
}

/// Query the already-open in-memory `localization` base for which `(language, tag)` pairs in
/// `wanted_tags` already exist with a non-NULL `Text`.
fn existing_base_texts<'a>(
    conn: &Connection,
    wanted_tags: &'a [String],
) -> Result<BTreeSet<(&'static str, &'a str)>, BoundaryError> {
    existing_texts_in(conn, "localization", wanted_tags)
}

/// When restoring a post-VP checkpoint, check the pristine `text_base` directly (read-only)
/// for the small set of map-script `wanted_tags` so tags added by VP are still recognized as
/// newly added.
fn existing_base_texts_from_file<'a>(
    text_base: &Path,
    wanted_tags: &'a [String],
) -> Result<BTreeSet<(&'static str, &'a str)>, BoundaryError> {
    if wanted_tags.is_empty() {
        return Ok(BTreeSet::new());
    }
    let conn = Connection::open_with_flags(
        text_base,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| open_error(format!("open {} read-only: {error}", text_base.display())))?;
    existing_texts_in(&conn, "main", wanted_tags)
}

fn existing_texts_in<'a>(
    conn: &Connection,
    schema: &str,
    wanted_tags: &'a [String],
) -> Result<BTreeSet<(&'static str, &'a str)>, BoundaryError> {
    let mut present = BTreeSet::new();
    if wanted_tags.is_empty() {
        return Ok(present);
    }
    let failure = |detail: String| {
        BoundaryError::new(
            "Could not read the merged text of the modpack. Try again, and report it if it \
             keeps happening.",
            detail,
        )
    };
    for &language in &dump::LANGUAGES {
        let table = format!("Language_{language}");
        let exists = if schema == "localization" {
            dump::localization_table_exists(conn, &table).map_err(failure)?
        } else {
            dump::table_exists(conn, &table).map_err(failure)?
        };
        if !exists {
            continue;
        }
        let query = format!("SELECT Text FROM {schema}.\"{table}\" WHERE Tag = ?1");
        let mut stmt = conn
            .prepare(&query)
            .map_err(|error| failure(format!("prepare {table}: {error}")))?;
        for tag in wanted_tags {
            match stmt.query_row([tag], |row| row.get::<_, Option<String>>(0)) {
                Ok(Some(_)) => {
                    present.insert((language, tag.as_str()));
                }
                Ok(None) | Err(rusqlite::Error::QueryReturnedNoRows) => {}
                Err(error) => return Err(failure(format!("{table} {tag}: {error}"))),
            }
        }
    }
    Ok(present)
}

/// Open an in-memory connection holding `gameplay_base` in `main` and `text_base` in
/// `localization`, tuned for maximum merge throughput.
fn open_in_memory_bases(
    gameplay_base: &Path,
    text_base: &Path,
) -> Result<Connection, BoundaryError> {
    let mut conn = Connection::open_in_memory()
        .map_err(|error| open_error(format!("open in-memory merge database: {error}")))?;
    conn.execute_batch("ATTACH DATABASE ':memory:' AS localization;")
        .map_err(|error| open_error(format!("attach in-memory localization: {error}")))?;

    load_into_schema(&mut conn, MAIN_DB, gameplay_base)?;
    load_into_schema(&mut conn, c"localization", text_base)?;

    conn.execute_batch(
        "PRAGMA main.journal_mode = MEMORY;
         PRAGMA main.synchronous = OFF;
         PRAGMA main.temp_store = MEMORY;
         PRAGMA localization.journal_mode = MEMORY;
         PRAGMA localization.synchronous = OFF;
         PRAGMA foreign_keys = OFF;
         PRAGMA legacy_alter_table = ON;
         DROP TRIGGER IF EXISTS localization.ModText_Insert;
         DROP TRIGGER IF EXISTS localization.ModText_Update;
         DROP TRIGGER IF EXISTS localization.ModText_Delete;
         DROP INDEX IF EXISTS localization.LocalizedText_ByTag;",
    )
    .map_err(|error| open_error(format!("tune merge databases: {error}")))?;
    conn.set_prepared_statement_cache_capacity(2048);
    Ok(conn)
}

/// Run `validate::problems` on the pre-update gameplay bytes with `text_base` attached read-only.
fn validate_base_snapshot(
    gameplay_bytes: &[u8],
    text_base: &Path,
) -> Result<Vec<String>, BoundaryError> {
    let conn = dump::open_readonly_memory(gameplay_bytes)?;
    conn.execute_batch("PRAGMA query_only = ON;")
        .map_err(|error| validation_error(format!("set query_only on base validator: {error}")))?;
    let path_str = text_base.to_string_lossy();
    conn.execute("ATTACH DATABASE ?1 AS localization", [path_str.as_ref()])
        .map_err(|error| validation_error(format!("attach base localization: {error}")))?;
    validate::problems(&conn).map_err(validation_error)
}

fn load_into_schema<N: rusqlite::Name>(
    conn: &mut Connection,
    schema: N,
    source: &Path,
) -> Result<(), BoundaryError> {
    let file = File::open(source)
        .map_err(|error| scratch_error(format!("open {}", source.display()), &error))?;
    let meta = file
        .metadata()
        .map_err(|error| scratch_error(format!("stat {}", source.display()), &error))?;
    let len = usize::try_from(meta.len())
        .map_err(|_| open_error(format!("{} is too large to load", source.display())))?;
    if len == 0 {
        return Ok(());
    }
    conn.deserialize_read_exact(schema, file, len, false)
        .map_err(|error| open_error(format!("load {}: {error}", source.display())))
}

/// Persist the merged gameplay database to `dest` (removing any leftover SQLite sidecars).
fn write_scratch_gameplay(dest: &Path, bytes: &[u8]) -> Result<(), BoundaryError> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut sidecar = dest.as_os_str().to_owned();
        sidecar.push(suffix);
        let sidecar = PathBuf::from(sidecar);
        if let Err(error) = fs::remove_file(&sidecar)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(scratch_error(
                format!("remove leftover {}", sidecar.display()),
                &error,
            ));
        }
    }
    fs::write(dest, bytes)
        .map_err(|error| scratch_error(format!("write {}", dest.display()), &error))
}

fn open_error(detail: String) -> BoundaryError {
    BoundaryError::new(
        "Could not open the files the modpack is built in. Check there is free disk space, \
         then try again.",
        detail,
    )
}

fn validation_error(detail: String) -> BoundaryError {
    BoundaryError::new(
        "Could not check the modpack data the way the game does. Try again, and report it if \
         it keeps happening.",
        detail,
    )
}

fn scratch_error(action: String, error: &std::io::Error) -> BoundaryError {
    BoundaryError::new(
        "Could not prepare the files the modpack is built in. Check there is free disk space, \
         then try again.",
        format!("{action}: {error}"),
    )
}
