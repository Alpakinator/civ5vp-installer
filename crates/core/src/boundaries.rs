//! The three - and only three - boundaries injected into the Core.
//!
//! Everything else the installer does is concrete behind [`crate::Core`]. Adding a trait
//! here is an architectural change, not a refactor.

use std::path::PathBuf;

use crate::configuration::{BuildConfiguration, FortyThreeCivs, InstallationSource};
use crate::progress::ProgressReporter;

/// A failure reported by one of the injected boundaries.
///
/// Two strings: `message` is shown to the user, `detail` is the raw git/compiler/IO text
/// and goes to the log.
#[derive(Debug, Clone)]
pub struct BoundaryError {
    message: String,
    detail: String,
    help: Option<String>,
}

impl BoundaryError {
    pub fn new(message: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            detail: detail.into(),
            help: None,
        }
    }

    /// With steps that can fix it, longer than the message: shown when the message is hovered.
    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// The steps that can fix it, when there are some to say.
    pub fn help(&self) -> Option<&str> {
        self.help.as_deref()
    }

    /// A sentence a non-programmer can act on.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Everything else.
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for BoundaryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for BoundaryError {}

/// What [`SourceProvider::materialize`] hands back: where the tree is, and what its DLL
/// build inputs are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterializedSource {
    /// Root of the materialized tree. The Core only ever reads from it.
    pub root: PathBuf,
    /// A stable identity of the DLL build inputs in this tree - equal identities mean the
    /// build would read identical bytes.
    ///
    /// For a checked-out Version this derives from the git tree; for a Local Repo, from the
    /// working files under the DLL's input roots (see [`crate::dll_source_identity`]). It is
    /// the source half of the Build Fingerprint.
    pub source_identity: String,
    /// What git calls the tree, written the way upstream's own build scripts name a DLL:
    /// `git describe --tags --long`, then `Clean` or `Dirty` by whether a tracked file
    /// differs from `HEAD` - `Release-5.4.7-3-gd4ff625ef Dirty`.
    ///
    /// Only a Local Repo carries one: an Upstream Cache Version already names its commit,
    /// and a Local Repo that is not a git checkout has nothing to say. Without one the DLL
    /// is named by [`InstallationSource::version_label`].
    pub git_description: Option<String>,
}

/// Boundary one: where the mod files and DLL sources come from.
///
/// Implemented by the Upstream Cache and by the Local Repo path.
/// `Send + Sync` because the shell runs a Deployment on a worker thread.
pub trait SourceProvider: Send + Sync {
    /// Make `source` available on disk and describe what was materialized.
    ///
    /// The Core only ever reads from the returned tree. For a Local Repo that means the
    /// developer's working tree is handed back untouched - no git operation changes it; its
    /// git data is only read, to name the DLL ([`MaterializedSource::git_description`]).
    fn materialize(
        &self,
        source: &InstallationSource,
        progress: &ProgressReporter,
    ) -> Result<MaterializedSource, BoundaryError>;

    /// Where `source` already sits on disk, if it does. Never fetches and never changes
    /// anything, so it is safe while the player is still deciding, for things that are only
    /// worth saying if they cost nothing to find out. An Upstream Cache answers with whatever
    /// Version it last held, not necessarily the one chosen.
    fn on_disk(&self, _source: &InstallationSource) -> Option<std::path::PathBuf> {
        None
    }

    /// The Versions the Upstream Cache can offer right now - what the picker lists.
    ///
    /// One remote round trip in production; a fixture in the fast suite. Nothing is fetched
    /// beyond ref names, so this is safe while the user is still deciding.
    fn available_versions(
        &self,
        progress: &ProgressReporter,
    ) -> Result<crate::VersionCatalog, BoundaryError>;

    /// Every commit between `releases` and after the newest of them, oldest first - what
    /// the picker lists as unofficial versions.
    ///
    /// `releases` is `Release-*` tag names, newest first. Each one's range ends where the
    /// next newer Release begins, and the newest one's ends at the development branch, so
    /// the list spans the Releases named rather than only trailing the newest. Release
    /// commits themselves are not listed - the picker offers those as Releases.
    ///
    /// One small HTTP round trip per range for the Upstream Cache; a Local Repo has no
    /// notion of this and returns an error saying so.
    fn unofficial_versions(
        &self,
        releases: &[String],
        progress: &ProgressReporter,
    ) -> Result<Vec<crate::UnofficialVersion>, BoundaryError>;

