//! Shared scaffolding for the Core-seam tests.
//!
//! House style: a test gets a fixture repository and temporary
//! MODS/DLC/Text directories, runs an Install Configuration through the public Core API, and
//! asserts on the resulting file tree. Nothing here reaches into the Core.
//!
//! The two injected boundaries are faked: [`FixtureSourceProvider`] hands back a
//! committed fixture tree, [`MarkerToolchainRunner`] writes a recognisable marker instead of
//! compiling. So the fast suite never clones, downloads, or compiles anything.

// Each integration test file compiles its own copy of this module, and none of them uses all
// of it - the failure providers belong to `deployment.rs`, the matrix constants to `matrix.rs`.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    BoundaryError, BuildRequest, CacheState, GameFolders, InstallationSource, MaterializedSource,
    ModpackAssembler, ModpackDatabaseJob, ProgressReporter, SourceProvider, Stage, ToolchainRunner,
};

/// The miniature Community-Patch-DLL layout committed under `tests/fixtures/`.
pub fn miniature_repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/miniature-repo")
}

/// Serves a fixture tree as-is, the way the Local Repo provider will.
pub struct FixtureSourceProvider {
    root: PathBuf,
    /// What this provider answers about the DLLs checked into the tree - what the real
    /// Upstream Cache decides with one API call about the commit being installed.
    shipped_dll_is_current: bool,
    /// What the real Local Repo provider reads from git; `None` is a tree git cannot name.
    git_description: Option<String>,
    /// The 64-bit patch's releases and the one installer every release unpacks to; `None`
    /// is a provider without the network, as the trait's default.
    patch64: Option<(civ5vp_core::Patch64Catalog, civ5vp_core::Patch64Payload)>,
}

impl FixtureSourceProvider {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            // The Local-Repo answer, and the one every existing test wants: a working tree
            // has no commit that could vouch for the DLL sitting in it.
            shipped_dll_is_current: false,
            git_description: None,
            patch64: None,
        }
    }

    /// The same fixture tree, with the 64-bit patch's releases `catalog`; whichever of them
    /// is asked for unpacks to `payload`, its release named as asked.
    #[must_use]
    pub fn with_patch64(
        mut self,
        catalog: civ5vp_core::Patch64Catalog,
        payload: civ5vp_core::Patch64Payload,
    ) -> Self {
        self.patch64 = Some((catalog, payload));
        self
    }

    /// The same fixture tree, standing in for a checkout git can name.
    #[must_use]
    pub fn with_git_description(mut self, description: &str) -> Self {
        self.git_description = Some(description.to_owned());
        self
    }

    /// The same fixture tree, standing in for a Release commit: the checked-in DLLs are the
    /// ones this Version was released with, so the Core may deploy them instead of building.
    pub fn at_a_release_commit(root: PathBuf) -> Self {
        Self {
            root,
            shipped_dll_is_current: true,
            git_description: None,
            patch64: None,
        }
    }
}

/// The one file of the fixture's DLL source.
pub const FIXTURE_PLOT_CPP: &str = "first\nsecond\nthird\nlast\n";

impl SourceProvider for FixtureSourceProvider {
    fn patch64_releases(
        &self,
        _progress: &ProgressReporter,
    ) -> Result<civ5vp_core::Patch64Catalog, BoundaryError> {
        match &self.patch64 {
            Some((catalog, _)) => Ok(catalog.clone()),
            None => Err(BoundaryError::new(
                "Could not look up the 64-bit patch's releases.",
                "fixture provider: no patch64",
            )),
        }
    }

    /// The source a DLL mod was made from, for another release than the installed one: the
    /// fixture source before [`FIXTURE_PLOT_CPP`]'s last line changed.
    fn materialize_patch64_files(
        &self,
        _commit: &str,
        paths: &[String],
        into: &Path,
        _progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        for path in paths.iter().filter(|path| path.ends_with("CvPlot.cpp")) {
            let to = into.join(path);
            fs::create_dir_all(to.parent().unwrap())
                .and_then(|()| fs::write(&to, FIXTURE_PLOT_CPP.replace("last", "last before")))
                .map_err(|err| BoundaryError::new("The fixture failed.", err.to_string()))?;
        }
        Ok(())
    }

    /// Line by line, for files whose sides have as many lines as each other: enough to tell a
    /// merge from a conflict. The real one is tested where it is (`civ5vp-sources`).
    fn merge_source(
        &self,
        base: &[u8],
        ours: &[u8],
        theirs: &[u8],
    ) -> Result<civ5vp_core::SourceMerge, BoundaryError> {
        let lines = |text: &[u8]| -> Vec<Vec<u8>> {
            text.split_inclusive(|byte| *byte == b'\n').map(<[u8]>::to_vec).collect()
        };
        let (base, ours, theirs) = (lines(base), lines(ours), lines(theirs));
        assert!(base.len() == ours.len() && base.len() == theirs.len());
        let mut merged = Vec::new();
        for (index, line) in base.iter().enumerate() {
            let (our, their) = (&ours[index], &theirs[index]);
            if our != line && their != line && our != their {
                return Ok(civ5vp_core::SourceMerge::Conflict { line: index + 1 });
            }
            merged.extend_from_slice(if our == line { their } else { our });
        }
        Ok(civ5vp_core::SourceMerge::Merged(merged))
    }

