//! Installation Sources for the Civ 5 VP Installer.
//!
//! This crate is the real implementation of the Core's first injected boundary,
//! [`civ5vp_core::SourceProvider`]. It exists as its own crate because the Core has no
//! dependencies and must keep having none, and an embedded git implementation is a large
//! dependency.
//!
//! Two Installation Sources, exactly as `CONTEXT.md` defines them:
//!
//! * the **Upstream Cache** - a managed clone of `LoneGazebo/Community-Patch-DLL`, fetched
//!   incrementally, with one **Version** checked out at a time;
//! * a **Local Repo** - a developer's own checkout, used as-is including uncommitted changes,
//!   and never changed: its git data is only read, to name the DLL (ADR-0007).
//!
//! Beside them sits one more fetched thing, which is not an Installation Source because the
//! player never chooses it: the **pinned LuaJIT checkout** (see [`LuaJitCache`]), fetched only
//! when the configuration opts into the LuaJIT engine.
//!
//! The **Vox Populi 64-bit patch** rides along the same way (see [`Patch64Cache`]): its
//! releases listed from GitHub, and the one a 64-bit Deployment takes downloaded and unpacked
//! (ADR-0022) - and, for compiling its x64 DLL, its DLL source fetched from its fork into the
//! Upstream Cache's repository and written out beside it (ADR-0023).
//!
//! The git work is done by `gix` (gitoxide) in-process. Nothing here runs an external
//! program, so the installer works on a machine that has never had git installed.

// No panicking paths in code reachable from the UI. Crate-level, so the integration tests
// under `tests/` (separate crates) may `unwrap` as usual.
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

mod error;
mod https;
mod intro;
mod local;
mod luajit;
mod mods;
mod patch64;
mod patch64_source;
mod provider;
mod upstream;
mod version;
mod zip;

pub use civ5vp_core::VersionCatalog;
pub use error::{LocalRepoProblem, SourceError};
pub use intro::{INTRO_COMMIT, IntroCache, IntroEncoding, THIS_BUILDS_INTRO};
pub use luajit::{LUAJIT_COMMIT, LUAJIT_URL, LuaJitCache};
pub use mods::ModsCache;
pub use patch64::Patch64Cache;
pub use provider::InstallationSources;
pub use upstream::{UPSTREAM_URL, UpstreamCache};
