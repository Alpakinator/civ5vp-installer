//! The Core-facing side: a [`ToolchainRunner`] backed by the Toolchain Cache.
//!
//! A build bootstraps the Toolchain first (instant once the cache is populated), then drives
//! the compile through [`DllBuild`].

use std::path::PathBuf;

use civ5vp_core::{
    BoundaryError, BuildRequest, LuaJitBuildRequest, Patch64BuildRequest, ProgressReporter,
    SearchLocations, Stage, ToolchainRunner,
};

use crate::bootstrap::ToolchainBootstrap;
use crate::build::{DllBuild, ProcessInvoker, flags};
use crate::build64::Patch64Build;
use crate::cache::{Toolchain, ToolchainCache};
use crate::luajit;
use crate::x64::{self, X64Bootstrap, X64Cache, X64Toolchain};

/// A [`ToolchainRunner`] backed by the Toolchain Cache.
pub struct BootstrappedToolchain {
    cache: ToolchainCache,
    /// Where to look for a Proton, which is where a Linux host finds a wine to run LuaJIT's
    /// build tools under. Empty on Windows, where nothing needs one.
    steam_roots: Vec<PathBuf>,
    /// How many 64-bit compiles run at once; every hardware thread unless set.
    patch64_jobs: Option<usize>,
}

impl BootstrappedToolchain {
    /// `cache_root` is the Toolchain Cache's directory inside the App Data Store.
    pub fn new(cache_root: PathBuf) -> Self {
        Self {
            cache: ToolchainCache::new(cache_root),
            // The same list detection searches for the game. Asked for here rather than
            // threaded in from the shell because it is a fact about the machine, like which
            // LLVM tarball this host needs, and the DLL build already resolves those itself.
            steam_roots: SearchLocations::for_this_platform().steam_roots,
            patch64_jobs: None,
        }
    }

    /// The same runner with the Steam libraries named explicitly, so a test can point the
    /// wine search at a fixture instead of the machine it runs on.
    pub fn with_steam_roots(cache_root: PathBuf, steam_roots: Vec<PathBuf>) -> Self {
        Self {
            cache: ToolchainCache::new(cache_root),
            steam_roots,
            patch64_jobs: None,
        }
    }

    /// The same runner compiling the 64-bit DLL at most `jobs` files at a time - for a machine
    /// that is doing other work, and for the real-build test, which shares one.
    pub fn with_patch64_jobs(mut self, jobs: usize) -> Self {
        self.patch64_jobs = Some(jobs.max(1));
        self
    }

    /// Acquire the 64-bit toolchain (ADR-0023), downloading and unpacking it into the Toolchain
    /// Cache's `x64` folder if it is not there yet.
    pub fn bootstrap_patch64(
        &self,
        progress: &ProgressReporter,
    ) -> Result<X64Toolchain, BoundaryError> {
        Ok(X64Bootstrap::new(self.cache.root()).ensure(progress)?)
    }

    /// The sentence to show before the first 64-bit compile, while the 64-bit toolchain still
    /// costs a download (about 1.6 GB on Linux, 0.8 GB on Windows); `None` once it is set up.
    ///
    /// Not on the `ToolchainRunner` boundary, which has the 32-bit build's
    /// `first_run_expectation` only: a Core that offers the 64-bit compile reaches it through
    /// a boundary method of its own.
    pub fn patch64_first_run_expectation(&self) -> Option<String> {
        x64::first_run_expectation(&X64Cache::inside(self.cache.root()))
    }

    /// Make the Toolchain exist and build the LuaJIT engine from `source_root`, checked against
    /// no game: the engine the release workflow attaches to each launcher's release
    /// ([`luajit::released`]), whose launchers check it against the player's game.
    pub fn build_luajit_engine(
        &self,
        source_root: &std::path::Path,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, BoundaryError> {
        let toolchain = self.bootstrap(progress)?;
        Ok(luajit::build_engine(
            &toolchain,
            &ProcessInvoker,
            &self.steam_roots,
            source_root,
            progress,
        )?)
    }

    /// Acquire the Toolchain, downloading and extracting it if the cache is empty.
    ///
    /// The first step of every build; every later build finds the cache populated and gets
    /// the Toolchain back in microseconds.
    pub fn bootstrap(&self, progress: &ProgressReporter) -> Result<Toolchain, BoundaryError> {
        Ok(ToolchainBootstrap::new(self.cache.root().to_path_buf()).ensure(progress)?)
    }
}

impl ToolchainRunner for BootstrappedToolchain {
    /// Make the Toolchain exist, then compile the Built DLL with it.
    fn build_dll(
        &self,
        request: &BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        let toolchain = self.bootstrap(progress)?;
        let invoker = ProcessInvoker;
        DllBuild::new(&toolchain, &invoker)
            .run(request, progress)
            .map_err(Into::into)
    }

