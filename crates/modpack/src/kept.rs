//! Post-installed-mods database checkpoint kept for fast rebuilds.
//!
//! A merge applies the installed mods' updates first (`owner == None`, e.g. Vox Populi's 400+
//! files) and the player's own mods after them. While the base databases, withdrawn DLCs,
//! installed updates, and launcher binary are unchanged, restoring the serialized post-VP
//! databases directly into memory skips re-applying all 400+ updates and base validation.
//!
//! Key hashing runs in parallel across CPU cores, restoration loads directly into `:memory:`
//! without scratch copies, and checkpoint writing runs asynchronously in the background so
//! cold builds pay near-zero disk I/O penalty.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

use civ5vp_core::ModpackDatabaseJob;
use sha2::{Digest, Sha256};

/// Raised when the kept checkpoint format changes, so stale checkpoints are ignored.
const FORMAT: &str = "civ5vp-kept-mem 1";
const KEY_FILE: &str = "key.txt";
const PROBLEMS_FILE: &str = "problems.txt";
const GAMEPLAY_FILE: &str = "gameplay.db";
const TEXT_FILE: &str = "localization.db";

/// Compute the deterministic SHA-256 key of everything that determines the databases after
/// `withdrawn` and the first `installed` updates. File reads and per-file hashes run in parallel
/// across worker threads and are folded in exact deterministic order.
pub(crate) fn key(job: &ModpackDatabaseJob, installed: usize) -> Option<String> {
    let exe = std::env::current_exe().ok()?;

    let mut items: Vec<(&'static str, &Path)> =
        Vec::with_capacity(job.withdrawn.len() + installed);
    for file in &job.withdrawn {
        items.push(("withdrawn", file.as_path()));
    }
    for file in &job.updates[..installed] {
        items.push(("update", file.as_path()));
    }

    // Hash each input file's content in parallel so checking 420+ files takes ~2-3 ms.
    type FileDigest = (u64, [u8; 32]);
    let digests: Vec<Option<FileDigest>> = if items.len() < 16 {
        items.iter().map(|(_, path)| hash_file(path)).collect()
    } else {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(2)
            .min(items.len());
        let next = AtomicUsize::new(0);
        let slots: Vec<Mutex<Option<FileDigest>>> =
            (0..items.len()).map(|_| Mutex::new(None)).collect();

        std::thread::scope(|scope| {
            for _ in 0..workers {
                let next = &next;
                let items = &items;
                let slots = &slots;
                scope.spawn(move || {
                    loop {
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        if idx >= items.len() {
                            break;
                        }
                        if let Some(digest) = hash_file(items[idx].1)
                            && let Ok(mut guard) = slots[idx].lock()
                        {
                            *guard = Some(digest);
                        }
                    }
                });
            }
        });
        slots
            .into_iter()
            .map(|m| m.into_inner().ok().flatten())
            .collect()
    };

    let mut hash = Sha256::new();
    hash.update(FORMAT.as_bytes());
    stamp(&mut hash, &exe)?;
    stamp(&mut hash, &job.gameplay_base)?;
    stamp(&mut hash, &job.text_base)?;
    for ((kind, path), digest) in items.iter().zip(digests) {
        let (len, sha) = digest?;
        hash.update(kind.as_bytes());
        hash.update(path.to_string_lossy().as_bytes());
        hash.update(len.to_le_bytes());
        hash.update(sha);
    }
    Some(format!("{:x}", hash.finalize()))
}

fn hash_file(path: &Path) -> Option<(u64, [u8; 32])> {
    let bytes = fs::read(path).ok()?;
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    Some((bytes.len() as u64, digest))
}

/// Fingerprint a large/immutable file by its path, length, and modification timestamp.
fn stamp(hash: &mut Sha256, file: &Path) -> Option<()> {
    let metadata = fs::metadata(file).ok()?;
    let written = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    hash.update(file.to_string_lossy().as_bytes());
    hash.update(metadata.len().to_le_bytes());
    hash.update(written.as_nanos().to_le_bytes());
    Some(())
}

/// If `dir` holds a complete checkpoint under `key`, return the paths to the kept gameplay and
/// localization database files plus the pre-update `base_problems`.
pub(crate) fn restore(dir: &Path, key: &str) -> Option<(PathBuf, PathBuf, Vec<String>)> {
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
    let gameplay = dir.join(GAMEPLAY_FILE);
    let text = dir.join(TEXT_FILE);
    if !gameplay.is_file() || !text.is_file() {
        return None;
    }
    Some((gameplay, text, problems))
}

/// Persist the serialized post-VP `gameplay_bytes` and `text_bytes` plus `problems` under `key`.
/// Writes `key.txt` last via atomic rename so an interrupted save is never read as valid.
/// Best-effort: any I/O failure is ignored so the current build still succeeds.
pub(crate) fn save_bytes(
    dir: &Path,
    key: &str,
    gameplay_bytes: &[u8],
    text_bytes: &[u8],
    problems: &[String],
) {
    let _ = (|| -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let _ = fs::remove_file(dir.join(KEY_FILE));
        // A problem is one line, as the game logs it.
        if problems.iter().any(|line| line.contains('\n')) {
            return Ok(());
        }
        fs::write(dir.join(GAMEPLAY_FILE), gameplay_bytes)?;
        fs::write(dir.join(TEXT_FILE), text_bytes)?;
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
