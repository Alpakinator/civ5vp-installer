//! The LuaJIT engine each release of the launcher carries.
//!
//! LuaJIT is on by default (owner, 2026-12-11), and building it here costs a first install the
//! build tools - about 1.1 GB, and a question about Microsoft's terms - where a Release install
//! otherwise downloads none. So the release workflow builds the engine once, from the same
//! pinned source and patches with the same bootstrapped compiler ([`super::build_engine`]),
//! attaches it to the launcher's GitHub release, and builds the launcher with its SHA-256
//! (`CIV5VP_LUAJIT_SHA256`). This launcher downloads exactly that file, and nothing that does
//! not hash to it is used. It is still checked against the game before it goes in, as a
//! built one is ([`super::deliver`]).
//!
//! A launcher built without the variable - a developer's own build - has no released engine
//! and builds it as before.

use std::path::{Path, PathBuf};

use civ5vp_core::{ProgressReporter, Stage};

use crate::download::{self, ByteSource};
use crate::error::ToolchainError;
use crate::pinned::PinnedDownload;

/// The SHA-256 of the engine this launcher's release carries, as the release workflow built it
/// in: `None` in a build without one.
pub const SHA256: Option<&str> = option_env!("CIV5VP_LUAJIT_SHA256");

/// Where this launcher's release keeps its engine: beside the launcher, on its own release.
const URL: &str = concat!(
    "https://github.com/Alpakinator/civ5vp-installer/releases/download/v",
    env!("CARGO_PKG_VERSION"),
    "/lua51_Win32.dll"
);

/// The name it is kept under in the engines folder, one for each launcher's release.
const FILE_NAME: &str = concat!("lua51_Win32-released-", env!("CARGO_PKG_VERSION"), ".dll");

/// About the size of the engine, for the progress bar before the server says.
const APPROXIMATE_BYTES: u64 = 600 * 1024;

/// Whether this launcher has a released engine to download.
pub fn available() -> bool {
    released().is_some()
}

fn released() -> Option<PinnedDownload> {
    let sha256 = SHA256.filter(|sha| sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit()))?;
    Some(PinnedDownload {
        file_name: FILE_NAME,
        url: URL,
        sha256,
        approximate_bytes: APPROXIMATE_BYTES,
    })
}

/// The released engine, kept in `engines_dir` once downloaded and verified: a later install
/// finds it there without asking the network. `None` from a build without one.
pub fn fetch(engines_dir: &Path, progress: &ProgressReporter) -> Option<Result<PathBuf, ToolchainError>> {
    let pinned = released()?;
    Some(fetch_from(&download::HttpByteSource::new(), &pinned, engines_dir, progress))
}

/// [`fetch`] from `source`, of `pinned`: for a test, which serves its own bytes.
pub fn fetch_from(
    source: &dyn ByteSource,
    pinned: &PinnedDownload,
    engines_dir: &Path,
    progress: &ProgressReporter,
) -> Result<PathBuf, ToolchainError> {
    progress.report(Stage::Fetch, "Downloading the LuaJIT engine.");
    let folder = engines_dir.join("released");
    std::fs::create_dir_all(&folder)
        .map_err(|error| crate::error::io_error("create the engines folder", &folder, &error))?;
    download::fetch(source, pinned, &folder, progress)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::download::Transfer;

    struct Serves(Vec<u8>);

    impl ByteSource for Serves {
        fn open(&self, _url: &str, offset: u64) -> Result<Transfer, ToolchainError> {
            let start = usize::try_from(offset).unwrap().min(self.0.len());
            let rest = self.0[start..].to_vec();
            Ok(Transfer::from_start(
                Some(self.0.len() as u64),
                Box::new(std::io::Cursor::new(rest)),
            ))
        }
    }

    fn pinned(sha256: &'static str) -> PinnedDownload {
        PinnedDownload {
            file_name: "engine.dll",
            url: "https://example.invalid/engine.dll",
            sha256,
            approximate_bytes: 4,
        }
    }

    /// The engine is used only when it hashes to the SHA-256 built into the launcher, and is
    /// kept for the next install.
    #[test]
    fn the_released_engine_is_used_only_as_its_checksum_says() {
        let dir = tempfile::tempdir().unwrap();
        let progress = ProgressReporter::silent();
        let real = download::hash_file(&{
            let path = dir.path().join("probe");
            std::fs::write(&path, b"lua!").unwrap();
            path
        })
        .unwrap();
        let sha: &'static str = Box::leak(real.into_boxed_str());

        let engine = fetch_from(&Serves(b"lua!".to_vec()), &pinned(sha), dir.path(), &progress).unwrap();
        assert_eq!(std::fs::read(&engine).unwrap(), b"lua!");
        assert!(engine.starts_with(dir.path().join("released")));

        let other = tempfile::tempdir().unwrap();
        assert!(
            fetch_from(&Serves(b"not it".to_vec()), &pinned(sha), other.path(), &progress).is_err(),
            "bytes that do not hash to it are refused"
        );
    }

    #[test]
    fn the_url_is_this_launchers_own_release() {
        assert!(URL.ends_with(&format!("/v{}/lua51_Win32.dll", env!("CARGO_PKG_VERSION"))));
    }
}