    /// The engine this launcher carries, checked against the game - or, without one, make
    /// the Toolchain exist and compile LuaJIT into the game's Lua engine. A carried engine
    /// that cannot be written out is built here only where the build tools are already: a
    /// player who was never asked about them is not sent a 1.1 GB download by a failure.
    fn build_luajit(
        &self,
        request: &LuaJitBuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        match luajit::released::fetch(&self.cache.engines_dir()) {
            Some(Ok(engine)) => return Ok(luajit::deliver(&engine, request)?),
            Some(Err(error)) if self.cache.installed().is_none() => {
                let error = BoundaryError::from(error);
                return Err(BoundaryError::new(
                    format!(
                        "{} The game was not changed. Try again, or untick LuaJIT to install \
                         without it.",
                        error.message()
                    ),
                    format!("carried LuaJIT engine: {}", error.detail()),
                ));
            }
            Some(Err(error)) => progress.report(
                Stage::Build,
                format!(
                    "The LuaJIT engine could not be written out ({}); building it here.",
                    BoundaryError::from(error).message()
                ),
            ),
            None => {}
        }
        let toolchain = self.bootstrap(progress)?;
        let invoker = ProcessInvoker;
        Ok(luajit::run(
            &toolchain,
            &invoker,
            &self.steam_roots,
            request,
            progress,
        )?)
    }

    /// Make the 64-bit toolchain exist, then compile the 64-bit patch's DLL with it.
    fn build_patch64_dll(
        &self,
        request: &Patch64BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        let toolchain = self.bootstrap_patch64(progress)?;
        let invoker = ProcessInvoker;
        let mut build = Patch64Build::new(&toolchain, &invoker);
        if let Some(jobs) = self.patch64_jobs {
            build = build.with_parallelism(jobs);
        }
        build.run(request, progress).map_err(Into::into)
    }

    /// Known before anything is downloaded, like [`Self::toolchain_identity`]: it is what is
    /// pinned, not what is on disk.
    fn patch64_toolchain_identity(&self) -> String {
        x64::identity()
    }

    fn toolchain_identity(&self) -> String {
        // Available before the bootstrap has run: the identity is a property of what is
        // pinned, not of what happens to be on disk. The Build Fingerprint folds this in,
        // so it has to be knowable up front.
        self.cache.expected_identity()
    }

    /// The maintainer's optimisation override, if `dll-flags.txt` sits beside the installer.
    ///
    /// Read here rather than remembered from the last build, because the Core asks *before*
    /// deciding whether to build at all - which is the whole point: a changed flag file has
    /// to invalidate the sidecar, or the run that was meant to test it is skipped and the
    /// previous run's DLL is redeployed in its place.
    fn dll_flag_override(&self) -> Option<String> {
        flags::read_optimisation_override().map(|found| found.flags.summary())
    }

    /// A launcher built by the release workflow carries LuaJIT ready-made.
    fn luajit_ready_made(&self) -> bool {
        luajit::released::available()
    }

    fn ready_made_luajit(&self) -> Option<&[u8]> {
        luajit::released::engine()
    }

