//! File-tree operations used by Sync. Every destination path here is derived from a
//! Claimed Folder root by the caller; nothing in this module invents one.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::BUILT_DLL_FILE_NAME;
use crate::error::InstallError;
use crate::plan::SourceSelection;

/// ModBuddy project and solution files. Never part of a working mod folder, and every one of
/// them appears in the official installer's `Excludes:` clauses.
const EXCLUDED_EXTENSIONS: &[&str] = &["civ5proj", "civ5proj.user", "civ5sln", "civ5suo", "xcf"];

/// Developer-facing text files that sit inside the mod folders in the repository.
const EXCLUDED_NAMES: &[&str] = &[
    "MANUAL INSTALL.txt",
    "INSTRUCTIONS.txt",
    "Credits.txt",
    "Promotion Icons for VP.txt",
    "SampleContracts.xml",
    "SampleEvents.xml",
];

/// Should this entry of the Installation Source be left out of every Deployment?
pub(crate) fn is_excluded(name: &str) -> bool {
    if name.eq_ignore_ascii_case(BUILT_DLL_FILE_NAME)
        || name.eq_ignore_ascii_case(crate::dll_mods::DLL_SOURCE_FOLDER)
    {
        return true;
    }
    if EXCLUDED_NAMES
        .iter()
        .any(|excluded| name.eq_ignore_ascii_case(excluded))
    {
        return true;
    }
    let lowercase = name.to_ascii_lowercase();
    EXCLUDED_EXTENSIONS
        .iter()
        .any(|extension| lowercase.ends_with(&format!(".{extension}")))
}

/// Collected tree plan: relative directories (in parent-before-child sorted order) and
/// `(relative_path, source_file_path)` pairs.
struct TreePlan {
    dirs: BTreeSet<PathBuf>,
    files: BTreeMap<PathBuf, PathBuf>,
}

fn collect_selected_plan(
    dir: &Path,
    rel_prefix: &Path,
    selection: &SourceSelection,
    plan: &mut TreePlan,
) -> Result<(), InstallError> {
    for source in sorted_entries(dir)? {
        let Some(name) = source.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if is_excluded(name) || !selection.admits(name) {
            continue;
        }
        let rel = rel_prefix.join(name);
        if source.is_dir() {
            plan.dirs.insert(rel.clone());
            collect_selected_plan(&source, &rel, &SourceSelection::Everything, plan)?;
        } else {
            plan.files.insert(rel, source);
        }
    }
    Ok(())
}

fn collect_all_plan(
    dir: &Path,
    rel_prefix: &Path,
    plan: &mut TreePlan,
) -> Result<(), InstallError> {
    for source in sorted_entries(dir)? {
        let Some(name) = source.file_name() else {
            continue;
        };
        let rel = rel_prefix.join(name);
        if source.is_dir() {
            plan.dirs.insert(rel.clone());
            collect_all_plan(&source, &rel, plan)?;
        } else {
            plan.files.insert(rel, source);
        }
    }
    Ok(())
}

/// Remove any entries under `to` that are not in `plan` (or have mismatched file/dir type,
/// or are symlinks), then create missing directories and copy only new or byte-differing files
/// in parallel. Produces the exact same tree as `remove_if_present(to)` + full copy, while
/// skipping unchanged files on warm re-runs and utilizing all CPU/IO queues on cold runs.
fn execute_sync_plan(to: &Path, plan: TreePlan) -> Result<(), InstallError> {
    // If `to` exists as a file or symlink, remove it first.
    if let Ok(meta) = fs::symlink_metadata(to)
        && (!meta.is_dir() || meta.file_type().is_symlink())
    {
        remove_file_if_present(to)?;
    }
    create_dir_all(to)?;

    // Prune stale files/dirs/symlinks under `to`.
    prune_stale(to, Path::new(""), &plan)?;

    // Create all desired subdirectories (BTreeSet is lexicographically ordered -> parents first).
    for rel_dir in &plan.dirs {
        let dst = to.join(rel_dir);
        if !dst.is_dir() {
            create_dir_all(&dst)?;
        }
    }

    // Copy new or changed files in parallel.
    let files: Vec<(PathBuf, PathBuf)> = plan
        .files
        .into_iter()
        .map(|(rel, src)| (src, to.join(rel)))
        .collect();
    sync_file_pairs(&files)
}

