//! The databases as the installed mods leave them, kept for the next merge.
//!
//! A merge applies the installed mods' updates first - Vox Populi's four hundred files - and
//! the player's own mods after them. The first part is the same from build to build until the
//! installed version changes, and it was nearly all of a build's merging. So the two databases
//! as it leaves them are kept, with the problems the base had, under a key of everything that
//! made them: the base databases, the DLC files taken out, every one of those updates by path
//! and content, and this very launcher. A merge whose key is the kept one starts from the kept
//! copies and applies only what comes after; any other key merges from the start, as always,
//! and keeps its own.
//!
//! Keeping is best effort: what cannot be kept is merged again next time.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::UNIX_EPOCH;

use civ5vp_core::ModpackDatabaseJob;
use sha2::{Digest, Sha256};

/// Raised when what is kept changes shape, so nothing kept before is read as it.
const FORMAT: &str = "civ5vp-kept 1";
const KEY_FILE: &str = "key.txt";
const PROBLEMS_FILE: &str = "problems.txt";
const GAMEPLAY_FILE: &str = "gameplay.db";
const TEXT_FILE: &str = "localization.db";

/// What made the databases after the first `count` updates, as one hash; `None` where any of
/// it cannot be read - nothing is kept or restored then.
pub(crate) fn key(job: &ModpackDatabaseJob, count: usize) -> Option<String> {
    let mut hash = Sha256::new();
    hash.update(FORMAT.as_bytes());
    // This launcher: a merge done by other code may differ. Any build of it changes the file.
    let exe = std::env::current_exe().ok()?;
    stamp(&mut hash, &exe)?;
    stamp(&mut hash, &job.gameplay_base)?;
    stamp(&mut hash, &job.text_base)?;
    for (kind, files) in [("withdrawn", &job.withdrawn[..]), ("update", &job.updates[..count])] {
        for file in files {
            hash.update(kind.as_bytes());
            hash.update(file.to_string_lossy().as_bytes());
            let bytes = fs::read(file).ok()?;
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(&bytes);
        }
    }
    Some(format!("{:x}", hash.finalize()))
}

/// A file by its path, length and time of writing: the bases are written once and never
/// changed, and the launcher by every build.
fn stamp(hash: &mut Sha256, file: &Path) -> Option<()> {
    let metadata = fs::metadata(file).ok()?;
    let written = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    hash.update(file.to_string_lossy().as_bytes());
    hash.update(metadata.len().to_le_bytes());
    hash.update(written.as_nanos().to_le_bytes());
    Some(())
}

/// The kept databases copied to `gameplay` and `text`, and the problems their base had - when
/// what is kept in `dir` is under `key`.
pub(crate) fn restore(dir: &Path, key: &str, gameplay: &Path, text: &Path) -> Option<Vec<String>> {
    if fs::read_to_string(dir.join(KEY_FILE)).ok()? != key {
        return None;
    }
    let problems = fs::read_to_string(dir.join(PROBLEMS_FILE)).ok()?;
    let (count, lines) = problems.split_once('\n')?;
    let count: usize = count.parse().ok()?;
    let problems: Vec<String> = lines.lines().map(str::to_owned).collect();
    if problems.len() != count {
        return None;
    }
    crate::prepare_scratch_copy(&dir.join(GAMEPLAY_FILE), gameplay).ok()?;
    crate::prepare_scratch_copy(&dir.join(TEXT_FILE), text).ok()?;
    Some(problems)
}

/// Keep `gameplay` and `text` - written whole, no transaction open - under `key`. The key goes
/// last, so a keeping cut short is never read as whole.
pub(crate) fn keep(dir: &Path, key: &str, gameplay: &Path, text: &Path, problems: &[String]) {
    let _ = (|| -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let _ = fs::remove_file(dir.join(KEY_FILE));
        fs::copy(gameplay, dir.join(GAMEPLAY_FILE))?;
        fs::copy(text, dir.join(TEXT_FILE))?;
        // A problem is one line, as the game logs it.
        if problems.iter().any(|line| line.contains('\n')) {
            return Ok(());
        }
        let mut written = fs::File::create(dir.join(PROBLEMS_FILE))?;
        writeln!(written, "{}", problems.len())?;
        for line in problems {
            writeln!(written, "{line}")?;
        }
        let partial = dir.join("key.partial");
        fs::write(&partial, key)?;
        fs::rename(partial, dir.join(KEY_FILE))
    })();
}