    /// Is the DLL checked in at `dll_path` current for what was just materialized?
    ///
    /// `dll_path` is relative to the materialized tree, with forward slashes. "Current"
    /// means one thing: the commit being installed is the commit that last changed that
    /// file. Upstream refreshes both checked-in DLLs in the Release commit itself, so this
    /// is true at a Release and false one commit later - which is exactly the line between
    /// "the DLL beside these sources was built from them" and "it is stale".
    ///
    /// Asked per path rather than per tree because the configuration decides which DLL
    /// matters: the 43-civ build lives in `(3b)`, everything else in `(1)`.
    ///
    /// The default is `false`: a provider with no commits to compare - a Local Repo, whose
    /// working tree may hold uncommitted changes no commit could describe - cannot show a
    /// DLL is current, and "cannot show" must mean "compile it". An `Err` means the same
    /// thing to the Core; it carries a sentence saying why the question went unanswered.
    fn shipped_dll_is_current(
        &self,
        _source: &InstallationSource,
        _dll_path: &str,
        _progress: &ProgressReporter,
    ) -> Result<bool, BoundaryError> {
        Ok(false)
    }

    /// What marks the version of a mod of the catalogue its author has now (ADR-0028), asked
    /// without downloading it: a few hundred bytes. `None` where the place it is kept gives
    /// nothing that can be relied on, or cannot be reached - never a guess.
    fn catalogue_mod_mark(&self, _listed: &crate::CatalogueMod) -> Option<String> {
        None
    }

    /// The newest version of a mod of the catalogue (ADR-0028), downloaded from where its
    /// author keeps it and unpacked in the App Data Store: the folder that holds its
    /// `.modinfo`, whatever that folder is called, and its mark. Each call downloads afresh -
    /// what is there now is the question. Nothing here touches the game.
    fn fetch_catalogue_mod(
        &self,
        _listed: &crate::CatalogueMod,
        _progress: &ProgressReporter,
    ) -> Result<crate::FetchedMod, BoundaryError> {
        Err(BoundaryError::new(
            "Mods cannot be downloaded here.",
            "fetch_catalogue_mod: this source provider has none",
        ))
    }

    /// The pinned LuaJIT source tree, fetched if it is not cached yet.
    ///
    /// Only called when the configuration opts into the LuaJIT engine, so a player on the
    /// stock engine never fetches it. Returns the directory holding `src/` and `dynasm/`.
    fn materialize_luajit(&self, progress: &ProgressReporter) -> Result<PathBuf, BoundaryError>;

    /// Every installer of the 64-bit patch there is (ADR-0022), newest first: one small call
    /// to GitHub's API in production. Safe while the player is still deciding - nothing is
    /// downloaded beyond the list.
    ///
    /// The default answers that there is none to be had, which is what a provider without the
    /// network means: the page then offers 32-bit only, and says why.
    fn patch64_releases(
        &self,
        _progress: &ProgressReporter,
    ) -> Result<crate::Patch64Catalog, BoundaryError> {
        Err(BoundaryError::new(
            "The releases of the 64-bit patch cannot be looked up here.",
            "patch64_releases: this source provider has none",
        ))
    }

    /// The installer `release` names, downloaded into the App Data Store if it is not there
    /// yet, checked, and unpacked: its packs, its options and the EXE builds it knows.
    ///
    /// Only called for a Deployment with the 64-bit patch, so a 32-bit install never
    /// downloads it. A release with a zip per pack ([`crate::Patch64Package`]) downloads only
    /// the one `_forty_three_civs` asks for. Nothing here touches the game.
    fn materialize_patch64(
        &self,
        _release: &crate::Patch64Release,
        _forty_three_civs: bool,
        _progress: &ProgressReporter,
    ) -> Result<crate::Patch64Payload, BoundaryError> {
        Err(BoundaryError::new(
            "The 64-bit patch cannot be downloaded here.",
            "materialize_patch64: this source provider has none",
        ))
    }

    /// The `vp64-package.json` whose text is `_text`, read: the copy in an installed pack says
    /// how that release is taken out again (ADR-0050). `None` when it cannot be read, and the
    /// Core then goes by what every release before it did.
    fn read_patch64_package(
        &self,
        _text: &str,
    ) -> Option<std::sync::Arc<crate::Patch64Package>> {
        None
    }

    /// The patch's DLL source at `fork_commit` - the commit its release was built from, which
    /// the pack's `manifest.json` names (`built.fork_commit`) - written out to a directory of
    /// its own, and that directory's path.
    ///
    /// Only the folders the 64-bit build reads are written: the DLL's sources, the closed
    /// libraries' headers, the patch's stub sources (`64bit/tools/x64-dll/closedlib-stubs`), its
    /// lock (`64bit/deps/dll.lock`) and the source list (`build_vp_clang.py`). Called only for a
    /// Deployment that compiles the 64-bit DLL, so nothing else downloads it. Nothing here
    /// touches the game.
    ///
    /// `tools_commit` is where the release says its build tools are
    /// (`Patch64Pack::tools_commit`); without it they are read at the release's tag.
    fn materialize_patch64_source(
        &self,
        _release: &crate::Patch64Release,
        _fork_commit: &str,
        _tools_commit: Option<&str>,
        _progress: &ProgressReporter,
    ) -> Result<PathBuf, BoundaryError> {
        Err(BoundaryError::new(
            "The source code of the 64-bit patch cannot be downloaded here.",
            "materialize_patch64_source: this source provider has none",
        ))
    }

