//! The real Core: both boundaries wired to their production implementations.
//!
//! This is the composition root - the one place the installer decides that "sources" means
//! the Upstream Cache / Local Repo provider from `civ5vp-sources` and that "build" means the
//! bootstrapped clang from `civ5vp-toolchain`. The shell tests wire
//! [`crate::placeholder`] instead, which is what keeps the fast suite offline;
//! this module is exercised by the `#[ignore]`d real-install test and by the shipped binary.

use std::path::Path;

use civ5vp_core::{AppDataStore, Core};
use civ5vp_sources::{
    InstallationSources, LuaJitCache, Patch64Cache, UPSTREAM_URL, UpstreamCache,
};
use civ5vp_toolchain::BootstrappedToolchain;

/// A Core over the real boundaries, everything installer-owned inside the App Data Store.
pub fn core(store: &AppDataStore) -> Core {
    // The Vox Populi intro an earlier installer downloaded, kept here: the intro is gone
    // (ADR-0032), and no copy of it is kept on the player's machine either.
    let old_intros = store.root().join("intro-cache");
    if old_intros.exists() {
        match std::fs::remove_dir_all(&old_intros) {
            Ok(()) => crate::log_detail(&format!("removed {}", old_intros.display())),
            Err(error) => crate::log_detail(&format!(
                "could not remove {}: {error}",
                old_intros.display()
            )),
        }
    }
    core_at(store.root())
}

/// The same wiring against an explicit root - how the real-install test keeps its gigabytes
/// in a directory of its own choosing.
pub fn core_at(root: &Path) -> Core {
    let upstream = UpstreamCache::new(root.join("upstream-cache"), UPSTREAM_URL);
    // Its own directory beside the Upstream Cache: the two are fetched from different remotes
    // and have different lifetimes, and the Upstream Cache empties its working tree on every
    // Version switch.
    let luajit = LuaJitCache::new(root.join("luajit-cache"));
    // The 64-bit patch's installers, each unpacked once (ADR-0022).
    let patch64 = Patch64Cache::new(root.join("patch64-cache"));
    Core::new(
        Box::new(
            InstallationSources::new(upstream, luajit)
                .with_patch64(patch64)
                // The catalogue's mods, each downloaded and unpacked here before it goes
                // into the MODS folder (ADR-0028).
                .with_mods(civ5vp_sources::ModsCache::new(root.join("mods-cache"))),
        ),
        Box::new(BootstrappedToolchain::new(root.join("toolchain-cache"))),
        Box::new(civ5vp_modpack::SqliteModpackAssembler::new()),
        root.to_path_buf(),
    )
}