    /// The Core only hands the text over: the package of the release whose text it is.
    fn read_patch64_package(
        &self,
        text: &str,
    ) -> Option<std::sync::Arc<civ5vp_core::Patch64Package>> {
        let (catalog, _) = self.patch64.as_ref()?;
        catalog
            .releases()
            .iter()
            .filter_map(|release| release.package.clone())
            .find(|package| package.text == text)
    }

    /// A stand-in for the patch's source: a folder holding the fork commit's name and
    /// [`FIXTURE_PLOT_CPP`], with a Windows checkout's line ends.
    fn materialize_patch64_source(
        &self,
        release: &civ5vp_core::Patch64Release,
        fork_commit: &str,
        _tools_commit: Option<&str>,
        _progress: &ProgressReporter,
    ) -> Result<PathBuf, BoundaryError> {
        let root = std::env::temp_dir()
            .join(format!(
                "civ5vp-fixture-patch64-source-{}",
                std::process::id()
            ))
            .join(&release.tag);
        // Shared by the tests of one process: written once, never while another reads it.
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _writing = WRITING.lock();
        if fs::read_to_string(root.join("FORK_COMMIT")).is_ok_and(|text| text == fork_commit) {
            return Ok(root);
        }
        fs::create_dir_all(&root)
            .and_then(|()| fs::create_dir_all(root.join("CvGameCoreDLL_Expansion2")))
            .and_then(|()| {
                fs::write(
                    root.join("CvGameCoreDLL_Expansion2/CvPlot.cpp"),
                    FIXTURE_PLOT_CPP.replace('\n', "\r\n"),
                )
            })
            .and_then(|()| fs::write(root.join("FORK_COMMIT"), fork_commit))
            .map_err(|err| BoundaryError::new("The fixture source failed.", err.to_string()))?;
        Ok(root)
    }

    /// A stand-in for the release's profile: a file of its name, where the release has one
    /// for this source.
    fn patch64_profile(
        &self,
        release: &civ5vp_core::Patch64Release,
        fork_commit: &str,
        _progress: &ProgressReporter,
    ) -> Result<Option<PathBuf>, BoundaryError> {
        let Some(profile) = release.profile.as_ref().filter(|p| p.is_for(fork_commit)) else {
            return Ok(None);
        };
        let root = std::env::temp_dir().join(format!(
            "civ5vp-fixture-patch64-profile-{}",
            std::process::id()
        ));
        let path = root.join(&profile.asset_name);
        fs::create_dir_all(&root)
            .and_then(|()| fs::write(&path, "profile"))
            .map_err(|err| BoundaryError::new("The fixture profile failed.", err.to_string()))?;
        Ok(Some(path))
    }