    /// The files `paths` of the patch's source as they are at `commit` of its repository, written
    /// under `into` at the same paths: what a DLL mod made for another release changed is told
    /// from them (ADR-0048). A path the commit does not have is left out.
    fn materialize_patch64_files(
        &self,
        _commit: &str,
        _paths: &[String],
        _into: &std::path::Path,
        _progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        Err(BoundaryError::new(
            "The source code of the 64-bit patch cannot be downloaded here.",
            "materialize_patch64_files: this source provider has none",
        ))
    }

    /// What `ours` and `theirs` each changed in `base`, in one text, as git merges them: never a
    /// guess where both changed the same lines. Line ends are `\n` in all of them.
    fn merge_source(
        &self,
        _base: &[u8],
        _ours: &[u8],
        _theirs: &[u8],
    ) -> Result<SourceMerge, BoundaryError> {
        Err(BoundaryError::new(
            "The source code of mods cannot be merged here.",
            "merge_source: this source provider has none",
        ))
    }

    /// The optimisation profile `release`'s DLL was compiled with, downloaded once into the App
    /// Data Store and checked against the release's checksum, for compiling the DLL from the
    /// source at `fork_commit` as the release's was (ADR-0023). `None` where the release
    /// publishes none for that source - the DLL is then compiled without one.
    fn patch64_profile(
        &self,
        _release: &crate::Patch64Release,
        _fork_commit: &str,
        _progress: &ProgressReporter,
    ) -> Result<Option<PathBuf>, BoundaryError> {
        Ok(None)
    }
}

/// What [`SourceProvider::merge_source`] made of a file two sides changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceMerge {
    Merged(Vec<u8>),
    /// Both changed the same lines, the first of them at about this line of the merged file.
    Conflict { line: usize },
}

/// What the DLL mods of a build did to its source (ADR-0048).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedMods {
    /// Goes into the DLL's version string, so a saved game says which DLL made it.
    pub tag: String,
    /// `.cpp` files the mods added, compiled whether or not the source's own list names them.
    pub added_sources: Vec<String>,
}

/// What the Core asks the toolchain runner to compile.
#[derive(Debug, Clone)]
pub struct BuildRequest {
    /// Root of the materialized Installation Source.
    pub source_root: PathBuf,
    /// Whether to compile with the 43-civ setting.
    pub forty_three_civs: FortyThreeCivs,
    /// Release or Debug - always Release until Dev mode offers the choice.
    pub build_configuration: BuildConfiguration,
    /// Compiled into the DLL as its version string, which the game writes into its logs and
    /// crash reports: [`MaterializedSource::git_description`] where there is one, otherwise
    /// [`InstallationSource::version_label`].
    pub version_string: String,
    /// Exactly where the Built DLL must be written.
    ///
    /// Always inside the Core's own build directory, never in a game folder - the game is
    /// not touched until the build has fully succeeded.
    pub output_path: PathBuf,
}

/// What the Core asks the toolchain runner to compile for the Replaced File.
///
/// A second request type rather than a flag on [`BuildRequest`], because the two builds share
/// only their compiler: different sources, different output, different reasons to fail.
#[derive(Debug, Clone)]
pub struct LuaJitBuildRequest {
    /// Root of the materialized LuaJIT source - the directory holding `src/` and `dynasm/`.
    pub source_root: PathBuf,
    /// The Game Installation root.
    ///
    /// Not a place anything is written: the runner reads the game's own binaries from it to
    /// check that the engine it just built exports everything they import. A DLL missing one
    /// of those symbols is the single failure that would leave a player unable to start the
    /// game, and it is checkable before the game is touched.
    pub game_root: PathBuf,
    /// The DLLs this Deployment puts into the game that call the Lua engine too, checked with
    /// the game's own: the Community Patch's DLL, and the 64-bit patch's proxy that takes its
    /// place (2026-12-11, asked whether LuaJIT and the patch fit: the proxy imports 56 Lua
    /// functions, none of which the game's own binaries vouch for). Empty without either.
    pub also_loaded: Vec<PathBuf>,
    /// Exactly where the built engine must be written.
    ///
    /// Always inside the Core's own build directory, never a game folder - the game is not
    /// touched until every part of the Deployment that can fail has succeeded.
    pub output_path: PathBuf,
}

/// The C++ standard the 64-bit DLL is compiled as.
///
/// C++14 is what the patch's own build uses. The newer ones compile only with four switches that
/// keep the old code's meaning (ADR-0023), and all of them play the same game byte for byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CppStandard {
    #[default]
    Cpp14,
    Cpp20,
    Cpp23,
}