fn check_dir_writable(dir: &Path) -> Result<(), InstallError> {
    if crate::detect::platform::directory_is_readonly(dir) {
        return Err(InstallError::Deployment {
            action: "write into",
            path: dir.to_path_buf(),
            cause: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        });
    }
    Ok(())
}

fn prune_stale(
    dir: &Path,
    rel_prefix: &Path,
    plan: &TreePlan,
) -> Result<(), InstallError> {
    check_dir_writable(dir)?;
    let entries = match fs::read_dir(dir) {
        Ok(read) => read,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(cause) => {
            return Err(InstallError::Deployment {
                action: "read directory",
                path: dir.to_path_buf(),
                cause,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|cause| InstallError::Deployment {
            action: "read directory entry in",
            path: dir.to_path_buf(),
            cause,
        })?;
        let path = entry.path();
        let rel = rel_prefix.join(entry.file_name());
        let file_type = entry.file_type().map_err(|cause| InstallError::Deployment {
            action: "stat",
            path: path.clone(),
            cause,
        })?;
        if file_type.is_symlink() {
            remove_file_if_present(&path)?;
        } else if file_type.is_dir() {
            if plan.dirs.contains(&rel) {
                prune_stale(&path, &rel, plan)?;
            } else {
                remove_if_present(&path)?;
            }
        } else if !plan.files.contains_key(&rel) {
            remove_file_if_present(&path)?;
        }
    }
    Ok(())
}

/// Copy each `(src, dst)` pair where `dst` does not exist or differs in size or content,
/// parallelized across worker threads.
fn sync_file_pairs(pairs: &[(PathBuf, PathBuf)]) -> Result<(), InstallError> {
    if pairs.is_empty() {
        return Ok(());
    }
    let workers = if pairs.len() < 16 {
        1
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(1)
            .min(pairs.len())
    };
    if workers == 1 {
        for (src, dst) in pairs {
            sync_one_file(src, dst)?;
        }
        return Ok(());
    }

    let next = AtomicUsize::new(0);
    let first_error: Mutex<Option<InstallError>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if first_error.lock().is_ok_and(|g| g.is_some()) {
                        break;
                    }
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= pairs.len() {
                        break;
                    }
                    let (src, dst) = &pairs[idx];
                    if let Err(err) = sync_one_file(src, dst) {
                        if let Ok(mut slot) = first_error.lock()
                            && slot.is_none()
                        {
                            *slot = Some(err);
                        }
                        break;
                    }
                }
            });
        }
    });
    if let Ok(mut guard) = first_error.lock()
        && let Some(err) = guard.take()
    {
        return Err(err);
    }
    Ok(())
}

fn sync_one_file(src: &Path, dst: &Path) -> Result<(), InstallError> {
    if let Ok(dst_meta) = fs::symlink_metadata(dst) {
        if dst_meta.file_type().is_symlink() {
            remove_file_if_present(dst)?;
        } else if dst_meta.is_file()
            && let Ok(src_meta) = fs::metadata(src)
            && src_meta.len() == dst_meta.len()
            && files_identical(src, dst)
        {
            return Ok(());
        }
    }
    copy_file(src, dst)
}

/// Byte-for-byte equality check on two files known to have the same length.
fn files_identical(a: &Path, b: &Path) -> bool {
    let (Ok(mut fa), Ok(mut fb)) = (File::open(a), File::open(b)) else {
        return false;
    };
    let mut buf_a = [0u8; 64 * 1024];
    let mut buf_b = [0u8; 64 * 1024];
    loop {
        let Ok(na) = fa.read(&mut buf_a) else {
            return false;
        };
        if na == 0 {
            return matches!(fb.read(&mut buf_b), Ok(0));
        }
        let mut filled = 0;
        while filled < na {
            match fb.read(&mut buf_b[filled..na]) {
                Ok(0) | Err(_) => return false,
                Ok(n) => filled += n,
            }
        }
        if buf_a[..na] != buf_b[..na] {
            return false;
        }
    }
}