    fn materialize_patch64(
        &self,
        release: &civ5vp_core::Patch64Release,
        _forty_three_civs: bool,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::Patch64Payload, BoundaryError> {
        progress.report(
            Stage::Fetch,
            format!("Fixture 64-bit patch {}.", release.label),
        );
        match &self.patch64 {
            Some((_, payload)) => {
                let mut payload = payload.clone();
                // Its notice names the release, as a real one's does.
                if release.label != payload.release.label {
                    let version = release.vp_release.trim_start_matches("Release-");
                    let notice = format!(
                        "Vox Populi 64-bit patch {}, for Vox Populi {version}\n",
                        release.label
                    );
                    for pack in &mut payload.packs {
                        fs::write(pack.root.join("VP64-NOTICE.txt"), &notice).unwrap();
                        for (name, hash) in &mut pack.files {
                            if name == "VP64-NOTICE.txt" {
                                *hash = sha256_of(notice.as_bytes());
                            }
                        }
                    }
                }
                payload.release = release.clone();
                Ok(payload)
            }
            None => Err(BoundaryError::new(
                "Could not download the 64-bit patch.",
                "fixture provider: no patch64",
            )),
        }
    }

    fn on_disk(&self, _source: &InstallationSource) -> Option<PathBuf> {
        Some(self.root.clone())
    }

    fn materialize(
        &self,
        _source: &InstallationSource,
        progress: &ProgressReporter,
    ) -> Result<MaterializedSource, BoundaryError> {
        progress.report(Stage::Fetch, "Using the fixture repository.");
        // Content-derived, the way the Local Repo provider does it - so a test that edits a
        // fixture source file really changes the identity the Core sees.
        let source_identity = civ5vp_core::dll_source_identity(&self.root).map_err(|path| {
            BoundaryError::new(
                "A fixture file could not be read.",
                format!("unreadable: {}", path.display()),
            )
        })?;
        Ok(MaterializedSource {
            root: self.root.clone(),
            source_identity,
            git_description: self.git_description.clone(),
        })
    }

    fn shipped_dll_is_current(
        &self,
        _source: &InstallationSource,
        dll_path: &str,
        progress: &ProgressReporter,
    ) -> Result<bool, BoundaryError> {
        // Only about a file that is really there - the real provider asks about a path in a
        // commit, and a path no commit ever held answers no.
        let present = self.root.join(dll_path).is_file();
        progress.report(
            Stage::Fetch,
            format!("Fixture: {dll_path} present={present}."),
        );
        Ok(self.shipped_dll_is_current && present)
    }

    fn available_versions(
        &self,
        _progress: &ProgressReporter,
    ) -> Result<civ5vp_core::VersionCatalog, BoundaryError> {
        // The catalog a fixture upstream would advertise: two Releases and a master.
        Ok(civ5vp_core::VersionCatalog::from_remote_refs([
            ("refs/tags/Release-2.0", "b".repeat(40)),
            ("refs/tags/Release-1.0", "a".repeat(40)),
            ("refs/heads/master", "c".repeat(40)),
        ]))
    }

    fn unofficial_versions(
        &self,
        releases: &[String],
        _progress: &ProgressReporter,
    ) -> Result<Vec<civ5vp_core::UnofficialVersion>, BoundaryError> {
        // Two changes after each Release named, oldest range first, one with a summary far
        // too long for any dropdown - the shape the shell has to cope with.
        let mut versions = Vec::new();
        for (index, release) in releases.iter().enumerate().rev() {
            let base = release.trim_start_matches("Release-").to_owned();
            versions.push(civ5vp_core::UnofficialVersion {
                label: format!("{base}.01"),
                summary: "Fix a promotion".to_owned(),
                commit: char::from(b'c' + index as u8).to_string().repeat(40),
            });
            versions.push(civ5vp_core::UnofficialVersion {
                label: format!("{base}.02"),
                summary: "A very long commit message that certainly does not fit into the \
                          width of any dropdown a version picker could reasonably draw"
                    .to_owned(),
                commit: char::from(b'A' + index as u8).to_string().repeat(40),
            });
        }
        Ok(versions)
    }

    fn materialize_luajit(&self, progress: &ProgressReporter) -> Result<PathBuf, BoundaryError> {
        progress.report(Stage::Fetch, "Using a fixture LuaJIT source tree.");
        // Empty, and not inside the committed fixture: nothing in the fast suite compiles
        // LuaJIT, so only the two directories the build looks for need to exist.
        let root = std::env::temp_dir().join("civ5vp-fixture-luajit");
        for directory in ["src", "dynasm"] {
            fs::create_dir_all(root.join(directory)).map_err(|err| {
                BoundaryError::new(
                    "The fixture LuaJIT source folder could not be prepared.",
                    format!("fixture provider: {err}"),
                )
            })?;
        }
        Ok(root)
    }
}

/// A source provider that always fails, for the abort-before-touch case.
pub struct FailingSourceProvider;

impl SourceProvider for FailingSourceProvider {
    fn materialize(
        &self,
        _source: &InstallationSource,
        _progress: &ProgressReporter,
    ) -> Result<MaterializedSource, BoundaryError> {
        Err(BoundaryError::new(
            "Could not download the mod files. Check your internet connection and try again.",
            "fake provider: simulated network failure",
        ))
    }

    fn available_versions(
        &self,
        _progress: &ProgressReporter,
    ) -> Result<civ5vp_core::VersionCatalog, BoundaryError> {
        Err(BoundaryError::new(
            "Could not look up the available versions. Check your internet connection and \
             try again.",
            "fake provider: simulated network failure",
        ))
    }

    fn unofficial_versions(
        &self,
        _releases: &[String],
        _progress: &ProgressReporter,
    ) -> Result<Vec<civ5vp_core::UnofficialVersion>, BoundaryError> {
        Err(BoundaryError::new(
            "Could not look up the changes around the newest releases. Check your internet \
             connection and try again.",
            "fake provider: simulated network failure",
        ))
    }

    fn materialize_luajit(&self, _progress: &ProgressReporter) -> Result<PathBuf, BoundaryError> {
        Err(BoundaryError::new(
            "Could not download the LuaJIT source. Check your internet connection and try \
             again.",
            "fake provider: simulated network failure",
        ))
    }
}

/// What [`FixtureModpackAssembler`] writes instead of the real database dumps.
pub const GAMEPLAY_DUMP_MARKER: &str = "marker standing in for the merged gameplay dump";
pub const TEXT_DUMP_MARKER: &str = "marker standing in for the merged text dump";

/// The third boundary, faked: reads a marker instead of a database, writes
/// markers instead of dumps, and remembers every job so a test can assert what crossed
/// the seam.
pub struct FixtureModpackAssembler {
    jobs: std::sync::Arc<std::sync::Mutex<Vec<ModpackDatabaseJob>>>,
    /// What the merge's Database Validation "finds": none unless a test asks for some.
    validation: Vec<String>,
    /// By line of `validation`, the mods it says wrote what the line is about.
    written_by: Vec<Vec<String>>,
    /// What it says two mods both changed: nothing unless a test asks.
    overwritten: Vec<civ5vp_core::OverwrittenValue>,
    /// The mods each `untick_mods` was handed to put in folder order, as ID and the folder as
    /// the game spells it.
    kept: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
    /// Which update files of a job it says failed: none unless a test asks.
    failing: Option<fn(&ModpackDatabaseJob) -> Vec<civ5vp_core::FailedUpdate>>,
}

impl FixtureModpackAssembler {
    pub fn new() -> (
        Self,
        std::sync::Arc<std::sync::Mutex<Vec<ModpackDatabaseJob>>>,
    ) {
        let jobs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        (
            Self {
                jobs: jobs.clone(),
                validation: Vec::new(),
                written_by: Vec::new(),
                overwritten: Vec::new(),
                kept: std::sync::Arc::default(),
                failing: None,
            },
            jobs,
        )
    }