impl CppStandard {
    /// The one token used where this is written down: the settings file and the Build
    /// Fingerprint.
    pub fn token(self) -> &'static str {
        match self {
            Self::Cpp14 => "c++14",
            Self::Cpp20 => "c++20",
            Self::Cpp23 => "c++23",
        }
    }
}

/// What the Core asks the toolchain runner to compile for the 64-bit patch: its x64 game DLL.
///
/// A third request type: the source is the patch's own (not the Installation Source), the
/// toolchain is a different one (the patch's LLVM 19.1.7 with Microsoft's current C++ runtime,
/// ADR-0023), and
/// the DLL links against libraries the patch ships.
#[derive(Debug, Clone)]
pub struct Patch64BuildRequest {
    /// What [`SourceProvider::materialize_patch64_source`] wrote.
    pub source_root: PathBuf,
    /// The pack's `VP64` folder: the shipped `CvGameDatabase_x64.dll`, `CvLocalization_x64.dll`
    /// and `lua51_x64.dll` the DLL links against, and the release's own
    /// `CvGameCore_Expansion2_x64.dll`, which the built one must match in exports and in what it
    /// imports from the database. Read, never written.
    pub runtime_dir: PathBuf,
    /// The 43-civ pack's DLL (`MOD_GLOBAL_MAX_MAJOR_CIVS=43`), or the standard one.
    pub forty_three_civs: FortyThreeCivs,
    pub cpp_standard: CppStandard,
    /// The source holds the changes of DLL mods: it is then not the one its lock vouches for.
    pub mods: Option<MergedMods>,
    /// The release's own optimisation profile ([`SourceProvider::patch64_profile`]): the DLL is
    /// then compiled as the release's is, from what its training games ran most. `None`
    /// compiles without one, as a release that publishes none is.
    pub profile: Option<PathBuf>,
    /// The defines the release's DLL was compiled with where its source has the header beside
    /// them, as the release lists them; `None` for the list the toolchain has of its own.
    pub marker_defines: Option<Vec<(String, Vec<String>)>>,
    /// Exactly where the DLL must be written - inside the Core's build directory, never a game
    /// folder.
    pub output_path: PathBuf,
}

