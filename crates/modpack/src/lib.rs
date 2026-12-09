//! The Modpack's database engine.
//!
//! The Modpack install mode generates a DLC folder in which the game finds, instead of the
//! mods themselves, two XML dumps of the *merged* databases: every mod's `.sql` and `.xml`
//! update applied, in activation order, on top of the game's own merged vanilla bases
//! (`cache/Civ5DebugDatabase.db` and `cache/Localization-Merged.db`). This crate does exactly
//! that part - copy the bases into scratch, apply the updates, dump both databases - and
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

/// The steps that take a new copy of the game's data, said with a failing file of an installed mod.
pub use apply::FRESH_BASE_STEPS;
mod alter;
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

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    BoundaryError, CacheState, LocalizedText, MergeReport, ModRegistration, ModTick,
    ModpackAssembler, ModpackDatabaseJob, ProgressReporter, TicksWritten,
};
use rusqlite::Connection;

/// The real modpack assembler: rusqlite against copies of the game's own databases.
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

        let gameplay_copy = job.scratch_dir.join("gameplay.db");
        let text_copy = job.scratch_dir.join("localization.db");
        // The installed mods' updates come first and nobody's; the player's mods after them.
        let installed = (0..job.updates.len())
            .take_while(|&at| job.owners.get(at).is_none_or(Option::is_none))
            .count();
        let key = job.kept.as_ref().and_then(|_| kept::key(job, installed));
        let restored = match (&job.kept, &key) {
            (Some(dir), Some(key)) => kept::restore(dir, key, &gameplay_copy, &text_copy),
            _ => None,
        };
        if restored.is_none() {
            prepare_scratch_copy(&job.gameplay_base, &gameplay_copy)?;
            prepare_scratch_copy(&job.text_base, &text_copy)?;
        }

        let mut gameplay = open_scratch(&gameplay_copy)?;
        let mut text = open_scratch(&text_copy)?;

        // The game runs mod SQL against a gameplay connection with the localization
        // database attached, and Vox Populi leans on it: whole .sql files write
        // `Language_*` tables directly (CoreDiplomacyResponseTextChanges.sql and friends).
        // An unqualified table name that is not in `main` resolves to the attached
        // database, so those writes land in the localization copy - while an unqualified
        // CREATE TABLE still lands in `main`, exactly as it does in the game.
        attach_text(&gameplay, &text_copy)?;

        let reporter = apply::Reporter {
            progress,
            stage: job.stage,
        };
        let (base_problems, first) = match restored {
            Some(base_problems) => {
                progress.report(
                    job.stage,
                    "The data of what the launcher installs is as in the last build, so it is \
                     not merged again.",
                );
                (base_problems, installed)
            }
            None => {
                // What the game drops before it activates the mods: a DLC one of them blocks.
                for withdrawn in &job.withdrawn {
                    apply::withdraw(withdrawn, &gameplay, &text, &reporter)?;
                }
                // The game's vanilla data already fails its own validation, so the copies are
                // checked before the first update too, and only the difference is reported.
                let base_problems = validate::problems(&gameplay).map_err(validation_error)?;
                for update in &job.updates[..installed] {
                    apply::apply_update(update, None, &mut gameplay, &mut text, &reporter, None)?;
                }
                if let (Some(dir), Some(key)) = (&job.kept, &key) {
                    kept::keep(dir, key, &gameplay_copy, &text_copy, &base_problems);
                }
                (base_problems, installed)
            }
        };

        // What the player's mods write: the values two of them both change, and whose the rows
        // are that the validation finds broken. Watched only when the player has a mod in it,
        // so a merge of the installed mods alone runs as it always did.
        let watch = if job.owners.iter().any(Option::is_some) {
            Some(watch::Watch::start(&gameplay).map_err(validation_error)?)
        } else {
            None
        };
        for (index, update) in job.updates.iter().enumerate().skip(first) {
            let owner = job.owners.get(index).and_then(Option::as_deref);
            if let Some(watch) = &watch {
                watch.set_owner(&gameplay, owner).map_err(validation_error)?;
            }
            let watched = watch.as_ref().filter(|_| owner.is_some());
            apply::apply_update(update, owner, &mut gameplay, &mut text, &reporter, watched)?;
        }
        let overwritten = match &watch {
            Some(watch) => {
                watch.set_owner(&gameplay, None).map_err(validation_error)?;
                watch::overwritten(&gameplay).map_err(validation_error)?
            }
            None => Vec::new(),
        };
        // What the pack's DLL would do at load, so the dump already holds it.
        if let Some(post) = &job.post_processing {
            progress.report(job.stage, "Changing the data as the game DLL does when it loads.");
            postprocess::apply(&gameplay, post).map_err(validation_error)?;
        }

        // From here both databases are only read: the text is dumped on a thread of its own,
        // while the gameplay database is checked and dumped.
        let (gameplay_done, text_done) = std::thread::scope(|scope| {
            let text_done = scope.spawn(move || {
                dump::dump_text(&text, &job.text_dump)?;
                added_texts(&text, &job.text_base, &job.text_tags)
            });
            let gameplay_done = (|| {
                let merged_problems = validate::problems(&gameplay).map_err(validation_error)?;
                let validation = validate::added(&base_problems, merged_problems);
                let written_by = if watch.is_some() {
                    watch::written_by(&gameplay, &validation).map_err(validation_error)?
                } else {
                    vec![Vec::new(); validation.len()]
                };
                dump::dump_gameplay(&gameplay, &job.gameplay_dump)?;
                if let Some(audio) = &job.audio {
                    audio::write(&gameplay, audio)?;
                }
                Ok::<_, BoundaryError>((validation, written_by))
            })();
            let text_done = text_done.join().unwrap_or_else(|_| {
                Err(BoundaryError::new(
                    "Could not write the modpack data. Try again, and report it if it keeps \
                     happening.",
                    "the text dump's thread stopped",
                ))
            });
            (gameplay_done, text_done)
        });
        let (validation, written_by) = gameplay_done?;
        let added_texts = text_done?;
        Ok(MergeReport {
            added_texts,
            validation,
            written_by,
            overwritten,
        })
    }

    fn read_mod_ticks(&self, mods_database: &Path) -> Result<Option<Vec<ModTick>>, BoundaryError> {
        ticks::read(mods_database)
    }

    fn write_mod_ticks(
        &self,
        mods_database: &Path,
        ticked: &[ModRegistration],
    ) -> Result<TicksWritten, BoundaryError> {
        ticks::write(mods_database, ticked)
    }
}