    /// One whose merge reports these validation lines.
    pub fn finding(validation: &[&str]) -> Self {
        Self {
            validation: validation.iter().map(|line| (*line).to_owned()).collect(),
            written_by: vec![Vec::new(); validation.len()],
            ..Self::ignored()
        }
    }

    /// One whose merge reports these validation lines, each with the mods that wrote it.
    pub fn finding_by(validation: &[(&str, &[&str])]) -> Self {
        Self {
            validation: validation.iter().map(|(line, _)| (*line).to_owned()).collect(),
            written_by: validation
                .iter()
                .map(|(_, mods)| mods.iter().map(|name| (*name).to_owned()).collect())
                .collect(),
            ..Self::ignored()
        }
    }

    /// One whose merge says these values were changed by two mods.
    pub fn overwriting(overwritten: Vec<civ5vp_core::OverwrittenValue>) -> Self {
        Self {
            overwritten,
            ..Self::ignored()
        }
    }

    /// This one, its merge also saying these values were changed by two mods.
    pub fn with_overwritten(mut self, overwritten: Vec<civ5vp_core::OverwrittenValue>) -> Self {
        self.overwritten = overwritten;
        self
    }

    /// One whose merge says the update files that `failing` picks out of each job failed, as
    /// the real merge says a file it applied as the game does (ADR-0046).
    pub fn failing(failing: fn(&ModpackDatabaseJob) -> Vec<civ5vp_core::FailedUpdate>) -> Self {
        Self {
            failing: Some(failing),
            ..Self::ignored()
        }
    }

    /// The common case: the recorded jobs are not asserted on.
    pub fn ignored() -> Self {
        Self::new().0
    }

    /// What every `untick_mods` was handed to put in folder order, as ID and the folder as the
    /// game spells it, in the order handed.
    pub fn kept(&self) -> std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>> {
        self.kept.clone()
    }
}

impl ModpackAssembler for FixtureModpackAssembler {
    fn cache_state(&self, gameplay_db: &Path) -> Result<CacheState, BoundaryError> {
        // A cache fixture says what it is: a file containing "modded" is one a modded
        // session wrote.
        let text = fs::read_to_string(gameplay_db).map_err(|err| {
            BoundaryError::new(
                "The database cache of the game could not be read.",
                format!("fake assembler: {err}"),
            )
        })?;
        if text.contains("modded") {
            Ok(CacheState::Modded)
        } else {
            Ok(CacheState::Pristine)
        }
    }

    fn merge_and_dump(
        &self,
        job: &ModpackDatabaseJob,
        progress: &ProgressReporter,
    ) -> Result<civ5vp_core::MergeReport, BoundaryError> {
        progress.report(job.stage, "Faking the database merge.");
        let write = |path: &Path, marker: &str| {
            fs::write(path, marker).map_err(|err| {
                BoundaryError::new(
                    "The Modpack databases could not be written.",
                    format!("fake assembler could not write the marker: {err}"),
                )
            })
        };
        write(&job.gameplay_dump, GAMEPLAY_DUMP_MARKER)?;
        write(&job.text_dump, TEXT_DUMP_MARKER)?;
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.push(job.clone());
        }
        // Every requested tag the fixture's mods "added", worded so a test can recognise it.
        Ok(civ5vp_core::MergeReport {
            added_texts: job
                .text_tags
                .iter()
                .map(|tag| civ5vp_core::LocalizedText {
                    language: "en_US".to_owned(),
                    tag: tag.clone(),
                    text: format!("{tag} & text"),
                })
                .collect(),
            validation: self.validation.clone(),
            written_by: self.written_by.clone(),
            overwritten: self.overwritten.clone(),
            failed: self.failing.map(|failing| failing(job)).unwrap_or_default(),
        })
    }

