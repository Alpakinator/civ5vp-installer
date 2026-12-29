//! The 64-bit patch's DLL source, for compiling its x64 DLL (ADR-0023).
//!
//! The patch is built from its fork of Vox Populi (`artemigkh/Community-Patch-DLL`): the DLL's
//! sources at the commit the release's manifest names (`built.fork_commit`, Vox Populi's
//! Release plus the patch's own changes), and its build tools - the closed libraries' stubs and
//! the lock - at the release's tag, which the fork commit does not hold. Both commits are
//! fetched into the Upstream Cache's repository, one shallow commit each (ADR-0004): the fork
//! shares Vox Populi's history, so a cache that holds the Release the patch is for is sent only
//! what the patch changed.
//!
//! The Upstream Cache's working tree is the Vox Populi version being installed, so the folders
//! the build reads are written out of the object database to a folder of their own instead:
//!
//! ```text
//! <App Data Store>/patch64-cache/source/
//!     <fork commit>/                  the folders below, as a Windows checkout holds them
//!     <fork commit>.complete          what was written there, once all of it was
//! ```
//!
//! The folder is written beside its final name and renamed into place only after the patch's
//! own fingerprint of the sources (`64bit/deps/dll.lock`, `fingerprint = v1 ...`) matched: that
//! proves the folder is exactly the source the release's DLL was built from.

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{BoundaryError, Patch64Release, ProgressReporter, Stage};
use sha2::{Digest, Sha256};

use crate::disk::patiently;
use crate::error::SourceError;
use crate::patch64::Patch64Cache;
use crate::upstream::UpstreamCache;
use crate::version::sanitize;

/// What the build reads from the fork commit: the folders of the patch's `INCLUDE_DIRS` and
/// `FINGERPRINT_DIRS`, and the list of the DLL's `.cpp` files.
const FROM_THE_FORK: [&str; 8] = [
    "CvGameCoreDLL_Expansion2/",
    "CvGameCoreDLLUtil/",
    "CvGameDatabase/",
    "CvLocalization/",
    "CvWorldBuilderMap/",
    "FirePlace/",
    "ThirdPartyLibs/",
    "build_vp_clang.py",
];

/// What the build reads from the release's tag: the closed libraries' stubs it compiles, and
/// the lock that names the fork commit and fingerprints its sources.
const FROM_THE_RELEASE: [&str; 2] = ["64bit/tools/x64-dll/closedlib-stubs/", "64bit/deps/"];

const LOCK: &str = "64bit/deps/dll.lock";

/// The folder everything read from the release is under.
const TOOLS_ROOT: &str = "64bit";

/// The patch's `fingerprint_dir`: `build_vp_clang.py` and these folders' files with these
/// extensions.
const FINGERPRINTED: [&str; 8] = FROM_THE_FORK;
const FINGERPRINT_EXTENSIONS: [&str; 6] = [".h", ".hpp", ".inl", ".c", ".cpp", ".def"];

/// After the commits in the marker: how the files were written. Changing the rule changes the
/// marker, so a folder written the old way is written again.
const LINE_ENDS: &str = "windows-line-ends";