/// Boundary two: compiling the Built DLL.
///
/// The real implementation drives the bootstrapped clang from the Toolchain Cache.
pub trait ToolchainRunner: Send + Sync {
    /// Compile the DLL and write it to [`BuildRequest::output_path`].
    fn build_dll(
        &self,
        request: &BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError>;

    /// Compile LuaJIT and write the engine to [`LuaJitBuildRequest::output_path`].
    ///
    /// Called only when the configuration opts into the LuaJIT engine, so a player on the
    /// stock engine never compiles it. Like [`Self::build_dll`], this must never write into a
    /// game folder - Sync decides when the game is touched.
    fn build_luajit(
        &self,
        request: &LuaJitBuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError>;

    /// A stable identifier for this toolchain, e.g. `clang-18.1.8`. Folded into the Build
    /// Fingerprint.
    fn toolchain_identity(&self) -> String;

    /// Compile the 64-bit patch's x64 game DLL and write it to
    /// [`Patch64BuildRequest::output_path`]. Downloads its own toolchain on first use. Like
    /// [`Self::build_dll`], never writes into a game folder.
    fn build_patch64_dll(
        &self,
        _request: &Patch64BuildRequest,
        _progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        Err(BoundaryError::new(
            "The 64-bit DLL cannot be compiled here.",
            "build_patch64_dll: this toolchain runner has none",
        ))
    }

    /// The 64-bit toolchain's identity (`llvm-19.1.7+msvc-14.43.34808+sdk-10.0.26100`), folded
    /// into the 64-bit DLL's Build Fingerprint.
    fn patch64_toolchain_identity(&self) -> String {
        String::from("none")
    }

    /// The optimisation flags a maintainer has overridden for this build, if any, rendered
    /// as one stable line. Folded into the Build Fingerprint.
    ///
    /// The fingerprint otherwise stands in for the compiler flags by hashing the four things
    /// they are derived from - configuration, 43-Civs, toolchain, sources. An override is a
    /// flag that is *not* derivable from those, so without this the installer would find a
    /// matching sidecar and skip the very build whose flags it was asked to change. The
    /// Deliberately without a default. A runner that forgets this returns "no override" for
    /// a build that *has* one, the fingerprint stops describing the DLL, and the installer
    /// skips the very build the flags were changed to test - a silent wrong answer, and one
    /// that compiles. Every implementor must therefore say so in its own words, including
    /// the ones whose answer is `None`.
    fn dll_flag_override(&self) -> Option<String>;

    /// Whether this runner has LuaJIT ready-made, so that an install with it compiles nothing
    /// for it: a launcher the release workflow built carries the engine it built (owner,
    /// 2026-12-11). `false` by default - the engine is then compiled.
    fn luajit_ready_made(&self) -> bool {
        false
    }

    /// The LuaJIT engine this runner has ready-made, byte for byte, when it has one. An install
    /// puts exactly these bytes in the game, so a LuaJIT there that differs is one an older
    /// launcher put there ([`crate::DeploymentState::NewerLuaJit`]). `None` by default.
    fn ready_made_luajit(&self) -> Option<&[u8]> {
        None
    }

    /// A sentence to show *before* the first Deployment, while getting the toolchain still
    /// costs a download - `None` once it is set up (the multi-GB download must not be a
    /// surprise, and the warning must stop being said the moment it stops being true). The
    /// default is `None`: a runner with nothing to warn about says nothing.
    fn first_run_expectation(&self) -> Option<String> {
        None
    }

    /// The same for the 64-bit DLL, which has a toolchain of its own.
    fn patch64_first_run_expectation(&self) -> Option<String> {
        None
    }
}

/// Whether a game cache database can serve as the Modpack's base.
///
/// The Modpack build starts from the game's own merged vanilla database
/// (`cache/Civ5DebugDatabase.db` after an unmodded launch). A launch with mods activated
/// rewrites that file with the mods applied, and a Modpack built on top of it would bake
/// everything in twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheState {
    /// The vanilla base+DLC merge - usable as the Modpack base.
    Pristine,
    /// A session with mods active wrote this file, as far as can be told from the cache
    /// folder (ADR-0011); the user must launch the game unmodded once.
    Modded,
}

/// What the Core asks the modpack assembler to merge and dump.
///
/// The Core stages every file of the Modpack itself; the assembler only does the part that
/// needs a database engine: apply the mods' updates to copies of the two base databases and
/// write the two Override dumps the game will load instead of its own XML.
#[derive(Debug, Clone)]
pub struct ModpackDatabaseJob {
    /// The pristine gameplay database snapshot (never written; the assembler copies it).
    pub gameplay_base: PathBuf,
    /// The pristine localization database snapshot (never written; the assembler copies it).
    pub text_base: PathBuf,
    /// The mods' database update files, in activation order - `.sql` executed as SQL,
    /// `.xml` applied with the game's GameData semantics. `Language_*` tables route to the
    /// localization database, everything else to the gameplay database, exactly as the game
    /// routes them.
    pub updates: Vec<PathBuf>,
    /// Whose each of `updates` is, by position: the player's mod it belongs to, or `None` for
    /// one nobody needs told apart (the installed mods, the Text folder). Values two named
    /// mods both change come back in [`MergeReport::overwritten`]. Shorter than `updates`
    /// leaves the rest unnamed.
    pub owners: Vec<Option<String>>,
    /// The data files of DLC a selected mod blocks, as the game holds them: their rows are
    /// taken out of the copies before the first update, as the game drops the DLC before it
    /// loads the mods (ADR-0039). Empty where no mod blocks a DLC the player owns.
    pub withdrawn: Vec<PathBuf>,
    /// What the game DLL the pack runs does to the database each time the game loads it, done
    /// after the updates so the dump holds what the DLL would leave: `None` for a check, which
    /// dumps nothing the game loads, and for a DLL whose doings are not known.
    pub post_processing: Option<DllPostProcessing>,
    /// Where the full gameplay dump is written (`Override/CIV5Units.xml` in the stage).
    pub gameplay_dump: PathBuf,
    /// Where the localization dump is written (`Override/CIV5Units_Mongol.xml`).
    pub text_dump: PathBuf,
    /// Scratch space owned by the assembler for the working database copies.
    pub scratch_dir: PathBuf,
    /// Where the assembler may keep the databases as the unnamed updates at the front of
    /// `updates` leave them - the installed mods' - to start the next merge from when all that
    /// made them is the same. `None` merges from the start every time.
    pub kept: Option<PathBuf>,
    /// Text tags whose strings the Core needs outside the dump: those the Modpack's map
    /// scripts look up while the game scans them, before the dump is loaded (ADR-0008).
    pub text_tags: Vec<String>,
    /// The stage the merge's progress lines belong to: [`crate::Stage::Modpack`] for a pack,
    /// [`crate::Stage::Check`] when a Mods Deployment only checks its data.
    pub stage: crate::Stage,
    /// Where the pack's sounds go, in the game's own audio files (ADR-0041): `None` for a
    /// check, which writes nothing the game loads.
    pub audio: Option<AudioOverrides>,
}

/// The pack's copies of the game's audio files, which carry its sounds (ADR-0041): the game
/// reads a mod's sound rows only when a mod is activated, and a pack activates none.
#[derive(Debug, Clone)]
pub struct AudioOverrides {
    /// The game's own files the copies start from: Gods and Kings' `Sounds/XML`, in the DLC
    /// Folder's `Expansion`.
    pub game_files: PathBuf,
    /// Where the copies are written: the stage's `Override`, read by file name.
    pub out_dir: PathBuf,
}

/// What a game DLL does to the gameplay database each time the game loads it - its
/// `CvDllDatabaseUtility::PerformDatabasePostProcessing`, in this order: IDs renumbered (Vox
/// Populi's DLL only), `PostDefines` resolved, `ResourceUsage` set, and its own constants
/// written into `Defines`.
///
/// A pack must already hold the result: Lua's `GameDefines` keeps the first value it reads all
/// session, and reads the pack's before the DLL has run - a 43-civ pack with the stock
/// `MAX_MAJOR_CIVS` stops Advanced Setup at 22 players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DllPostProcessing {
    /// `DatabaseRemapper`: each table the `Remapper` table names renumbered 0..n-1.
    pub remap_ids: bool,
    /// A resource a building needs counts as strategic too, not only one a unit needs.
    pub building_resource_usage: bool,
    /// The DLL's own constants, as `Defines` rows.
    pub defines: Vec<(String, i64)>,
}