    fn read_mod_ticks(
        &self,
        mods_database: &Path,
    ) -> Result<Option<Vec<civ5vp_core::ModTick>>, BoundaryError> {
        // The fake database is text, one row per line: `<id> <version> <enabled 0|1>`.
        let Ok(text) = fs::read_to_string(mods_database) else {
            return Ok(None);
        };
        let mut ticks: Vec<civ5vp_core::ModTick> = fake_rows(&text)
            .into_iter()
            .filter(|(_, _, enabled)| *enabled)
            .map(|(id, version, _)| civ5vp_core::ModTick { id, version })
            .collect();
        ticks.sort();
        Ok(Some(ticks))
    }

    fn write_mod_ticks(
        &self,
        mods_database: &Path,
        ticked: &[civ5vp_core::ModRegistration],
    ) -> Result<civ5vp_core::TicksWritten, BoundaryError> {
        let ticks: Vec<civ5vp_core::ModTick> = ticked.iter().map(|mod_| mod_.tick()).collect();
        let mut rows = fake_rows(&fs::read_to_string(mods_database).unwrap_or_default());
        let mut registered = Vec::new();
        for row in &mut rows {
            row.2 = false;
        }
        for tick in &ticks {
            match rows
                .iter_mut()
                .find(|(id, version, _)| *id == tick.id && *version == tick.version)
            {
                Some(row) => row.2 = true,
                None => {
                    rows.push((tick.id.clone(), tick.version, true));
                    registered.push(tick.clone());
                }
            }
        }
        let text: String = rows
            .iter()
            .map(|(id, version, enabled)| format!("{id} {version} {}\n", u8::from(*enabled)))
            .collect();
        if let Some(cache) = mods_database.parent() {
            let _ = fs::create_dir_all(cache);
        }
        fs::write(mods_database, text).map_err(|err| {
            BoundaryError::new(
                "Could not tick the mods in the Mods menu.",
                format!("fake assembler: {err}"),
            )
        })?;
        let mut ticked: Vec<civ5vp_core::ModTick> = rows
            .into_iter()
            .filter(|(_, _, enabled)| *enabled)
            .map(|(id, version, _)| civ5vp_core::ModTick { id, version })
            .collect();
        ticked.sort();
        registered.sort();
        Ok(civ5vp_core::TicksWritten { ticked, registered })
    }

    /// The fake rows name no folder to order them by: whether there was a database to put in
    /// order is all it says, so a test sees the Core ask for the one in the cache of the game.
    fn order_mod_ticks(&self, mods_database: &Path) -> Result<bool, BoundaryError> {
        Ok(mods_database.is_file())
    }

    fn untick_mods(
        &self,
        mods_database: &Path,
        held: &[String],
        kept: &[civ5vp_core::ModRegistration],
    ) -> Result<civ5vp_core::ModsUnticked, BoundaryError> {
        // Kept for the test to read: the rows of the fake have no numbers to put in order.
        self.kept.lock().unwrap().extend(
            kept.iter()
                .map(|mod_| (mod_.id.clone(), format!("{}\\{}", mod_.mods_root, mod_.folder))),
        );
        let Ok(text) = fs::read_to_string(mods_database) else {
            return Ok(civ5vp_core::ModsUnticked::default());
        };
        let mut rows = fake_rows(&text);
        let mut unticked = Vec::new();
        for row in &mut rows {
            if row.2 && held.contains(&row.0) {
                row.2 = false;
                unticked.push(row.0.clone());
            }
        }
        let text: String = rows
            .iter()
            .map(|(id, version, enabled)| format!("{id} {version} {}\n", u8::from(*enabled)))
            .collect();
        fs::write(mods_database, text).map_err(|err| {
            BoundaryError::new(
                "Could not untick the mods in the Mods menu.",
                format!("fake assembler: {err}"),
            )
        })?;
        let mut ticked: Vec<civ5vp_core::ModTick> = rows
            .into_iter()
            .filter(|(_, _, enabled)| *enabled)
            .map(|(id, version, _)| civ5vp_core::ModTick { id, version })
            .collect();
        ticked.sort();
        unticked.sort();
        unticked.dedup();
        Ok(civ5vp_core::ModsUnticked { unticked, ticked })
    }
}

/// The rows of a fake mods database: `<id> <version> <enabled 0|1>` per line.
fn fake_rows(text: &str) -> Vec<(String, u32, bool)> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((
                fields.next()?.to_owned(),
                fields.next()?.parse().ok()?,
                fields.next()? == "1",
            ))
        })
        .collect()
}

/// What [`MarkerToolchainRunner`] writes instead of a real DLL.
pub const DLL_MARKER: &str = "marker artifact standing in for the Built DLL";

/// Writes a marker file where the Built DLL would go.
pub struct MarkerToolchainRunner;

impl ToolchainRunner for MarkerToolchainRunner {
    fn build_dll(
        &self,
        request: &BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        progress.report(Stage::Build, "Faking a DLL build.");
        fs::write(&request.output_path, DLL_MARKER).map_err(|err| {
            BoundaryError::new(
                "The DLL build failed.",
                format!("fake runner could not write the marker: {err}"),
            )
        })
    }