/// The patch's DLL source at `fork_commit`, with `release`'s build tools, written out and
/// checked; its folder.
pub(crate) fn materialize(
    upstream: &UpstreamCache,
    cache: &Patch64Cache,
    release: &Patch64Release,
    fork_commit: &str,
    tools_commit: Option<&str>,
    progress: &ProgressReporter,
) -> Result<PathBuf, BoundaryError> {
    if !is_full_commit_id(fork_commit) {
        return Err(BoundaryError::new(
            format!(
                "The installer cannot tell which source code the 64-bit patch {} was built \
                 from, so its DLL cannot be compiled.",
                release.label
            ),
            format!("fork commit {fork_commit:?} is not 40 lowercase hex digits"),
        ));
    }
    let tag = release.tag.trim();
    // Where the build tools may be, in the order they are looked for. First the release's own
    // tag: the patch's author cuts his releases from the main branch of his repository, each
    // tag holding all of it (2026-12-01), and 0.1b5h2's did. Then, for a release whose tag does
    // not hold them, the tag its manifest leads to: `built.tools_commit` is a commit of the
    // patch's own repository, not in the fork, whose folder `64bit/` the patch exports under
    // `export/x64-<its first seven digits>` - where 0.1b5h3's are, its own tag being the fork
    // commit and nothing more.
    let export_tag = tools_commit
        .filter(|commit| is_full_commit_id(commit))
        .and_then(|commit| commit.get(..7))
        .map(|short| format!("export/x64-{short}"));
    let places: Vec<(&str, bool)> = (!tag.is_empty())
        .then_some((tag, false))
        .into_iter()
        .chain(export_tag.as_deref().map(|export| (export, true)))
        .collect();
    if places.is_empty() {
        return Err(BoundaryError::new(
            format!(
                "The 64-bit patch {} does not say where its build tools are, so its DLL cannot \
                 be compiled.",
                release.label
            ),
            "the release's tag is empty",
        ));
    }

    let root = cache.source_root();
    let folder = root.join(fork_commit);
    let marker = root.join(format!("{fork_commit}.complete"));
    let recorded_as = |tools_tag: &str| format!("{fork_commit} {tools_tag} {LINE_ENDS}\n");
    let already_here = fs::read_to_string(&marker).is_ok_and(|text| {
        places
            .iter()
            .any(|(tools_tag, _)| text == recorded_as(tools_tag))
    });
    if folder.is_dir() && already_here {
        progress.report(
            Stage::Fetch,
            "The source code of the 64-bit patch is already here.",
        );
        return Ok(folder);
    }

    progress.report(
        Stage::Fetch,
        "Downloading what is new in the source code of the 64-bit patch.",
    );
    let fork = upstream
        .fetch_foreign_commit(
            cache.fork_url(),
            fork_commit,
            &format!("refs/civ5vp/patch64/{fork_commit}"),
            &format!("the 64-bit patch's source at {fork_commit}"),
        )
        .map_err(|error| fetch_failed(release, error))?;

    progress.report(Stage::Fetch, "Unpacking the source code of the 64-bit patch.");
    let staging = root.join(format!("{fork_commit}.partial"));
    // Dropped first, so a folder that was being replaced can never look finished.
    remove(&marker).map_err(unpack_failed)?;
    remove(&staging).map_err(unpack_failed)?;
    if let Err(detail) = upstream.write_files_of(fork, &FROM_THE_FORK, &staging) {
        let _ = remove(&staging);
        return Err(unpack_failed(format!(
            "{fork} into {}: {detail}",
            staging.display()
        )));
    }

    // The tools of one place, beside the fork's files: fetched, written, all there, and their
    // lock vouching for the source.
    let tools_at = |tools_tag: &str, exported: bool| -> Result<(), BoundaryError> {
        let tools = upstream
            .fetch_foreign_commit(
                cache.fork_url(),
                &format!("refs/tags/{tools_tag}"),
                &format!("refs/civ5vp/patch64/tags/{}", sanitize(tools_tag)),
                &format!("the 64-bit patch's tag {tools_tag}"),
            )
            .map_err(|error| {
                if exported {
                    tools_not_published(release, tools_tag, &error)
                } else {
                    fetch_failed(release, error)
                }
            })?;
        upstream
            .write_files_of(tools, &FROM_THE_RELEASE, &staging)
            .map_err(|detail| {
                unpack_failed(format!(
                    "{tools_tag} ({tools}) into {}: {detail}",
                    staging.display()
                ))
            })?;
        missing(&staging).map_err(|detail| tools_not_there(release, tools_tag, &detail))?;
        check_against_the_lock(&staging, fork_commit, release)
    };
    // The first place that holds them is the one; with none, the last one's refusal is the
    // one said - the place the release itself names, when it names one.
    let mut found = None;
    let mut refusal = None;
    for (tools_tag, exported) in &places {
        match tools_at(tools_tag, *exported) {
            Ok(()) => {
                found = Some(*tools_tag);
                break;
            }
            Err(error) => {
                // What this place wrote, out of the next one's way.
                if let Err(detail) = remove(&staging.join(TOOLS_ROOT)) {
                    let _ = remove(&staging);
                    return Err(unpack_failed(detail));
                }
                refusal = Some(error);
            }
        }
    }
    let Some(tools_tag) = found else {
        let _ = remove(&staging);
        return Err(refusal.unwrap_or_else(|| unpack_failed("no place was tried".to_owned())));
    };
    let recorded = recorded_as(tools_tag);

    remove(&folder).map_err(unpack_failed)?;
    patiently(|| fs::rename(&staging, &folder))
        .map_err(|error| {
            format!(
                "rename {} to {}: {error}",
                staging.display(),
                folder.display()
            )
        })
        .map_err(unpack_failed)?;
    fs::write(&marker, recorded)
        .map_err(|error| format!("write {}: {error}", marker.display()))
        .map_err(unpack_failed)?;
    progress.report(Stage::Fetch, "The source code of the 64-bit patch is ready.");
    Ok(folder)
}

