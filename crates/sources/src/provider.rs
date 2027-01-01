//! The real [`SourceProvider`].

use std::path::PathBuf;

use civ5vp_core::{
    BoundaryError, InstallationSource, MaterializedSource, ProgressReporter, SourceProvider,
};

use crate::local;
use crate::luajit::LuaJitCache;
use crate::mods::ModsCache;
use crate::patch64::Patch64Cache;
use crate::upstream::UpstreamCache;

/// Both Installation Sources, because the Core sees them as one boundary.
///
/// The Upstream Cache is a managed clone that has to be fetched and checked out; a Local Repo
/// is handed straight back. Which of the two applies is decided by the
/// [`InstallationSource`] the Core passes in, not by configuration here.
///
/// The LuaJIT checkout rides along on the same boundary rather than getting one of its own: it
/// is source code fetched from a git remote into the App Data Store, which is exactly what this
/// boundary already means.
pub struct InstallationSources {
    upstream: UpstreamCache,
    luajit: LuaJitCache,
    /// Where a 64-bit Deployment's patch is downloaded to. Without one the patch's releases
    /// are still listed, from GitHub, but none can be installed.
    patch64: Option<Patch64Cache>,
    /// Where the catalogue's mods are downloaded to (ADR-0028). Without one none can be.
    mods: Option<ModsCache>,
}

impl InstallationSources {
    pub fn new(upstream: UpstreamCache, luajit: LuaJitCache) -> Self {
        Self {
            upstream,
            luajit,
            patch64: None,
            mods: None,
        }
    }

    /// The same, downloading the catalogue's mods into `mods` (ADR-0028).
    pub fn with_mods(mut self, mods: ModsCache) -> Self {
        self.mods = Some(mods);
        self
    }

    /// The same, downloading the 64-bit patch into `patch64` (ADR-0022).
    pub fn with_patch64(mut self, patch64: Patch64Cache) -> Self {
        self.patch64 = Some(patch64);
        self
    }
}

impl SourceProvider for InstallationSources {
    fn catalogue_mod_mark(&self, listed: &civ5vp_core::CatalogueMod) -> Option<String> {
        self.mods.as_ref()?.mark(listed)
    }

    fn fetch_catalogue_mod(
        &self,
        listed: &civ5vp_core::CatalogueMod,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::FetchedMod, BoundaryError> {
        match &self.mods {
            Some(cache) => cache.fetch(listed, progress),
            None => Err(BoundaryError::new(
                "Mods cannot be downloaded here.",
                "fetch_catalogue_mod: no ModsCache given to InstallationSources",
            )),
        }
    }

    fn on_disk(&self, source: &InstallationSource) -> Option<PathBuf> {
        match source {
            InstallationSource::UpstreamCache { .. } => self.upstream.on_disk(),
            InstallationSource::LocalRepo { path } => path.is_dir().then(|| path.clone()),
        }
    }

    fn materialize(
        &self,
        source: &InstallationSource,
        progress: &ProgressReporter,
    ) -> Result<MaterializedSource, BoundaryError> {
        match source {
            InstallationSource::UpstreamCache { version } => {
                self.upstream.materialize(version, progress)
            }
            InstallationSource::LocalRepo { path } => local::materialize(path, progress),
        }
        .map_err(Into::into)
    }

    fn shipped_dll_is_current(
        &self,
        source: &InstallationSource,
        dll_path: &str,
        progress: &ProgressReporter,
    ) -> Result<bool, BoundaryError> {
        match source {
            InstallationSource::UpstreamCache { version } => self
                .upstream
                .shipped_dll_is_current(version, dll_path, progress)
                .map_err(Into::into),
            // A Local Repo is the working tree, uncommitted changes and all, so no commit
            // can vouch for the DLL sitting in it - see the trait's default.
            InstallationSource::LocalRepo { .. } => Ok(false),
        }
    }

    fn available_versions(
        &self,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::VersionCatalog, BoundaryError> {
        self.upstream.list_versions(progress).map_err(Into::into)
    }

    fn unofficial_versions(
        &self,
        releases: &[String],
        progress: &ProgressReporter,
    ) -> Result<Vec<civ5vp_core::UnofficialVersion>, BoundaryError> {
        self.upstream
            .list_unofficial(releases, progress)
            .map_err(Into::into)
    }

    fn materialize_luajit(&self, progress: &ProgressReporter) -> Result<PathBuf, BoundaryError> {
        self.luajit.materialize(progress)
    }

    fn patch64_releases(
        &self,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::Patch64Catalog, BoundaryError> {
        match &self.patch64 {
            Some(cache) => cache.releases(progress),
            None => crate::patch64::list_releases(crate::patch64::API_BASE, progress),
        }
    }

    fn materialize_patch64(
        &self,
        release: &civ5vp_core::Patch64Release,
        forty_three_civs: bool,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::Patch64Payload, BoundaryError> {
        match &self.patch64 {
            Some(cache) => cache.materialize(release, forty_three_civs, progress),
            None => Err(BoundaryError::new(
                "The 64-bit patch cannot be downloaded here.",
                "materialize_patch64: no Patch64Cache given to InstallationSources",
            )),
        }
    }

    fn read_patch64_package(
        &self,
        text: &str,
    ) -> Option<std::sync::Arc<civ5vp_core::Patch64Package>> {
        crate::patch64_package::read(text, None)
            .ok()
            .map(|described| described.package)
    }

    fn materialize_patch64_source(
        &self,
        release: &civ5vp_core::Patch64Release,
        fork_commit: &str,
        tools_commit: Option<&str>,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, BoundaryError> {
        match &self.patch64 {
            Some(cache) => crate::patch64_source::materialize(
                &self.upstream,
                cache,
                release,
                fork_commit,
                tools_commit,
                progress,
            ),
            None => Err(BoundaryError::new(
                "The source code of the 64-bit patch cannot be downloaded here.",
                "materialize_patch64_source: no Patch64Cache given to InstallationSources",
            )),
        }
    }

    fn materialize_patch64_files(
        &self,
        commit: &str,
        paths: &[String],
        into: &std::path::Path,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        match &self.patch64 {
            Some(cache) => crate::patch64_source::materialize_files(
                &self.upstream,
                cache,
                commit,
                paths,
                into,
                progress,
            ),
            None => Err(BoundaryError::new(
                "The source code of the 64-bit patch cannot be downloaded here.",
                "materialize_patch64_files: no Patch64Cache given to InstallationSources",
            )),
        }
    }

    fn merge_source(
        &self,
        base: &[u8],
        ours: &[u8],
        theirs: &[u8],
    ) -> Result<civ5vp_core::SourceMerge, BoundaryError> {
        crate::merge::merge(base, ours, theirs)
    }

    fn patch64_profile(
        &self,
        release: &civ5vp_core::Patch64Release,
        fork_commit: &str,
        progress: &ProgressReporter,
    ) -> Result<Option<PathBuf>, BoundaryError> {
        match &self.patch64 {
            Some(cache) => cache.profile(release, fork_commit, progress),
            None => Ok(None),
        }
    }
}