    fn build_luajit(
        &self,
        request: &civ5vp_core::LuaJitBuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        progress.report(Stage::Build, "Faking a LuaJIT build.");
        if let Some(parent) = request.output_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&request.output_path, LUAJIT_MARKER).map_err(|err| {
            BoundaryError::new(
                "The LuaJIT engine could not be built.",
                format!("fake runner could not write the marker: {err}"),
            )
        })
    }

    fn toolchain_identity(&self) -> String {
        "fake-toolchain-0".to_owned()
    }

    /// Nothing here reads a flag file, so there is never an override to report.
    fn dll_flag_override(&self) -> Option<String> {
        None
    }

    /// A marker x64 DLL naming what it was asked for, so a test can see the request.
    fn build_patch64_dll(
        &self,
        request: &civ5vp_core::Patch64BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        progress.report(Stage::Build, "Faking a 64-bit DLL build.");
        let fork = fs::read_to_string(request.source_root.join("FORK_COMMIT")).unwrap_or_default();
        let profile = request
            .profile
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| format!(" with {}", name.to_string_lossy()))
            .unwrap_or_default();
        // With mods, their changes and what they added.
        let mods = request.mods.as_ref().map_or_else(String::new, |mods| {
            let plot = request.source_root.join("CvGameCoreDLL_Expansion2/CvPlot.cpp");
            format!(
                "\nmods {} added {:?}\n{}",
                mods.tag,
                mods.added_sources,
                fs::read_to_string(plot).unwrap_or_default()
            )
        });
        if mods.contains("does not compile") {
            return Err(BoundaryError::new("A source file does not compile.", "CvPlot.cpp(2)"));
        }
        let defines: String = request
            .marker_defines
            .iter()
            .flatten()
            .map(|(header, defines)| format!(" {header}:{}", defines.join(",")))
            .collect();
        fs::write(
            &request.output_path,
            format!(
                "{PATCH64_DLL_MARKER} {fork} {}{profile}{defines}{mods}",
                request.cpp_standard.token()
            ),
        )
        .map_err(|err| BoundaryError::new("The 64-bit DLL build failed.", err.to_string()))
    }

    fn patch64_toolchain_identity(&self) -> String {
        "llvm-0.0.1+fake-x64-toolchain-0".to_owned()
    }
}

/// What the fake runner's 64-bit DLL starts with.
pub const PATCH64_DLL_MARKER: &str = "fake x64 DLL from";

/// What [`MarkerToolchainRunner`] writes instead of a real Lua engine.
pub const LUAJIT_MARKER: &str = "marker artifact standing in for the LuaJIT engine";

/// Builds the DLL happily and fails only on the engine - the shape that proves Sync never
/// starts when the *second* thing that can fail does.
pub struct FailingLuaJitToolchainRunner;

impl ToolchainRunner for FailingLuaJitToolchainRunner {
    fn build_dll(
        &self,
        request: &BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        MarkerToolchainRunner.build_dll(request, progress)
    }

    fn build_luajit(
        &self,
        _request: &civ5vp_core::LuaJitBuildRequest,
        _progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        Err(BoundaryError::new(
            "The LuaJIT engine could not be built, so the game was not changed.",
            "fake runner: simulated LuaJIT compile failure",
        ))
    }

    fn toolchain_identity(&self) -> String {
        "fake-toolchain-0".to_owned()
    }

    /// Nothing here reads a flag file, so there is never an override to report.
    fn dll_flag_override(&self) -> Option<String> {
        None
    }
}

/// A [`MarkerToolchainRunner`] that also counts how often it is asked to build - how the
/// fingerprint tests observe, from outside the Core, whether the build was skipped.
///
/// The counter is shared: the Core takes the runner by `Box`, so the test keeps a clone of
/// the `Arc` and reads it after the fact. `identity` is configurable because a different
/// Toolchain version must invalidate the fingerprint.
pub struct CountingToolchainRunner {
    pub builds: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    pub identity: String,
    /// Every Build Configuration the boundary was asked for, in order.
    pub configurations: std::sync::Arc<std::sync::Mutex<Vec<civ5vp_core::BuildConfiguration>>>,
    /// Every version string the boundary was asked to compile in, in order.
    pub version_strings: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Stands in for a maintainer's `dll-flags.txt` sitting beside the installer.
    pub flag_override: Option<String>,
}

impl CountingToolchainRunner {
    pub fn new(identity: &str) -> (Self, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let builds = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        (
            Self {
                builds: std::sync::Arc::clone(&builds),
                identity: identity.to_owned(),
                configurations: std::sync::Arc::default(),
                version_strings: std::sync::Arc::default(),
                flag_override: None,
            },
            builds,
        )
    }

    /// The same runner reporting an optimisation override, as the real one does when
    /// `dll-flags.txt` is beside the installer executable.
    #[must_use]
    pub fn with_flag_override(mut self, flags: &str) -> Self {
        self.flag_override = Some(flags.to_owned());
        self
    }
}