/// The files `paths` of the patch's repository at `commit`, written under `into`; one the commit
/// does not have is left out. What a DLL mod changed is told from them (ADR-0048).
pub(crate) fn materialize_files(
    upstream: &UpstreamCache,
    cache: &Patch64Cache,
    commit: &str,
    paths: &[String],
    into: &Path,
    progress: &ProgressReporter,
) -> Result<(), BoundaryError> {
    if !is_full_commit_id(commit) {
        return Err(BoundaryError::new(
            "A mod does not say which source code it was made from.",
            format!("commit {commit:?} is not 40 lowercase hex digits"),
        ));
    }
    progress.report(
        Stage::Fetch,
        "Downloading the source code a mod was made from.",
    );
    let found = upstream
        .fetch_foreign_commit(
            cache.fork_url(),
            commit,
            &format!("refs/civ5vp/patch64/{commit}"),
            &format!("the source a mod was made from, at {commit}"),
        )
        .map_err(|error| {
            BoundaryError::new(
                "The source code a mod was made from could not be downloaded. Check the \
                 internet connection and try again.",
                error.log_detail(),
            )
        })?;
    let wanted: Vec<&str> = paths.iter().map(String::as_str).collect();
    upstream
        .write_files_of(found, &wanted, into)
        .map_err(|detail| {
            BoundaryError::new(
                "The source code a mod was made from could not be unpacked.",
                format!("{commit} into {}: {detail}", into.display()),
            )
        })
}

/// Whether the lock in `folder` names `fork_commit` and fingerprints `folder`'s sources as they
/// are.
fn check_against_the_lock(
    folder: &Path,
    fork_commit: &str,
    release: &Patch64Release,
) -> Result<(), BoundaryError> {
    let not_the_source = |detail: String| {
        BoundaryError::new(
            format!(
                "The downloaded source code does not match the 64-bit patch {}, so it was not \
                 used.",
                release.label
            ),
            detail,
        )
    };
    let lock_path = folder.join(LOCK);
    let lock = fs::read_to_string(&lock_path)
        .map_err(|error| not_the_source(format!("read {}: {error}", lock_path.display())))?;
    let lock = Lock::parse(&lock).map_err(|why| not_the_source(format!("{LOCK}: {why}")))?;
    if let Some(commit) = &lock.commit
        && commit != fork_commit
    {
        return Err(not_the_source(format!(
            "{LOCK} at {} names commit {commit}; the release's manifest names {fork_commit}",
            release.tag
        )));
    }
    let (sha, count) = fingerprint(folder)
        .map_err(|error| not_the_source(format!("fingerprint {}: {error}", folder.display())))?;
    if sha != lock.fingerprint || count != lock.files {
        return Err(not_the_source(format!(
            "v1 fingerprint {sha} over {count} files; {LOCK} at {} has {} over {} files",
            release.tag, lock.fingerprint, lock.files
        )));
    }
    Ok(())
}

/// The lines of `dll.lock` that are checked here.
#[derive(Debug, PartialEq, Eq)]
struct Lock {
    /// `fingerprint = v1 <sha256> <count> files`.
    fingerprint: String,
    files: usize,
    /// `commit = <id>`, the fork commit the lock pins.
    commit: Option<String>,
}