    fn first_run_expectation(&self) -> Option<String> {
        if self.cache.installed().is_some() {
            return None;
        }
        let gigabytes =
            crate::pinned::approximate_download_total() as f64 / (1024.0 * 1024.0 * 1024.0);
        Some(format!(
            "The first install downloads about {gigabytes:.1} GB of build tools, once, and usually \
             takes 10 to 25 minutes. Later installs take seconds to minutes."
        ))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use civ5vp_core::{BuildConfiguration, FortyThreeCivs};

    #[test]
    fn the_identity_is_known_before_anything_is_downloaded() {
        let dir = tempfile::tempdir().unwrap();
        let runner = BootstrappedToolchain::new(dir.path().to_path_buf());

        let identity = runner.toolchain_identity();

        assert!(identity.starts_with("clang-18.1.8"));
        assert!(identity.contains("winsdk-7.0"));
        // Nothing was created just by asking.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_64_bit_identity_and_first_run_sentence_need_no_download() {
        let dir = tempfile::tempdir().unwrap();
        let runner = BootstrappedToolchain::new(dir.path().join("toolchain"));

        assert_eq!(
            runner.patch64_toolchain_identity(),
            "llvm-19.1.7+msvc-14.43.34808+sdk-10.0.26100"
        );
        let sentence = runner.patch64_first_run_expectation().unwrap();
        assert!(sentence.contains("64-bit"), "{sentence}");
        assert!(!dir.path().join("toolchain").exists());
    }

    /// The 64-bit build refuses a source without its lock before any tool is spawned, against
    /// an already set-up 64-bit cache (an empty one would head for the 1.6 GB download).
    #[test]
    fn the_64_bit_build_uses_the_set_up_cache_and_refuses_a_sourceless_tree() {
        let dir = tempfile::tempdir().unwrap();
        let cache = X64Cache::inside(&dir.path().join("toolchain"));
        std::fs::create_dir_all(cache.llvm_root()).unwrap();
        std::fs::create_dir_all(cache.sysroot()).unwrap();
        cache.mark_complete().unwrap();
        let runner = BootstrappedToolchain::new(dir.path().join("toolchain"));
        let request = Patch64BuildRequest {
            source_root: dir.path().join("empty-source"),
            runtime_dir: dir.path().join("VP64"),
            forty_three_civs: FortyThreeCivs::Disabled,
            cpp_standard: civ5vp_core::CppStandard::Cpp14,
            profile: None,
            marker_defines: None,
            output_path: dir.path().join("out/CvGameCore_Expansion2_x64.dll"),
        };
        std::fs::create_dir_all(dir.path().join("out")).unwrap();

        let error = runner
            .build_patch64_dll(&request, &ProgressReporter::silent())
            .unwrap_err();

        assert!(error.message().contains("source code of the 64-bit patch"), "{}", error.message());
        assert!(!request.output_path.exists());
    }

    #[test]
    fn the_first_run_expectation_disappears_once_the_cache_is_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let runner = BootstrappedToolchain::new(dir.path().join("toolchain"));
        let sentence = runner
            .first_run_expectation()
            .expect("an empty cache warns about the download");
        assert!(sentence.contains("GB"), "got: {sentence}");
        assert!(sentence.contains("once"), "got: {sentence}");

        let cache = ToolchainCache::new(dir.path().join("toolchain"));
        std::fs::create_dir_all(cache.llvm_root().join("bin")).unwrap();
        std::fs::create_dir_all(cache.sdk_root().join("Include")).unwrap();
        cache.mark_complete().unwrap();
        assert_eq!(runner.first_run_expectation(), None);
    }

    /// The wiring in front of the compile: a populated cache is reused (no download), and
    /// the build refuses a tree with no project file before any tool is spawned.
    ///
    /// A build against an *empty* cache heads straight for the 2.4 GB bootstrap, so the fast
    /// suite must never call `build_dll` with one; the real end-to-end build lives in
    /// `tests/real_build.rs`, `#[ignore]`d.
    #[test]
    fn a_bootstrapped_cache_is_used_and_a_sourceless_tree_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ToolchainCache::new(dir.path().join("toolchain"));
        std::fs::create_dir_all(cache.llvm_root().join("bin")).unwrap();
        std::fs::create_dir_all(cache.sdk_root().join("Include")).unwrap();
        cache.mark_complete().unwrap();
        let runner = BootstrappedToolchain::new(dir.path().join("toolchain"));

        let request = BuildRequest {
            source_root: dir.path().join("empty-sources"),
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: BuildConfiguration::Release,
            version_string: "Release-9.9".to_owned(),
            output_path: dir.path().join("CvGameCore_Expansion2.dll"),
        };
        let error = runner
            .build_dll(&request, &ProgressReporter::silent())
            .unwrap_err();

        assert!(error.message().contains("project file"));
        assert!(!dir.path().join("CvGameCore_Expansion2.dll").exists());
    }
}