impl ToolchainRunner for CountingToolchainRunner {
    fn build_dll(
        &self,
        request: &BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        self.builds
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut seen) = self.configurations.lock() {
            seen.push(request.build_configuration);
        }
        if let Ok(mut seen) = self.version_strings.lock() {
            seen.push(request.version_string.clone());
        }
        MarkerToolchainRunner.build_dll(request, progress)
    }

    fn build_luajit(
        &self,
        request: &civ5vp_core::LuaJitBuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        MarkerToolchainRunner.build_luajit(request, progress)
    }

    fn toolchain_identity(&self) -> String {
        self.identity.clone()
    }

    fn dll_flag_override(&self) -> Option<String> {
        self.flag_override.clone()
    }
}

/// A toolchain runner that always fails, for the abort-before-touch case.
pub struct FailingToolchainRunner;

impl ToolchainRunner for FailingToolchainRunner {
    fn build_dll(
        &self,
        _request: &BuildRequest,
        _progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        Err(BoundaryError::new(
            "The DLL could not be built.",
            "fake runner: simulated compile failure",
        ))
    }

    fn build_luajit(
        &self,
        _request: &civ5vp_core::LuaJitBuildRequest,
        _progress: &ProgressReporter,
    ) -> Result<(), BoundaryError> {
        Err(BoundaryError::new(
            "The LuaJIT engine could not be built.",
            "fake runner: simulated compile failure",
        ))
    }

    fn toolchain_identity(&self) -> String {
        "fake-toolchain-0".to_owned()
    }

    /// Nothing here reads a flag file, so there is never an override to report.
    fn dll_flag_override(&self) -> Option<String> {
        None
    }
}

/// Temporary MODS / DLC / Text directories laid out the way a real install has them, plus a
/// work directory for the Core.
pub struct GameFixture {
    temp: tempfile::TempDir,
    /// Inside the temporary directory: `game`, or a Proton prefix's `drive_c` path to it.
    root: PathBuf,
}

impl GameFixture {
    pub fn new() -> Self {
        Self::at("game")
    }

    /// The game's folders inside a Proton prefix, where the game - a Windows program - sees
    /// them under `C:\`. What Launch needs to spell paths the game's way.
    pub fn in_a_proton_prefix() -> Self {
        Self::at("compatdata/8930/pfx/drive_c/users/steamuser/game")
    }

    fn at(relative: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join(relative);
        let fixture = Self { temp, root };
        for folder in [
            fixture.game_root().join("MODS"),
            fixture.game_root().join("DLC"),
            fixture.game_root().join("Text"),
            // The Documents side of a real install has these beside MODS and Text. `cache` is
            // cleared after every Deployment; `ModUserData` holds the player's own mod saves
            // and is never touched.
            fixture.game_root().join("cache"),
            fixture.game_root().join("ModUserData"),
            fixture.work_dir(),
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        fixture
    }

    /// Everything the installer may see. The three game folders live under here so a single
    /// listing can prove that nothing outside the Claimed Folders moved.
    pub fn game_root(&self) -> PathBuf {
        self.root.clone()
    }

    /// Scratch space the Core owns - stands in for the App Data Store.
    pub fn work_dir(&self) -> PathBuf {
        self.temp.path().join("app-data")
    }

    pub fn folders(&self) -> GameFolders {
        GameFolders {
            mods: self.game_root().join("MODS"),
            dlc: self.game_root().join("DLC"),
            text: self.game_root().join("Text"),
            // The fixture collapses the two sides of a real install into one root, so the
            // Game Installation is that same directory - which is what puts the Replaced File
            // inside `files()`, where a test can see it.
            game_root: self.game_root(),
        }
    }

    /// Every file under the game root, as `/`-separated paths relative to it, sorted.
    pub fn files(&self) -> Vec<String> {
        let mut found = Vec::new();
        collect_files(&self.game_root(), &self.game_root(), &mut found);
        found.sort();
        found
    }

    /// Read a file by its path relative to the game root.
    pub fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.game_root().join(relative)).unwrap()
    }

    /// Put a file into the game root, creating parents. Used to plant decoys and stale files.
    pub fn plant(&self, relative: &str, contents: &str) {
        let path = self.game_root().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
}