impl Lock {
    /// Read as the patch's `read_lock` reads it: `key = value` lines, `#` comments, and lines
    /// starting with white space continuing the value above (and ignored).
    fn parse(text: &str) -> Result<Self, String> {
        let mut fingerprint = None;
        let mut commit = None;
        for line in text.lines() {
            if line.trim().is_empty()
                || line.trim_start().starts_with('#')
                || line.starts_with(char::is_whitespace)
            {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "fingerprint" => fingerprint = Some(value.trim().to_owned()),
                "commit" => commit = Some(value.trim().to_owned()),
                _ => {}
            }
        }
        let fingerprint = fingerprint.ok_or("no fingerprint line")?;
        let mut words = fingerprint.split_whitespace();
        let (Some("v1"), Some(sha), Some(files)) = (words.next(), words.next(), words.next())
        else {
            return Err(format!(
                "fingerprint {fingerprint:?} is not `v1 <sha256> <count>`"
            ));
        };
        let files = files
            .parse()
            .map_err(|_| format!("fingerprint {fingerprint:?} has no file count"))?;
        Ok(Self {
            fingerprint: sha.to_ascii_lowercase(),
            files,
            commit,
        })
    }
}

/// The patch's v1 source fingerprint of `root`, and how many files it covers: one row
/// `<path>\t<sha256 of the file with CRLF read as LF>\n` per file, the rows sorted, and the
/// SHA-256 of them all. Line ends do not count, so a checkout with either kind matches.
fn fingerprint(root: &Path) -> std::io::Result<(String, usize)> {
    let mut rows = Vec::new();
    for top in FINGERPRINTED {
        let path = root.join(top.trim_end_matches('/'));
        if top.ends_with('/') {
            if path.is_dir() {
                fingerprint_folder(root, &path, &mut rows)?;
            }
        } else if path.is_file() {
            rows.push(row(top, &fs::read(&path)?));
        }
    }
    rows.sort();
    let mut hasher = Sha256::new();
    for row in &rows {
        hasher.update(row.as_bytes());
    }
    Ok((hex(&hasher.finalize()), rows.len()))
}

fn fingerprint_folder(root: &Path, folder: &Path, rows: &mut Vec<String>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        // Followed, as the patch's `Path.is_file` follows them.
        let metadata = fs::metadata(&path)?;
        if metadata.is_dir() {
            fingerprint_folder(root, &path, rows)?;
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let lower = relative.to_ascii_lowercase();
        if metadata.is_file()
            && FINGERPRINT_EXTENSIONS
                .iter()
                .any(|extension| lower.ends_with(extension))
        {
            rows.push(row(&relative, &fs::read(&path)?));
        }
    }
    Ok(())
}

fn row(relative: &str, content: &[u8]) -> String {
    let mut hasher = Sha256::new();
    let mut rest = content;
    while let Some(at) = rest.windows(2).position(|pair| pair == b"\r\n") {
        hasher.update(&rest[..at]);
        hasher.update(b"\n");
        rest = &rest[at + 2..];
    }
    hasher.update(rest);
    format!("{relative}\t{}\n", hex(&hasher.finalize()))
}

/// Every folder and file the build reads is there: a commit without one is not a source the
/// build can use, whatever the fingerprint says.
fn missing(folder: &Path) -> Result<(), String> {
    for wanted in FROM_THE_FORK.iter().chain(&FROM_THE_RELEASE) {
        let path = folder.join(wanted.trim_end_matches('/'));
        let there = if wanted.ends_with('/') {
            path.is_dir()
        } else {
            path.is_file()
        };
        if !there {
            return Err(format!("{wanted} is not in the commit"));
        }
    }
    if !folder.join(LOCK).is_file() {
        return Err(format!("{LOCK} is not in the commit"));
    }
    Ok(())
}