/// Of `tags`, the strings in the merged localization database that its base does not have,
/// language by language in the dump's order, then by tag. Read through the same
/// `Language_*` tables the dump reads, so what is returned is what the dump carries.
fn added_texts(
    merged: &Connection,
    base: &Path,
    tags: &[String],
) -> Result<Vec<LocalizedText>, BoundaryError> {
    let failure = |detail: String| {
        BoundaryError::new(
            "Could not read the merged text of the modpack. Try again, and report it if it \
             keeps happening.",
            detail,
        )
    };
    let mut found = Vec::new();
    if tags.is_empty() {
        return Ok(found);
    }
    let base = Connection::open_with_flags(base, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| failure(format!("open {}: {error}", base.display())))?;
    for language in dump::LANGUAGES {
        let table = format!("Language_{language}");
        if !dump::table_exists(merged, &table).map_err(failure)? {
            continue;
        }
        let in_base = dump::table_exists(&base, &table).map_err(failure)?;
        let query = format!("SELECT Text FROM \"{table}\" WHERE Tag = ?1");
        let mut sorted: Vec<&String> = tags.iter().collect();
        sorted.sort_unstable();
        for tag in sorted {
            let text = |conn: &Connection| -> Result<Option<String>, BoundaryError> {
                match conn.query_row(&query, [tag], |row| row.get::<_, Option<String>>(0)) {
                    Ok(text) => Ok(text),
                    Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                    Err(error) => Err(failure(format!("{table} {tag}: {error}"))),
                }
            };
            let Some(merged_text) = text(merged)? else {
                continue;
            };
            if in_base && text(&base)?.is_some() {
                continue;
            }
            found.push(LocalizedText {
                language: (*language).to_owned(),
                tag: tag.clone(),
                text: merged_text,
            });
        }
    }
    Ok(found)
}