impl DllPostProcessing {
    /// The game's own DLL (Firaxis): the players' constants, no renumbering.
    pub fn stock() -> Self {
        Self {
            remap_ids: false,
            building_resource_usage: false,
            defines: players(22),
        }
    }

    /// The Community Patch's DLL, 32- or 64-bit, built for `major_civs` majors (22, or 43 with
    /// 43 Civs): `CvDLLUtilDefines.h` and `CvDefines.h`.
    pub fn community_patch(major_civs: i64) -> Self {
        let mut defines = players(major_civs);
        defines.extend(
            [
                ("NUM_CITY_PLOTS", 37),
                ("MIN_CITY_RADIUS", 2),
                ("MAX_CITY_RADIUS", 5),
                ("CITY_HOME_PLOT", 0),
                ("MAX_CITY_DIAMETER", 11),
                ("CITY_PLOTS_RADIUS", 3),
                ("CITY_PLOTS_DIAMETER", 7),
            ]
            .map(|(name, value)| (name.to_owned(), value)),
        );
        Self {
            remap_ids: true,
            building_resource_usage: true,
            defines,
        }
    }
}

/// The player and team constants every DLL writes: 63 civilizations and the barbarians.
fn players(major_civs: i64) -> Vec<(String, i64)> {
    [
        ("MAX_CIV_PLAYERS", 63),
        ("MAX_CIV_TEAMS", 63),
        ("MAX_MAJOR_CIVS", major_civs),
        ("MAX_MINOR_CIVS", 63 - major_civs),
        ("MAX_PLAYERS", 64),
        ("MAX_TEAMS", 64),
        ("BARBARIAN_PLAYER", 63),
        ("BARBARIAN_TEAM", 63),
    ]
    .map(|(name, value)| (name.to_owned(), value))
    .to_vec()
}

/// One string the merge added to the localization database: present after the mods'
/// updates, absent from the base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedText {
    /// The language as the game's tables name it - `en_US`, `DE_DE`, ...
    pub language: String,
    pub tag: String,
    pub text: String,
}

/// What a merge finds besides the two dumps it writes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeReport {
    /// The strings of `job.text_tags` the merge added, in every language that has them - the
    /// game's languages in a fixed order, then by tag.
    pub added_texts: Vec<LocalizedText>,
    /// The Database Validation: each line the game's own check (`ValidateGameDatabase = 1`)
    /// would log for the merged database and does not for the base, in its words and order -
    /// `Invalid Reference on Buildings.Description - "TXT_KEY_X" does not exist in
    /// Language_en_US`. What the mods broke, not what the game ships broken.
    pub validation: Vec<String>,
    /// By position in `validation`: the named mods of the job that wrote the rows each line is
    /// about - added the row, or set the value it points with - in the order of the rows.
    /// Empty where none of them did: the installed mods' doing, or a line about no rows.
    pub written_by: Vec<Vec<String>>,
    /// Each value in the gameplay database that one named mod of the job changed and a later,
    /// different one changed again - the later one's value is what the game gets.
    pub overwritten: Vec<OverwrittenValue>,
    /// Each update file that failed, in the order of `job.updates`. The merge applied it as
    /// the game does and went on with the next (ADR-0046).
    pub failed: Vec<FailedUpdate>,
}