/// A commit id as the manifest writes one: 40 lowercase hex digits. Anything else would be
/// sent to the server as a ref name.
fn is_full_commit_id(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn remove(path: &Path) -> Result<(), String> {
    let removed = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => Err(error),
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
    };
    removed.map_err(|error| format!("remove {}: {error}", path.display()))
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn fetch_failed(release: &Patch64Release, error: SourceError) -> BoundaryError {
    let message = match &error {
        _ if not_in_the_repository(&error) => format!(
            "The source code of the 64-bit patch {} is missing from its repository, so its DLL \
             cannot be compiled.",
            release.label
        ),
        SourceError::CacheUnusable { .. } => error.user_message(),
        _ => "Could not download the source code of the 64-bit patch. Nothing was changed. \
              Check the internet connection and try again."
            .to_owned(),
    };
    BoundaryError::new(message, error.log_detail())
}

/// The tag is there and the build tools are not in it.
fn tools_not_there(release: &Patch64Release, tag: &str, detail: &str) -> BoundaryError {
    BoundaryError::new(
        format!(
            "The build tools of the 64-bit patch {} are not at the tag {tag}, so its DLL cannot \
             be compiled.",
            release.label
        ),
        format!("the 64-bit patch's tag {tag}: {detail}"),
    )
}

/// Whether a fetch failed because what was asked for is not there, rather than because the
/// repository could not be reached: a ref it does not have, or a commit id it does not hold -
/// which a server answers with git's own "not our ref" (GitHub's words for 0.1b5h3's tools
/// commit, 2026-12-01).
fn not_in_the_repository(error: &SourceError) -> bool {
    matches!(error, SourceError::VersionNotFound { .. })
        || error.log_detail().contains("not our ref")
}

/// The tag the release names for its build tools could not be had. Not there at all is the
/// patch's to put right - the release says where its tools are, and they are not - and is said
/// so; anything else is a download that failed.
fn tools_not_published(release: &Patch64Release, tag: &str, error: &SourceError) -> BoundaryError {
    let message = match error {
        _ if not_in_the_repository(error) => format!(
            "The 64-bit patch {} has not published its build tools at the tag {tag}, so its DLL \
             cannot be compiled.",
            release.label
        ),
        SourceError::CacheUnusable { .. } => error.user_message(),
        _ => "Could not download the build tools of the 64-bit patch. Nothing was changed. \
              Check the internet connection and try again."
            .to_owned(),
    };
    BoundaryError::new(message, error.log_detail())
}

fn unpack_failed(detail: String) -> BoundaryError {
    BoundaryError::new(
        "The source code of the 64-bit patch was downloaded but could not be unpacked. Check \
         there is free disk space, then try again.",
        format!("unpack the 64-bit patch's source: {detail}"),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_is_read_as_the_patch_reads_it() {
        let lock = Lock::parse(
            "# comment = not this\n\
             repository  = https://github.com/artemigkh/Community-Patch-DLL.git\n\
             commit      = 8459e414dd4d3c166ec89d16a27f299a910958c0\n\
             fingerprint = v1 F1865E931E8DCB7FFDC92B01F38770F693E25288330928E426BAE38A43765F47 492 files\n\
             source      = either: a\n\
             \x20             fingerprint = v1 not this one\n",
        )
        .unwrap();
        assert_eq!(
            lock,
            Lock {
                fingerprint: "f1865e931e8dcb7ffdc92b01f38770f693e25288330928e426bae38a43765f47"
                    .to_owned(),
                files: 492,
                commit: Some("8459e414dd4d3c166ec89d16a27f299a910958c0".to_owned()),
            }
        );
        assert!(Lock::parse("commit = 1\n").is_err());
        assert!(Lock::parse("fingerprint = v2 abc 3 files\n").is_err());
    }

    /// The patch's `hashlib.sha256(d.replace(b'\r\n', b'\n'))`: a lone `\r` stays.
    #[test]
    fn a_row_reads_crlf_as_lf_and_nothing_else() {
        assert_eq!(row("a.h", b"x\r\ny\r\n"), row("a.h", b"x\ny\n"));
        assert_ne!(row("a.h", b"x\ry\n"), row("a.h", b"x\ny\n"));
        let as_is = |content: &[u8]| format!("a.h\t{}\n", hex(&Sha256::digest(content)));
        assert_eq!(row("a.h", b"x\r\r\n"), as_is(b"x\r\n"));
    }

    #[test]
    fn only_a_full_lowercase_commit_id_is_one() {
        assert!(is_full_commit_id(
            "8459e414dd4d3c166ec89d16a27f299a910958c0"
        ));
        assert!(!is_full_commit_id("8459e414d"));
        assert!(!is_full_commit_id(
            "8459E414DD4D3C166EC89D16A27F299A910958C0"
        ));
        assert!(!is_full_commit_id(
            "refs/heads/master-------------------------"
        ));
    }
}