fn collect_files(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_files(root, &path, found);
        } else {
            let relative = path.strip_prefix(root).unwrap();
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The proxy's bytes in a fixture pack: recognisably not a DLL anyone built.
pub const FIXTURE_PROXY: &str = "the 64-bit patch's proxy";

/// The game EXE build the fixture patch knows and runs on.
pub const FIXTURE_EXE_STAMP: (u32, u32) = (0x6AF3_837D, 0x063A_2000);

pub fn sha256_of(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One release of the 64-bit patch for `vp_release`, as GitHub would list it.
pub fn patch64_release(
    label: &str,
    vp_release: &str,
    published: &str,
) -> civ5vp_core::Patch64Release {
    civ5vp_core::Patch64Release {
        label: label.to_owned(),
        tag: label.to_owned(),
        vp_release: vp_release.to_owned(),
        forty_three_civs: true,
        asset_name: format!(
            "VP64-Patch-{label}-for-VP{}.exe",
            vp_release.trim_start_matches("Release-")
        ),
        asset_url: "https://example.invalid/patch.exe".to_owned(),
        size: 1,
        sha256: None,
        published: published.to_owned(),
        prerelease: false,
        profile: None,
        package: None,
        needs_newer_launcher: false,
    }
}

/// The release's x64 DLL in the fixture packs.
pub const FIXTURE_X64_DLL: &str = "the 64-bit DLL";
/// The commit of the patch's fork the fixture packs' manifests name.
pub const FIXTURE_FORK_COMMIT: &str = "8459e414dd4d3c166ec89d16a27f299a910958c0";

/// An unpacked installer of the 64-bit patch in `dir`, its standard pack made for the DLL
/// `accepted` and its 43-civ pack for `accepted_43`: the real installer's layout, with
/// stand-in bytes.
pub fn patch64_payload(
    dir: &Path,
    accepted: &Path,
    accepted_43: &Path,
) -> civ5vp_core::Patch64Payload {
    let pack = |name: &str, forty_three_civs: bool, accepted: &Path| {
        let root = dir.join(name);
        let files: &[(&str, &str)] = &[
            ("CvGameCore_Expansion2.dll", FIXTURE_PROXY),
            ("vp64helper.exe", "the patch's helper"),
            (
                "vpproxy.ini",
                "# vpproxy.ini of the Vox Populi 64-bit patch, written by its installer.\r\nmode=on\r\nfallback_dll=CvGameCore_Expansion2_x86.dll\r\nx64_dir=VP64\r\npack=1\r\n",
            ),
            (
                "VP64-NOTICE.txt",
                "Vox Populi 64-bit patch 0.1b5h2, for Vox Populi 2.0\n",
            ),
            ("VP64/server.exe", "the 64-bit server"),
            ("VP64/CvGameCore_Expansion2_x64.dll", FIXTURE_X64_DLL),
        ];
        // The manifest and purity table name the x64 DLL and each other by SHA-256, as the real
        // ones do, so a DLL compiled here can be stamped into them (ADR-0023).
        let x64 = sha256_of(FIXTURE_X64_DLL.as_bytes());
        let purity =
            format!("# vp64-purity 1\r\ndll_sha256\t{x64}\r\nmethod\tICvUnit1::GetID() const\r\n");
        let manifest = format!(
            "{{\n  \"format\": 1,\n  \"x64_dll\": {{\"file\": \"CvGameCore_Expansion2_x64.dll\", \"sha256\": \"{x64}\"}},\n  \"purity\": {{\"file\": \"purity.tsv\", \"sha256\": \"{}\"}},\n  \"built\": {{\"fork_commit\": \"{FIXTURE_FORK_COMMIT}\"}}\n}}\n",
            sha256_of(purity.as_bytes())
        );
        let mut listed = Vec::new();
        let generated = [
            ("VP64/purity.tsv", purity.as_str()),
            ("VP64/manifest.json", manifest.as_str()),
        ];
        for (relative, contents) in files.iter().copied().chain(generated) {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, contents).unwrap();
            listed.push((relative.to_owned(), sha256_of(contents.as_bytes())));
        }
        civ5vp_core::Patch64Pack {
            forty_three_civs,
            root,
            accepted_dlls: vec![sha256_of(&fs::read(accepted).unwrap())],
            files: listed,
            fork_commit: Some(FIXTURE_FORK_COMMIT.to_owned()),
            tools_commit: None,
            release_options: vec![
                civ5vp_core::OptionSetting {
                    section: "Performance".to_owned(),
                    key: "AiDrainUnordered".to_owned(),
                    value: 1,
                },
                civ5vp_core::OptionSetting {
                    section: "Renderer".to_owned(),
                    key: "ServerUnits".to_owned(),
                    value: 1,
                },
            ],
        }
    };
    civ5vp_core::Patch64Payload {
        release: patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z"),
        packs: vec![pack("std", false, accepted), pack("m43", true, accepted_43)],
        options: Vec::new(),
        exe_builds: vec![civ5vp_core::KnownExeBuild {
            steam_build: "26577625".to_owned(),
            time_date_stamp: FIXTURE_EXE_STAMP.0,
            size_of_image: FIXTURE_EXE_STAMP.1,
            ready: true,
        }],
        runtime_minimum: None,
        changes_root: None,
    }
}

/// A program file with only the PE header fields an EXE build is known by.
pub fn plant_exe(path: &Path, (time_date_stamp, size_of_image): (u32, u32)) {
    let mut bytes = vec![0_u8; 512];
    bytes[0..2].copy_from_slice(b"MZ");
    bytes[0x3C..0x40].copy_from_slice(&0x40_u32.to_le_bytes());
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x48..0x4C].copy_from_slice(&time_date_stamp.to_le_bytes());
    let optional = 0x40 + 24;
    bytes[optional..optional + 2].copy_from_slice(&0x10b_u16.to_le_bytes());
    bytes[optional + 56..optional + 60].copy_from_slice(&size_of_image.to_le_bytes());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}