/// A database update file that failed. The game keeps what an `.sql` ran before its failing
/// statement and skips the rest of the file; it takes back an `.xml` that fails anywhere, whole.
/// Either way it goes on with the next file, and the merge does the same (ADR-0046).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedUpdate {
    /// The file, as `job.updates` names it.
    pub path: PathBuf,
    /// The named mod of the job it belongs to; `None` for one of `job.owners` leaves unnamed.
    pub owner: Option<String>,
    /// Whether what the file did before its failure stays: the statements of an `.sql` before
    /// the failing one. Nothing stays of an `.xml`, nor of an `.sql` whose failure took back a
    /// transaction a mod left open.
    pub kept_before: bool,
    /// What went wrong, in the words of a player - "a table it needs is not there" - or empty
    /// where what SQLite said gives a player nothing to act on.
    pub reason: String,
    /// What SQLite or the reader said, for the log, as Database.log has it.
    pub detail: String,
}

/// A value two mods both change: `later` changed it after `earlier` had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverwrittenValue {
    pub earlier: String,
    pub later: String,
    pub table: String,
    /// The row as a player would name it: its `Type`, or the types it joins.
    pub row: String,
    pub column: String,
}

/// One mod the game's Mods menu is to show ticked: its ID, lowercase, and the version the
/// MODS folder holds - the game keys a mod by the pair.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ModTick {
    pub id: String,
    pub version: u32,
}

/// One row of the `Mods` table in the mods database of the game, as a bug report lists it: what
/// the game knows of a mod, and whether the Mods menu has it ticked (ADR-0037).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsTableRow {
    /// The order the game reads the files of the ticked mods in (ADR-0019).
    pub row_id: i64,
    /// As the game wrote it, case and all.
    pub id: String,
    /// As the game stores them: `Version` is a text column, `Enabled` a number, either may be
    /// missing in a row the game did not write.
    pub version: Option<String>,
    pub enabled: Option<i64>,
    /// The `Name` the `ModProperties` of the mod give it, where they give one.
    pub name: Option<String>,
    /// Where the game found the `.modinfo` of the mod: the `EvaluatedPath` of its row in
    /// `ModFiles`, under MODS for a mod of the player, under the folder of the game
    /// (`Assets\DLC\...`) for one of its scenarios.
    pub modinfo: Option<String>,
}

/// Everything the game's own scan writes into its mods database for one mod, worked out from
/// the mod's `.modinfo` the way the game reads it (ticket 19's answer).
///
/// The game keeps a tick only on a mod it does not scan again, and it scans a mod again
/// whenever its `ScannedFiles` row does not name the `.modinfo` at that path with that file
/// time - so after every Deployment. A tick that is to survive the next start needs the whole
/// registration, `ScannedFiles` included; the game then trusts the rows as its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRegistration {
    /// The ID as the `.modinfo` writes it, case and all.
    pub id: String,
    pub version: u32,
    /// The MODS folder as the game spells it, without a trailing `\`:
    /// `C:\users\steamuser\Documents\My Games\Sid Meier's Civilization 5\MODS` under Proton.
    pub mods_root: String,
    /// The mod's folder below MODS, `\`-separated.
    pub folder: String,
    /// The `.modinfo`'s file name.
    pub modinfo: String,
    /// Its last-write time as Windows reports it: 100-nanosecond ticks since 1601.
    pub modinfo_time: u64,
    /// `ModProperties`: each child of `<Properties>`, name and text.
    pub properties: Vec<(String, String)>,
    /// `ModFiles`, the `.modinfo` itself last, as the game lists it.
    pub files: Vec<RegisteredFile>,
    /// `ModActions`: the lifecycle element (`OnModActivated`), the action, its parameter.
    pub actions: Vec<(String, String, String)>,
    pub entry_points: Vec<RegisteredEntryPoint>,
    /// `ModRelationships`: `<Mod>` lines under `<Dependencies>`, `<References>`, `<Blocks>`.
    pub relationships: Vec<RegisteredRelationship>,
    /// `DlcRelationships`: the `<Dlc>` lines there.
    pub dlc_relationships: Vec<RegisteredRelationship>,
    /// `GameVersionRelationships`: the `<Game>` lines there - type, minimum and maximum.
    pub game_versions: Vec<(i64, String, String)>,
}

impl ModRegistration {
    pub fn tick(&self) -> ModTick {
        ModTick {
            id: self.id.to_ascii_lowercase(),
            version: self.version,
        }
    }
}

/// One `ModFiles` row: the path as the `.modinfo` writes it (its `/` kept), the md5 it states,
/// and whether the game imports it into its virtual file system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredFile {
    pub path: String,
    pub md5: Option<String>,
    pub import: i64,
}

/// One `ModEntryPoints` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredEntryPoint {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub file: Option<String>,
}

/// One `ModRelationships` or `DlcRelationships` row. `kind` is the game's: 2 for a
/// dependency, 1 for a reference, -1 for a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredRelationship {
    pub kind: i64,
    pub id: String,
    pub min_version: Option<String>,
    pub max_version: Option<String>,
    pub title: Option<String>,
}

