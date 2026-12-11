//! The LuaJIT engine the launcher carries inside itself.
//!
//! LuaJIT is on by default (owner, 2026-12-11), and building it here costs a first install the
//! build tools - about 1.1 GB, and a question about Microsoft's terms - where a Release install
//! otherwise downloads none. So the release workflow builds the engine once, from the same
//! pinned source and patches with the same bootstrapped compiler ([`super::build_engine`]),
//! and builds both launchers with it inside, with LuaJIT's licence (`build.rs`,
//! `CIV5VP_LUAJIT_ENGINE`). Nothing is downloaded, and the release page carries only the two
//! launchers (owner, 2026-12-11: 2.1.0 attached the engine and its licence there, and players
//! were confused). The engine is still checked against the game before it goes in, as a built
//! one is ([`super::deliver`]).
//!
//! A launcher built without the variable - a developer's own build - carries none and builds
//! the engine as before.

use std::path::{Path, PathBuf};

use crate::error::ToolchainError;

/// The engine, as the release workflow built it; empty in a build without one.
const ENGINE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/lua51_Win32.dll"));

/// LuaJIT's licence, from the source the engine was built from; empty without an engine.
pub const NOTICE: &str = include_str!(concat!(env!("OUT_DIR"), "/LuaJIT-COPYRIGHT.txt"));

/// The name it is written under in the engines folder, one for each launcher version.
const FILE_NAME: &str = concat!("lua51_Win32-carried-", env!("CARGO_PKG_VERSION"), ".dll");

/// Whether this launcher carries an engine.
pub fn available() -> bool {
    !ENGINE.is_empty()
}

/// The engine itself, when this launcher carries one: what an install puts in the game, byte
/// for byte.
pub fn engine() -> Option<&'static [u8]> {
    available().then_some(ENGINE)
}

/// The carried engine as a file in `engines_dir`, which [`super::deliver`] checks and copies
/// from. `None` from a build without one.
pub fn fetch(engines_dir: &Path) -> Option<Result<PathBuf, ToolchainError>> {
    available().then(|| write_out(ENGINE, engines_dir))
}

/// `engine` as a file in `engines_dir/carried`, written again unless it is already there as
/// it is: a file left by another build of the same version is not trusted.
fn write_out(engine: &[u8], engines_dir: &Path) -> Result<PathBuf, ToolchainError> {
    let folder = engines_dir.join("carried");
    let path = folder.join(FILE_NAME);
    if std::fs::read(&path).is_ok_and(|there| there == engine) {
        return Ok(path);
    }
    let failed = |error: std::io::Error| {
        ToolchainError::new(
            "Could not put the LuaJIT engine in the data folder of the installer. Check there is \
             free disk space and that the folder is writable.",
            format!("failed to write {}: {error}", path.display()),
        )
    };
    std::fs::create_dir_all(&folder).map_err(failed)?;
    std::fs::write(&path, engine).map_err(failed)?;
    Ok(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_carried_engine_is_written_out_and_a_different_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let engine = write_out(b"lua!", dir.path()).unwrap();
        assert_eq!(std::fs::read(&engine).unwrap(), b"lua!");
        assert!(engine.starts_with(dir.path().join("carried")));

        std::fs::write(&engine, b"something else").unwrap();
        assert_eq!(write_out(b"lua!", dir.path()).unwrap(), engine);
        assert_eq!(std::fs::read(&engine).unwrap(), b"lua!");
    }

    /// The engine and its licence come together or not at all.
    #[test]
    fn an_engine_comes_with_its_licence() {
        assert_eq!(ENGINE.is_empty(), NOTICE.is_empty());
        if available() {
            assert!(NOTICE.contains("Mike Pall"));
        }
    }
}