/// Attach the localization scratch copy to the gameplay connection, under the name the
/// merge uses nowhere else - mods address the tables unqualified, never the schema.
fn attach_text(gameplay: &Connection, text_copy: &Path) -> Result<(), BoundaryError> {
    // The attached copy is tuned as the gameplay one is: a pragma names one schema, and left
    // at the defaults, each of the thousands of text statements a .sql file runs on its own
    // wrote a journal and waited for the disk - 15 of a 38 s build.
    gameplay
        .execute(
            "ATTACH DATABASE ?1 AS localization",
            [text_copy.to_string_lossy().as_ref()],
        )
        .and_then(|_| {
            gameplay.execute_batch(
                "PRAGMA localization.journal_mode = MEMORY; PRAGMA localization.synchronous = OFF; \
                 PRAGMA localization.cache_size = -262144; PRAGMA localization.mmap_size = 268435456;",
            )
        })
        .map_err(|error| {
            BoundaryError::new(
                "Could not open the files the modpack is built in. Check there is free disk \
                 space, then try again.",
                format!("attach {}: {error}", text_copy.display()),
            )
        })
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

/// Place a fresh copy of a base database at `dest`, burying any previous failed run.
///
/// The main file is simply overwritten, but a stale rollback journal or WAL next to it would
/// make SQLite "recover" the fresh copy into garbage - those are deleted first.
pub(crate) fn prepare_scratch_copy(base: &Path, dest: &Path) -> Result<(), BoundaryError> {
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
    fs::copy(base, dest).map_err(|error| {
        scratch_error(
            format!("copy {} to {}", base.display(), dest.display()),
            &error,
        )
    })?;
    Ok(())
}

/// Open a scratch copy read-write, tuned for a merge whose durability does not matter: the
/// copy is thrown away on any failure, so the journal lives in memory and syncs are off.
fn open_scratch(path: &Path) -> Result<Connection, BoundaryError> {
    let failure = |detail: String| {
        BoundaryError::new(
            "Could not open the files the modpack is built in. Check there is free disk space, \
             then try again.",
            detail,
        )
    };
    let conn = Connection::open(path)
        .map_err(|error| failure(format!("open {}: {error}", path.display())))?;
    conn.pragma_update(None, "journal_mode", "MEMORY")
        .and_then(|()| conn.pragma_update(None, "synchronous", "OFF"))
        // The value watch's bookkeeping and triggers live in `temp`: in memory, not a file.
        .and_then(|()| conn.pragma_update(None, "temp_store", "MEMORY"))
        // The whole database in SQLite's own cache - 2 MB by default, against 50 - and read
        // through a mapping of the file, not a copy per page.
        .and_then(|()| conn.pragma_update(None, "cache_size", -262_144))
        .and_then(|()| conn.pragma_update(None, "mmap_size", 268_435_456))
        // Match the game's 2010-era SQLite, which the Community Patch's SQL is written
        // against. Its tables carry *dangling* `REFERENCES Language_en_US` clauses by
        // design - text lives in the other database - and the game neither enforces
        // foreign keys nor re-validates the schema on ALTER TABLE RENAME. The bundled
        // modern SQLite does both by default (rusqlite builds with foreign keys ON),
        // and either one aborts VP's FixTypeConstraints.sql rebuild pattern
        // (CREATE _FIX / INSERT / DROP / RENAME) with "no such table: Language_en_US".
        .and_then(|()| conn.pragma_update(None, "foreign_keys", "OFF"))
        .and_then(|()| conn.pragma_update(None, "legacy_alter_table", "ON"))
        .map_err(|error| failure(format!("tune {}: {error}", path.display())))?;
    // Room for every statement shape the merge repeats - one per table and operation.
    conn.set_prepared_statement_cache_capacity(1024);
    Ok(conn)
}