/// Copy the part of `from` that `selection` admits into `to`, syncing incrementally and in
/// parallel so unchanged files are preserved and stale files are removed.
pub(crate) fn copy_selected(
    from: &Path,
    to: &Path,
    selection: &SourceSelection,
) -> Result<(), InstallError> {
    let mut plan = TreePlan {
        dirs: BTreeSet::new(),
        files: BTreeMap::new(),
    };
    collect_selected_plan(from, Path::new(""), selection, &mut plan)?;
    execute_sync_plan(to, plan)
}

/// Copy `from` into `to` verbatim - no selection, no standard exclusions - syncing
/// incrementally and in parallel so unchanged files are not rewritten and stale files are removed.
pub(crate) fn copy_all(from: &Path, to: &Path) -> Result<(), InstallError> {
    let mut plan = TreePlan {
        dirs: BTreeSet::new(),
        files: BTreeMap::new(),
    };
    collect_all_plan(from, Path::new(""), &mut plan)?;
    execute_sync_plan(to, plan)
}

/// Does this source folder hold anything `selection` would take?
pub(crate) fn holds_anything_selected(
    from: &Path,
    selection: &SourceSelection,
) -> Result<bool, InstallError> {
    for source in sorted_entries(from)? {
        let Some(name) = source.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !is_excluded(name) && selection.admits(name) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Does this directory hold anything at all? A missing one holds nothing.
pub(crate) fn has_entries(dir: &Path) -> Result<bool, InstallError> {
    if !dir.is_dir() {
        return Ok(false);
    }
    Ok(!sorted_entries(dir)?.is_empty())
}

/// Delete `path` and everything under it, if it exists at all.
pub(crate) fn remove_if_present(path: &Path) -> Result<(), InstallError> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(cause) => Err(InstallError::Deployment {
            action: "remove",
            path: path.to_path_buf(),
            cause,
        }),
    }
}

/// Delete a single file, if it is there at all.
pub(crate) fn remove_file_if_present(path: &Path) -> Result<(), InstallError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(cause) => Err(InstallError::Deployment {
            action: "remove",
            path: path.to_path_buf(),
            cause,
        }),
    }
}

/// Empty a directory without removing the directory itself, if it is there at all.
pub(crate) fn clear_directory_contents(path: &Path) -> Result<(), InstallError> {
    let dir = match fs::read_dir(path) {
        Ok(dir) => dir,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(cause) => {
            return Err(InstallError::Deployment {
                action: "read directory",
                path: path.to_path_buf(),
                cause,
            });
        }
    };

    let mut entries = Vec::new();
    for entry in dir {
        let entry = entry.map_err(|cause| InstallError::Deployment {
            action: "read directory entry in",
            path: path.to_path_buf(),
            cause,
        })?;
        entries.push(entry.path());
    }
    entries.sort();

    for entry in entries {
        if entry.is_dir() {
            remove_if_present(&entry)?;
        } else {
            remove_file_if_present(&entry)?;
        }
    }

    Ok(())
}

pub(crate) fn create_dir_all(path: &Path) -> Result<(), InstallError> {
    fs::create_dir_all(path).map_err(|cause| InstallError::Deployment {
        action: "create directory",
        path: path.to_path_buf(),
        cause,
    })
}

/// The entries of `dir`, sorted, so that two runs over the same source do the same operations
/// in the same sequence.
pub(crate) fn sorted_entries(dir: &Path) -> Result<Vec<std::path::PathBuf>, InstallError> {
    let read = fs::read_dir(dir).map_err(|cause| InstallError::Deployment {
        action: "read directory",
        path: dir.to_path_buf(),
        cause,
    })?;

    let mut entries = Vec::new();
    for entry in read {
        let entry = entry.map_err(|cause| InstallError::Deployment {
            action: "read directory entry in",
            path: dir.to_path_buf(),
            cause,
        })?;
        entries.push(entry.path());
    }
    entries.sort();
    Ok(entries)
}

/// Write `bytes` to `to`, replacing whatever is there.
pub(crate) fn write_file(to: &Path, bytes: &[u8]) -> Result<(), InstallError> {
    fs::write(to, bytes).map_err(|cause| InstallError::Deployment {
        action: "write",
        path: to.to_path_buf(),
        cause,
    })
}

pub(crate) fn copy_file(from: &Path, to: &Path) -> Result<(), InstallError> {
    fs::copy(from, to).map_err(|cause| InstallError::Deployment {
        action: "copy into",
        path: to.to_path_buf(),
        cause,
    })?;
    Ok(())
}