/// What writing the Launch ticks into the game's mods database did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TicksWritten {
    /// Every tick the database now holds, sorted.
    pub ticked: Vec<ModTick>,
    /// The ticks whose mod the game would have scanned again - new to it, or changed since -
    /// and that were written whole. Sorted.
    pub registered: Vec<ModTick>,
}

/// What unticking what a Modpack holds did in the mods database of the game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModsUnticked {
    /// Of the IDs given, the ones the database had ticked, which are unticked now. Sorted.
    pub unticked: Vec<String>,
    /// Every tick the database still holds, sorted.
    pub ticked: Vec<ModTick>,
}

/// Boundary three: the Modpack's database merge, and the other SQLite work - the Launch
/// ticks in the game's mods database (ticket 25).
///
/// A separate boundary for the same reason the toolchain is one: the work needs machinery -
/// a SQLite engine - that must stay out of the dependency-free Core, and tests need to
/// stand in a fake for it.
pub trait ModpackAssembler: Send + Sync {
    /// Whether `gameplay_db` is a usable Modpack base - see [`CacheState`].
    fn cache_state(&self, gameplay_db: &std::path::Path) -> Result<CacheState, BoundaryError>;

    /// Apply the updates to copies of the base databases, write both dumps, and run the
    /// Database Validation on the result - see [`MergeReport`].
    fn merge_and_dump(
        &self,
        job: &ModpackDatabaseJob,
        progress: &ProgressReporter,
    ) -> Result<MergeReport, BoundaryError>;

    /// Every table of `database` by name, sorted, with a digest of its shape and its rows -
    /// the rows in an order of their own values, so two files that hold the same data give the
    /// same digests however each is laid out. What else the schema holds - indexes, triggers,
    /// views - is one entry of its own. Read-only. An assembler with no SQLite engine has
    /// none to give, and two files are then told apart byte for byte only.
    fn table_digests(
        &self,
        _database: &std::path::Path,
    ) -> Result<Vec<(String, String)>, BoundaryError> {
        Ok(Vec::new())
    }

    /// The mods `mods_database` (the game's `cache/Civ5ModsDatabase.db`) has ticked in the Mods
    /// menu, sorted; `None` when there is no such file. Read-only.
    fn read_mod_ticks(
        &self,
        mods_database: &std::path::Path,
    ) -> Result<Option<Vec<ModTick>>, BoundaryError>;

    /// Every row of the `Mods` table of `mods_database` (`cache/Civ5ModsDatabase.db` of the
    /// game) in `RowID` order, for a bug report; `None` when there is no such file. Opened
    /// read-only, never written: safe while the game runs and holds the file, and a database
    /// the game left mid-write is an error, not rolled back. An assembler with no SQLite engine
    /// has none to give.
    fn mods_table(
        &self,
        _mods_database: &std::path::Path,
    ) -> Result<Option<Vec<ModsTableRow>>, BoundaryError> {
        Ok(None)
    }

    /// Make `ticked` exactly what the Mods menu shows ticked, as a Launch without a Modpack
    /// does: tick these, untick the rest. On a mod whose scan the game would keep - its row
    /// there, its `ScannedFiles` row naming this `.modinfo` with this time - only the tick
    /// changes; any other is written whole, as the game's scan would write it (ticket 19).
    /// Never called while the game runs.
    fn write_mod_ticks(
        &self,
        mods_database: &std::path::Path,
        ticked: &[ModRegistration],
    ) -> Result<TicksWritten, BoundaryError>;

    /// Put the rows of the mods `mods_database` has ticked in the order [`Self::write_mod_ticks`]
    /// leaves them - the order of the scan the game runs, by folder (ADR-0019) - and change
    /// nothing else: no tick, no untick, and not the time the file was last written, which
    /// ADR-0011 rule 3 reads. Whether the order changed; a database already in that order is
    /// not written. Never called while the game runs. An assembler with no SQLite engine has no
    /// rows to put in order.
    fn order_mod_ticks(&self, _mods_database: &std::path::Path) -> Result<bool, BoundaryError> {
        Ok(false)
    }

    /// With a Modpack deployed: untick every version of each mod `held` names, by ID, and leave
    /// every other tick as the game has it - mods outside the pack, which the player ticked in
    /// the Mods menu to load through it. Of `kept`, the rows still ticked are put in the order
    /// the game writes them in when it scans, as [`Self::write_mod_ticks`] puts the rows it ticks;
    /// nothing else of theirs changes, and nothing is registered. The one access to the file,
    /// opened to be written: only that rolls back the journal a game that crashed while writing
    /// it leaves. Where there is no file, none is made: a database the game has not made yet
    /// has nothing ticked. Never called while the game runs.
    fn untick_mods(
        &self,
        mods_database: &std::path::Path,
        held: &[String],
        kept: &[ModRegistration],
    ) -> Result<ModsUnticked, BoundaryError>;
}
