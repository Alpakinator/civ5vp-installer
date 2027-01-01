//! The Core itself: plan, then execute in the order fetch → build → Sync.

use std::path::{Path, PathBuf};

use crate::BUILT_DLL_FILE_NAME;
use crate::boundaries::{
    BuildRequest, LuaJitBuildRequest, MaterializedSource, ModpackAssembler,
    SourceProvider, ToolchainRunner,
};
use crate::claimed::{ClaimedFile, ClaimedFolder, GameFolders};
use crate::completion::ManagedModinfo;
use crate::configuration::{DllSource, InstallConfiguration};
use crate::error::{InstallError, SourceItem};
use crate::fingerprint::{BuildFingerprint, DllProvenance, FINGERPRINT_FILE_NAME, fnv1a64_of_file};
use crate::layout::SourceLayout;
use crate::plan::{Plan, Resolved, ResolvedFolder};
use crate::progress::{ProgressReporter, Stage};
use crate::replaced::{BackupStore, EngineOutcome, ReplacedFile, Restored};
use crate::tree;

/// The Replaced File's name, in the Core's build directory before it is deployed.
const LUA_ENGINE_FILE_NAME: &str = "lua51_Win32.dll";

/// Everything a Deployment produced before Sync is allowed to start.
///
/// Grouped rather than passed one by one because that is what they have in common: each is
/// something that could have failed, and Sync runs only once none of them did.
struct Built<'a> {
    /// The sources and the DLL - `None` for a Flavor that takes nothing from the
    /// Installation Source.
    from_source: Option<&'a FromSource>,
    /// The assembled Modpack, in Modpack mode only.
    modpack: Option<&'a crate::modpack::AssembledModpack>,
    /// The LuaJIT engine, when the configuration opted into it.
    luajit: Option<&'a Path>,
    /// The 64-bit patch, downloaded and checked, when the configuration puts it in.
    patch64: Option<&'a crate::patch64::install::Prepared>,
}

/// What a Deployment takes from the Installation Source: the materialized sources, the DLL
/// that goes into `(1)`, and that DLL's Build Fingerprint. The three come together because
/// the Community Patch brings all three, and only a Flavor without it goes without.
struct FromSource {
    root: PathBuf,
    dll: PathBuf,
    fingerprint: BuildFingerprint,
    /// The managed mods' `.modinfo` files as deployed - completed from their `.civ5proj` where
    /// the committed ones lack something (ADR-0014). Decided here, before Sync, like everything
    /// else about what goes into a Claimed Folder.
    modinfos: Vec<ManagedModinfo>,
}

/// What a finished Deployment did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOutcome {
    /// Claimed Folders created or refreshed, in a fixed order.
    pub deployed: Vec<ClaimedFolder>,
    /// Claimed Folders that were present but do not belong to this configuration.
    pub removed: Vec<ClaimedFolder>,
    /// Claimed Files deployed, in a fixed order.
    pub deployed_files: Vec<ClaimedFile>,
    /// Where the DLL ended up in the game - `None` for a Flavor without the Community
    /// Patch, which has none of its own to deploy. A DLL from a picked mod is part of that
    /// mod, in the pack, and not reported here.
    pub built_dll: Option<PathBuf>,
    /// What this Deployment did to the game's Lua engine.
    pub engine: EngineOutcome,
    /// What the Database Validation found that the mods brought, every line in the game's
    /// words (ADR-0017): from the Modpack's merge, or a Local Repo's data check. Empty when
    /// it found nothing or did not run. The progress events carry the same, for the log;
    /// this is for showing it where the result is shown.
    pub validation: Vec<String>,
    /// What brought `validation`, a sentence each: which of the player's mods wrote the broken
    /// rows, and which mod in the MODS folder, left out, adds what they point at. Empty when
    /// the installed mods alone did.
    pub validation_causes: Vec<String>,
    /// Two of the player's mods in a Modpack changing the same values: a sentence for each
    /// two, saying whose the game gets. Not a problem of the install - a mod may mean to - but
    /// shown beside the result, since nothing else would tell the player.
    pub overwritten: Vec<String>,
    /// Each database file of the mods that failed, a sentence each: whose it is, why, and how
    /// much of it the game loads - as much as the pack holds, or the data check merged
    /// (ADR-0046). The progress events carry the same, for the log.
    pub failed_files: Vec<String>,
}

impl InstallOutcome {
    /// The IDs of the mods this Deployment put in the MODS folder, sorted: what a Mods
    /// Deployment adds to the Launch Picks, since a player who installs Vox Populi means to
    /// play it (ticket 25, which took over ticket 20). None for a Modpack Deployment, whose
    /// mods load without the Mods menu.
    pub fn mods_to_tick(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .deployed
            .iter()
            .filter(|claimed| claimed.target() == crate::DeploymentTarget::ModsFolder)
            .filter_map(|claimed| claimed.mod_id())
            .map(str::to_owned)
            .collect();
        ids.sort_unstable();
        ids
    }
}

/// What an Uninstall removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallOutcome {
    /// Claimed Folders that were present and have been removed, in a fixed order.
    pub removed: Vec<ClaimedFolder>,
    /// Claimed Files that were present and have been removed, in a fixed order.
    pub removed_files: Vec<ClaimedFile>,
    /// Whether the game's original Lua engine was put back, and whether there was one to
    /// put back at all.
    pub engine_restored: Restored,
}

/// The headless Core.
///
/// Construct it with its two boundaries and a work directory it owns, then [`Core::plan`] an
/// [`InstallConfiguration`] and [`Core::execute`] the result.
pub struct Core {
    pub(crate) source_provider: Box<dyn SourceProvider>,
    pub(crate) toolchain_runner: Box<dyn ToolchainRunner>,
    pub(crate) modpack_assembler: Box<dyn ModpackAssembler>,
    pub(crate) work_dir: PathBuf,
}

impl Core {
    /// `work_dir` is scratch space the Core owns - the build directory lives inside it.
    /// It belongs in the App Data Store; tests pass a temporary directory. It is never a
    /// game folder: the DLL must be built somewhere the game cannot see before Sync runs.
    pub fn new(
        source_provider: Box<dyn SourceProvider>,
        toolchain_runner: Box<dyn ToolchainRunner>,
        modpack_assembler: Box<dyn ModpackAssembler>,
        work_dir: PathBuf,
    ) -> Self {
        Self {
            source_provider,
            toolchain_runner,
            modpack_assembler,
            work_dir,
        }
    }

    /// Read the MODS folder for the extra-mod picker, along with the managed mods' file names
    /// if `source` happens to be on disk already. Nothing is fetched: without it, the offer
    /// just has less to say.
    pub fn extra_mod_scan(
        &self,
        mods_folder: &Path,
        source: &crate::InstallationSource,
    ) -> crate::ExtraModScan {
        // With the download cleared, what an install put into MODS says the same.
        let source_root = self.source_provider.on_disk(source).or_else(|| {
            mods_folder
                .join(ClaimedFolder::CommunityPatch.folder_name())
                .is_dir()
                .then(|| mods_folder.to_path_buf())
        });
        crate::ExtraModScan::of(mods_folder)
            .with_managed_files(mods_folder, source_root.as_deref())
    }

    /// The mods the game's Mods menu has ticked now, by ID, sorted - where a player who never
    /// launched from the installer starts their Launch Picks. `None` when the game has no
    /// mods database, as after a cleared cache, or it cannot be read.
    pub fn game_ticks(&self, folders: &GameFolders) -> Option<Vec<String>> {
        crate::launch::game_ticks(folders, self.modpack_assembler.as_ref())
    }

    /// Where a player who never launched from the installer starts their Launch Picks: what
    /// the game's Mods menu has ticked - or, with a modpack deployed, the player's mods it
    /// holds. A tick beside a pack is a mod the player loads outside it, and taken in it would
    /// go into the next pack unasked (ADR-0021). `None` without a mods database, as after a
    /// cleared cache, and no modpack.
    pub fn first_picks(&self, folders: &GameFolders) -> Option<Vec<String>> {
        let list = crate::LaunchList::of(folders);
        if list.modpack_deployed() {
            return Some(list.own_mods_in_the_modpack());
        }
        self.game_ticks(folders)
    }

    /// The mods the Mods menu has ticked while a modpack the installer built is in the game that
    /// holds them already, by name: a game started through Mods loads them twice. Vox Populi and
    /// the Community Patch first, as "Vox Populi" and "the Community Patch" - with them twice
    /// new games end at once (a player's report, 2026-12-05) - then the other mods baked into
    /// the pack, by the names the Mods menu shows, sorted by them. Play unticks them; a game
    /// started from Steam does not.
    pub fn ticked_beside_the_modpack(&self, folders: &GameFolders) -> Vec<String> {
        if !ClaimedFolder::Modpack.path_in(folders).is_dir() {
            return Vec::new();
        }
        let ticked = self.game_ticks(folders).unwrap_or_default();
        let is_ticked = |id: &str| ticked.iter().any(|tick| tick.eq_ignore_ascii_case(id));
        let mut names: Vec<String> = [
            (ClaimedFolder::VoxPopuli, "Vox Populi"),
            (ClaimedFolder::CommunityPatch, "the Community Patch"),
        ]
        .into_iter()
        .filter(|(folder, _)| folder.mod_id().is_some_and(is_ticked))
        .map(|(_, name)| name.to_owned())
        .collect();
        let named_already = [ClaimedFolder::VoxPopuli, ClaimedFolder::CommunityPatch]
            .map(|folder| folder.mod_id());
        let list = crate::LaunchList::of(folders);
        names.extend(
            list.mods()
                .iter()
                .filter(|listed| !named_already.contains(&Some(listed.id.as_str())))
                .filter(|listed| list.is_baked(&listed.id) && is_ticked(&listed.id))
                .map(|listed| listed.name.clone()),
        );
        names
    }

    /// The mods ticked in the game's Mods menu beside a deployed modpack that does not hold
    /// them, by the names the Mods menu shows, sorted by them: Play leaves them ticked, and they
    /// load only when the game is started through 'Mods'
    /// ([`LaunchList::ticked_outside_the_modpack`][crate::LaunchList::ticked_outside_the_modpack]).
    /// Empty without a modpack, or without a mods database.
    pub fn ticked_outside_the_modpack(
        &self,
        folders: &GameFolders,
        list: &crate::LaunchList,
    ) -> Vec<String> {
        let ticked = self.game_ticks(folders).unwrap_or_default();
        let outside = list.ticked_outside_the_modpack(&ticked);
        list.mods()
            .iter()
            .filter(|listed| outside.contains(&listed.id))
            .map(|listed| listed.name.clone())
            .collect()
    }

    /// Tick what a Launch ticks for `picks` in the game's Mods menu, and untick the rest
    /// (ticket 25); with a modpack deployed, untick only what it holds. The caller starts the
    /// game afterwards, and never calls this while the game runs: the running game holds the
    /// database and writes it back.
    pub fn write_launch_ticks(
        &self,
        folders: &GameFolders,
        list: &crate::LaunchList,
        picks: &[String],
    ) -> Result<crate::LaunchOutcome, crate::BoundaryError> {
        let outcome =
            crate::launch::write_ticks(folders, list, picks, self.modpack_assembler.as_ref())?;
        crate::launch::record_written(&self.work_dir, folders, &outcome.ticks.ticks);
        Ok(outcome)
    }

    /// The Launch Picks with what the player changed in the game's own Mods menu since the
    /// last write taken in, so the installer and the game agree both ways - or `None` when
    /// there is nothing to take. What the game does by itself - a cleared cache, a mod scanned
    /// again after its files changed - never unticks a pick (`LaunchList::with_game_changes`).
    pub fn picks_from_the_game(
        &self,
        folders: &GameFolders,
        list: &crate::LaunchList,
        picks: &[String],
    ) -> Option<Vec<String>> {
        crate::launch::picks_from_the_game(
            folders,
            list,
            picks,
            &self.work_dir,
            self.modpack_assembler.as_ref(),
        )
    }

    /// Put the mods ticked in the Mods menu in the order Play leaves them - the order of the scan
    /// the game runs, by folder (ADR-0019) - and change nothing else: no tick, no untick.
    /// `Ok(true)` when the order changed; a database already in that order is not written.
    ///
    /// Play has written that order since 2.1.8. A database last written by 2.1.7 or older holds
    /// the mods in the order of their IDs, the Community Patch after Vox Populi, and a game
    /// started from Steam loads them as the database holds them. Nothing with a Modpack
    /// deployed: the Mods menu is not what is played then. Never call this while the game runs:
    /// the running game holds the database and writes it back.
    pub fn order_the_game_ticks(
        &self,
        folders: &GameFolders,
        list: &crate::LaunchList,
    ) -> Result<bool, crate::BoundaryError> {
        if list.modpack_deployed() {
            return Ok(false);
        }
        let Some(database) = crate::launch::mods_database(folders) else {
            return Ok(false);
        };
        self.modpack_assembler.order_mod_ticks(&database)
    }

    /// What the Version picker lists, straight from the source-provider boundary.
    pub fn available_versions(
        &self,
        progress: &ProgressReporter,
    ) -> Result<crate::VersionCatalog, InstallError> {
        self.source_provider
            .available_versions(progress)
            .map_err(InstallError::Fetch)
    }

    /// What to tell the player near the Install button while the first build still costs
    /// the toolchain download - `None` once it is set up.
    ///
    /// About the machine, not about a configuration. Whether *this* install will compile
    /// anything at all is
    /// [`InstallConfiguration::needs_the_toolchain`][crate::InstallConfiguration::needs_the_toolchain];
    /// a caller drawing the warning wants both, because a Release install taking the Shipped
    /// DLL downloads nothing however empty the Toolchain Cache is.
    /// The Version label of what is installed right now, read from the Build Fingerprint
    /// sidecar beside the deployed DLL.
    ///
    /// `None` when nothing is installed, when the sidecar is unreadable, or when it is old
    /// enough not to carry a `label` line - all of which mean the same thing here: there is
    /// nothing to compare against, so say nothing.
    ///
    /// The sidecar rather than Settings, because Settings records what was last *chosen* and
    /// this has to be what was last *installed*. A run that was cancelled, or failed, or
    /// installed somewhere else must not make the banner lie.
    pub fn installed_version_label(
        &self,
        folders: &GameFolders,
        mode: crate::InstallMode,
    ) -> Option<String> {
        let sidecar = deployed_dll_home(folders, mode).join(FINGERPRINT_FILE_NAME);
        let contents = std::fs::read_to_string(sidecar).ok()?;
        crate::fingerprint::label_in_sidecar(&contents).map(str::to_owned)
    }

    /// Whether installing `configuration` compiles something here, and so needs the build
    /// tools: [`InstallConfiguration::needs_the_toolchain`], knowing whether this launcher
    /// has LuaJIT ready-made.
    pub fn needs_the_toolchain(&self, configuration: &InstallConfiguration) -> bool {
        configuration.needs_the_toolchain_when(self.toolchain_runner.luajit_ready_made())
    }

    pub fn first_run_expectation(&self) -> Option<String> {
        self.toolchain_runner.first_run_expectation()
    }

    /// [`Self::first_run_expectation`] for an install that compiles the 64-bit DLL only, as one
    /// with DLL mods does (ADR-0048).
    pub fn patch64_first_run_expectation(&self) -> Option<String> {
        self.toolchain_runner.patch64_first_run_expectation()
    }

    /// The unofficial versions spanning `releases` (newest-first tag names) and everything
    /// after the newest of them, from the same boundary.
    pub fn unofficial_versions(
        &self,
        releases: &[String],
        progress: &ProgressReporter,
    ) -> Result<Vec<crate::UnofficialVersion>, InstallError> {
        self.source_provider
            .unofficial_versions(releases, progress)
            .map_err(InstallError::Fetch)
    }

    /// Work out what this configuration implies. Rejects configurations that cannot be
    /// deployed before anything at all has happened.
    pub fn plan(
        &self,
        configuration: &InstallConfiguration,
        folders: &GameFolders,
    ) -> Result<Plan, InstallError> {
        Plan::build(configuration, folders)
    }

    /// Fetch, build, then Sync - in that order, and the game is not touched until the first
    /// two have fully succeeded.
    ///
    /// The build is skipped when the Build Fingerprint recorded at the last Deployment still
    /// matches this configuration *and* the deployed DLL still hashes to what was recorded -
    /// both, so neither a changed input nor a tampered DLL can survive.
    ///
    /// A run the player cancels ([`crate::CancelToken`]) ends in [`InstallError::Cancelled`]
    /// with the game untouched: whatever a cancelled download or compile returned is not a
    /// failure to report, and past the last preparation the cancel is refused instead.
    pub fn execute(
        &self,
        plan: &Plan,
        progress: &ProgressReporter,
    ) -> Result<InstallOutcome, InstallError> {
        self.execute_with(plan, None, progress)
    }

    /// [`Core::execute`], with the 64-bit patch's releases the page looked up this session:
    /// the install puts in the release the page offered, and GitHub is not asked again (an
    /// answer of its takes seconds). With `None` the install asks, as [`Core::execute`] does.
    /// A release published after the page asked shows up when it asks next, as a new Version
    /// of Vox Populi does.
    pub fn execute_with(
        &self,
        plan: &Plan,
        patch64_releases: Option<crate::Patch64Catalog>,
        progress: &ProgressReporter,
    ) -> Result<InstallOutcome, InstallError> {
        match self.prepare_and_sync(plan, patch64_releases, progress) {
            // Cancelled is only ever seen before the game is written: writing it takes the
            // token first.
            Err(_) if progress.is_cancelled() => Err(InstallError::Cancelled),
            other => other,
        }
    }

    fn prepare_and_sync(
        &self,
        plan: &Plan,
        patch64_releases: Option<crate::Patch64Catalog>,
        progress: &ProgressReporter,
    ) -> Result<InstallOutcome, InstallError> {
        // Before anything of the source is read: a checkout file changed from here on may not
        // be in what is installed.
        let read_at = std::time::SystemTime::now();
        // The mods that change the DLL, before anything is downloaded: one that cannot go in is
        // refused at once.
        let dll_mods =
            crate::dll_mods::for_deployment(&plan.folders.mods, &plan.configuration)?;
        // A Modpack of only the player's own mods takes nothing from the Installation Source:
        // no Version is downloaded and no DLL is built, so neither can cost the player a
        // download or fail the install.
        //
        // The 64-bit patch's releases, unless the page has them, are looked up while the
        // Version is fetched and the DLL settled.
        let known = patch64_releases.map(Ok);
        let (from_source, patch64_catalog) = std::thread::scope(|scope| {
            let catalog = (known.is_none() && plan.configuration.patch64.is_sixty_four_bit())
                .then(|| scope.spawn(|| self.patch64_releases(progress)));
            let from_source = if plan.configuration.flavor.includes_community_patch() {
                self.fetch_and_settle_dll(plan, progress).map(Some)
            } else {
                progress.report(
                    Stage::Fetch,
                    "There is nothing to download: the modpack holds only other mods.",
                );
                Ok(None)
            };
            (from_source, known.or_else(|| catalog.and_then(|lookup| lookup.join().ok())))
        });
        let from_source = from_source?;
        // The 64-bit patch, checked against the DLL just settled and against the game, before
        // the game is touched: a release that does not fit is refused here, not half placed.
        let patch64 = self.prepare_patch64(
            plan,
            from_source.as_ref().map(|from| from.dll.as_path()),
            &dll_mods,
            patch64_catalog,
            progress,
        )?;
        // Built before Sync for the same reason the DLL is: the game is not touched until
        // everything that can fail has succeeded. A LuaJIT build that fails - no wine, a
        // broken download, an engine missing a symbol the game needs - must leave the
        // player's engine exactly where it was.
        let built_luajit = if plan.luajit() {
            let luajit_source = self
                .source_provider
                .materialize_luajit(progress)
                .map_err(InstallError::Fetch)?;
            let build_dir = self.work_dir.join("build");
            tree::create_dir_all(&build_dir)?;
            let output_path = build_dir.join(LUA_ENGINE_FILE_NAME);
            // What else this Deployment puts in that calls the engine: the DLL it installs,
            // and the 64-bit patch's proxy in that DLL's place.
            let also_loaded = from_source
                .as_ref()
                .map(|from| from.dll.clone())
                .into_iter()
                .chain(
                    patch64
                        .as_ref()
                        .and_then(|prepared| prepared.pack())
                        .map(|pack| pack.root.join(BUILT_DLL_FILE_NAME)),
                )
                .collect();
            self.toolchain_runner
                .build_luajit(
                    &LuaJitBuildRequest {
                        source_root: luajit_source,
                        game_root: plan.folders.game_root.clone(),
                        also_loaded,
                        output_path: output_path.clone(),
                    },
                    progress,
                )
                .map_err(InstallError::Build)?;
            Some(output_path)
        } else {
            None
        };
        // In Modpack mode the whole pack is assembled in the App Data Store before Sync
        // runs - the game is untouched until everything that can fail has succeeded. Last of
        // the preparations, so the activity log reads in stage order.
        let staged_modpack = if plan.modpack() {
            let source_root = from_source.as_ref().map(|from| from.root.as_path());
            let resolved = match source_root {
                Some(root) => self.resolve_sources(plan, root)?,
                None => Resolved::default(),
            };
            let source = from_source.as_ref().map(|from| crate::modpack::PackSource {
                resolved: &resolved,
                modinfos: &from.modinfos,
                dll: from.dll.as_path(),
            });
            Some(crate::modpack::assemble(
                plan,
                source,
                &self.work_dir,
                self.modpack_assembler.as_ref(),
                progress,
            )?)
        } else {
            None
        };
        let mut validation = staged_modpack
            .as_ref()
            .map(|pack| pack.validation.clone())
            .unwrap_or_default();
        let mut validation_causes = staged_modpack
            .as_ref()
            .map(|pack| pack.causes.clone())
            .unwrap_or_default();
        let mut overwritten = staged_modpack
            .as_ref()
            .map(|pack| pack.overwritten.clone())
            .unwrap_or_default();
        let mut failed_files = staged_modpack
            .as_ref()
            .map(|pack| pack.failed.clone())
            .unwrap_or_default();
        if !plan.modpack() {
            // A developer's checkout is checked the way the game checks it before it goes in
            // (ticket 23); a published Version has been loaded by everyone already - but not
            // beside the player's own mods, so ticked ones are checked with it.
            let developing = matches!(
                plan.configuration.source,
                crate::InstallationSource::LocalRepo { .. }
            );
            if let Some(from) = &from_source
                && (developing || !plan.configuration.extra_mods.is_empty())
            {
                let resolved = self.resolve_sources(plan, &from.root)?;
                crate::modpack::CheckedMods {
                    validation,
                    causes: validation_causes,
                    overwritten,
                    failed: failed_files,
                } = crate::modpack::check_mods_deployment(
                    plan,
                    &crate::modpack::PackSource {
                        resolved: &resolved,
                        modinfos: &from.modinfos,
                        dll: from.dll.as_path(),
                    },
                    &self.work_dir,
                    self.modpack_assembler.as_ref(),
                    progress,
                );
            }
        }
        // The last moment a cancel is taken: what is prepared stays in the App Data Store for
        // the next run, and the game is as it was. Past it the run cannot be cancelled - a
        // game half written is what Cancel exists to never leave.
        if !progress.commit() {
            return Err(InstallError::Cancelled);
        }
        let mut outcome = self.sync(
            plan,
            &Built {
                from_source: from_source.as_ref(),
                modpack: staged_modpack.as_ref(),
                luajit: built_luajit.as_deref(),
                patch64: patch64.as_ref(),
            },
            progress,
        )?;
        outcome.validation = validation;
        outcome.validation_causes = validation_causes;
        outcome.overwritten = overwritten;
        outcome.failed_files = failed_files;
        crate::deployed::record(
            &self.work_dir,
            &crate::patch64::install::as_installed(&plan.configuration, patch64.as_ref()),
            &plan.folders,
            read_at,
        );
        Ok(outcome)
    }

    /// How what is installed in `folders` stands to `chosen`: what the page's main button
    /// offers - Install, Update, Apply changes, or Play.
    pub fn deployment_state(
        &self,
        chosen: &InstallConfiguration,
        folders: &GameFolders,
    ) -> crate::DeploymentState {
        self.deployment_state_with(chosen, folders, None)
    }

    /// [`Self::deployment_state`], knowing the 64-bit patch's releases: an install that is
    /// everything chosen but has an older patch than the newest is
    /// [`crate::DeploymentState::NewerPatch64`].
    pub fn deployment_state_with(
        &self,
        chosen: &InstallConfiguration,
        folders: &GameFolders,
        patch64_catalog: Option<&crate::Patch64Catalog>,
    ) -> crate::DeploymentState {
        crate::deployed::state(
            &self.work_dir,
            chosen,
            folders,
            &self.patch64_on_disk(folders),
            &|mode| self.installed_version_label(folders, mode),
            patch64_catalog,
            self.toolchain_runner.ready_made_luajit(),
        )
    }

    /// What is installed in `folders` now - the Version, the choices, the player's mods in a
    /// pack, the 64-bit patch as it is on the disk - for the page to list. `None` when nothing
    /// is, or when the install predates the record of it.
    pub fn installed_configuration(&self, folders: &GameFolders) -> Option<InstallConfiguration> {
        crate::deployed::installed(&self.work_dir, folders, self.patch64_on_disk(folders))
    }

    /// For the author of a DLL mod: compile the DLL of `plan`, whose only DLL mod is theirs, and
    /// put it into the mod as its ready-made one. The game is not touched. Returns where it is.
    pub fn make_ready_dll(
        &self,
        plan: &Plan,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, InstallError> {
        let mut plan = plan.clone();
        plan.configuration.dll_source = crate::DllSource::AlwaysCompile;
        let mods = crate::dll_mods::for_deployment(&plan.folders.mods, &plan.configuration)?;
        let [this] = mods.as_slice() else {
            return Err(InstallError::UnsupportedConfiguration {
                message: "A ready-made DLL holds one mod: tick exactly one that changes the DLL.".to_owned(),
                detail: format!("make_ready_dll: {} DLL mods", mods.len()),
            });
        };
        // Its own release, whatever is the newest: a ready-made DLL is used with that one only.
        plan.configuration.patch64 = crate::Patch64Choice::SixtyFourBit {
            release: this.made_for.clone(),
        };
        // The compile is what is wanted, so the 32-bit DLL is the release's.
        let mut shipped = plan.clone();
        shipped.configuration.dll_source = crate::DllSource::ShippedWhenCurrent;
        let dll = self.fetch_and_settle_dll(&shipped, progress)?.dll;
        let prepared = self.prepare_patch64(&plan, Some(&dll), &mods, None, progress)?;
        let built = prepared.and_then(|prepared| prepared.built);
        let Some((built, tag)) = built.as_ref().and_then(|built| Some((built, built.tag()?))) else {
            return Err(InstallError::UnsupportedConfiguration {
                message: "No DLL was compiled.".to_owned(),
                detail: "make_ready_dll: prepare_patch64 built none".to_owned(),
            });
        };
        crate::dll_mods::write_ready(this, plan.configuration.forty_three_civs, tag, &built.dll)
    }

    /// Fetch the Installation Source and settle the DLL that goes into `(1)`: the one
    /// already deployed, the Shipped one, or a fresh build.
    fn fetch_and_settle_dll(
        &self,
        plan: &Plan,
        progress: &ProgressReporter,
    ) -> Result<FromSource, InstallError> {
        let (source, modinfos) = self.fetch(plan, progress)?;
        // Settled before the fingerprint is computed, because it is one of the fingerprint's
        // inputs: a Shipped DLL and a compiled one are different files from the same
        // sources.
        let shipped_dll = self.usable_shipped_dll(plan, &source.root, progress);
        let provenance = match shipped_dll {
            Some(_) => DllProvenance::Shipped,
            None => DllProvenance::Built,
        };
        // What the DLL will call itself in the game's logs and crash reports. A Local Repo is
        // named by git, because "Local" cannot tell one build of it from the next.
        let version_string = source
            .git_description
            .clone()
            .unwrap_or_else(|| plan.configuration.source.version_label());
        let fingerprint = BuildFingerprint::new(
            &source.source_identity,
            &plan.configuration.source.version_label(),
            &version_string,
            plan.configuration.build_configuration,
            plan.configuration.forty_three_civs,
            provenance,
            &self.toolchain_runner.toolchain_identity(),
            self.toolchain_runner.dll_flag_override().as_deref(),
        );
        let built_dll = match self.reusable_deployed_dll(plan, &fingerprint, progress)? {
            Some(deployed) => deployed,
            None => match shipped_dll {
                Some(shipped) => self.stage_shipped_dll(&shipped, progress)?,
                None => self
                    .build(plan, &source.root, &version_string, progress)
                    .map_err(|error| self.point_at_the_shipped_dll(plan, &source.root, error))?,
            },
        };
        Ok(FromSource {
            root: source.root,
            dll: built_dll,
            fingerprint,
            modinfos,
        })
    }

    /// Where the originals of Replaced Files are kept, inside the App Data Store.
    fn backups(&self) -> BackupStore {
        BackupStore::new(self.work_dir.join("backups"))
    }

    /// The deployed DLL, brought back into the build directory - if and only if the recorded
    /// fingerprint matches `fingerprint` and the DLL still hashes to what the record
    /// promises. `None` means: build.
    fn reusable_deployed_dll(
        &self,
        plan: &Plan,
        fingerprint: &BuildFingerprint,
        progress: &ProgressReporter,
    ) -> Result<Option<PathBuf>, InstallError> {
        // Both homes a deployed DLL can have - the MODS install and inside a Modpack. The
        // DLL is identical between the two modes (the mode changes packaging, not compile
        // inputs), so either record can prove a rebuild unnecessary - which is what makes
        // switching mode cheap.
        for folder in [
            deployed_dll_home(&plan.folders, crate::InstallMode::Mods),
            deployed_dll_home(&plan.folders, crate::InstallMode::Modpack),
        ] {
            let Ok(sidecar) = std::fs::read_to_string(folder.join(FINGERPRINT_FILE_NAME)) else {
                continue;
            };
            let Some(promised_hash) = fingerprint.matches_sidecar(&sidecar) else {
                continue;
            };
            // With the 64-bit patch in, Vox Populi's DLL is the one kept beside its proxy.
            let deployed = if crate::patch64::layer::is_in(&folder) {
                folder.join(crate::KEPT_DLL_FILE_NAME)
            } else {
                folder.join(BUILT_DLL_FILE_NAME)
            };
            if fnv1a64_of_file(&deployed) != Some(promised_hash) {
                continue;
            }

            // Copied out of the game folder before Sync starts deleting, so the skip path
            // feeds Sync exactly the way a build would - nothing in the game is touched
            // yet.
            let build_dir = self.work_dir.join("build");
            tree::create_dir_all(&build_dir)?;
            let output_path = build_dir.join(BUILT_DLL_FILE_NAME);
            tree::copy_file(&deployed, &output_path)?;
            progress.report(
                Stage::Build,
                "The DLL is already up to date, so it is not built again.",
            );
            return Ok(Some(output_path));
        }
        Ok(None)
    }

    /// What the plan deploys from *this* Installation Source, and where in it each part is.
    ///
    /// Separate from the [`Plan`] because both are facts about the Version in hand, not about
    /// the configuration: a Plan is made before anything is fetched, and Versions lay their
    /// mods out differently ([`SourceLayout`]). Everything the Version must have is checked
    /// here; what it may lack and does not have is left out, as its own installer did.
    fn resolve_sources(&self, plan: &Plan, source_root: &Path) -> Result<Resolved, InstallError> {
        let layout = SourceLayout::of(source_root);
        if let Some(refusal) = crate::plan::refused_for(&plan.configuration, layout) {
            return Err(refusal);
        }
        let mut resolved = Resolved::default();
        for deployment in crate::plan::deployments_for(&plan.configuration, layout) {
            let found = deployment
                .sources
                .iter()
                .map(|name| source_root.join(name))
                .find(|path| path.is_dir());
            let Some(path) = found else {
                if !deployment.required {
                    continue;
                }
                let expected = deployment
                    .sources
                    .first()
                    .copied()
                    .unwrap_or(deployment.claimed.folder_name());
                return Err(InstallError::MissingInSource {
                    item: SourceItem::Folder,
                    name: expected.to_owned(),
                    path: source_root.join(expected),
                });
            };
            if !tree::holds_anything_selected(&path, &deployment.selection)? {
                return Err(InstallError::MissingInSource {
                    item: SourceItem::Contents,
                    name: deployment.claimed.folder_name().to_owned(),
                    path,
                });
            }
            resolved.folders.push(ResolvedFolder {
                deployment,
                from: path,
            });
        }
        for &file in &plan.files {
            let Some(relative) = layout.source_of_file(file) else {
                continue;
            };
            let path = source_root.join(relative);
            if path.is_file() {
                resolved.files.push((file, path));
            } else if !layout.file_is_optional(file) {
                return Err(InstallError::MissingInSource {
                    item: SourceItem::File,
                    name: relative.to_owned(),
                    path,
                });
            }
        }
        Ok(resolved)
    }

    /// Materialize the Installation Source, check it holds everything the plan needs, and work
    /// out the `.modinfo` each managed mod deploys with.
    fn fetch(
        &self,
        plan: &Plan,
        progress: &ProgressReporter,
    ) -> Result<(MaterializedSource, Vec<ManagedModinfo>), InstallError> {
        progress.report(Stage::Fetch, "Getting the mod files ready.");
        let source = self
            .source_provider
            .materialize(&plan.configuration.source, progress)
            .map_err(InstallError::Fetch)?;

        // Check everything the plan needs is actually there before the build burns minutes -
        // and, more importantly, before Sync starts deleting.
        let resolved = self.resolve_sources(plan, &source.root)?;

        // Each managed mod's .modinfo as it will be deployed: completed from its .civ5proj
        // where the committed one lacks something, the way ModBuddy's Build would have written
        // it (ADR-0014). Read from the source folder, which the copy below never carries the
        // .civ5proj into; nothing in the source is written.
        let mut modinfos = Vec::new();
        for ResolvedFolder {
            deployment,
            from: path,
        } in &resolved.folders
        {
            let Some(modinfo) = crate::completion::managed_modinfo(deployment, path, progress)?
            else {
                continue;
            };
            // Dev mode only: hold the checkout against the .modinfo the game will read, and
            // say what does not match (`validate_dev_manifest`). Upstream Versions are not
            // checked - they ship what upstream released, and the player cannot act on a
            // difference.
            if matches!(
                plan.configuration.source,
                crate::InstallationSource::LocalRepo { .. }
            ) {
                crate::modinfo::validate_dev_manifest(
                    deployment.claimed.folder_name(),
                    path,
                    &modinfo.text,
                    progress,
                )?;
            }
            modinfos.push(modinfo);
        }

        progress.report(Stage::Fetch, "Mod files ready.");
        Ok((source, modinfos))
    }

    /// The Shipped DLL this configuration may deploy instead of compiling one - `None` when
    /// there is none, when it cannot be shown to be current, or when the player asked to
    /// compile anyway.
    ///
    /// Every `None` says out loud why, because the difference the player feels is minutes
    /// against a multi-gigabyte download: "it is building even though I picked a release" has
    /// to be answerable from the log alone.
    fn usable_shipped_dll(
        &self,
        plan: &Plan,
        source_root: &Path,
        progress: &ProgressReporter,
    ) -> Option<PathBuf> {
        if plan.configuration.dll_source == DllSource::AlwaysCompile {
            // With the 64-bit patch, "Compile the DLL myself" compiles the patch's 64-bit DLL;
            // the 32-bit one it falls back to must be the release's, the one its manifest
            // names (ADR-0023).
            if plan.configuration.patch64.is_sixty_four_bit() {
                return self.current_shipped_dll(plan, source_root, progress);
            }
            progress.report(
                Stage::Build,
                "Compiling the DLL, as asked, instead of using the one that comes with this \
                 version.",
            );
            return None;
        }
        self.current_shipped_dll(plan, source_root, progress)
    }

    /// A failed build the player asked for, of a Version whose Shipped DLL would have done:
    /// say so, since the way out is one checkbox. A Release older than 2.6 cannot be compiled
    /// here at all - it predates upstream's `clang.cpp` - but always ships its DLL.
    fn point_at_the_shipped_dll(
        &self,
        plan: &Plan,
        source_root: &Path,
        error: InstallError,
    ) -> InstallError {
        let InstallError::Build(failure) = &error else {
            return error;
        };
        if plan.configuration.dll_source != DllSource::AlwaysCompile
            || self
                .current_shipped_dll(plan, source_root, &ProgressReporter::silent())
                .is_none()
        {
            return error;
        }
        InstallError::UnsupportedConfiguration {
            message: format!(
                "{} {} comes with a DLL: untick 'Compile the DLL myself' to use it.",
                failure.message(),
                plan.configuration.source.version_label()
            ),
            detail: format!("build failed: {}", failure.detail()),
        }
    }

    /// The Shipped DLL this configuration's 43-Civs setting takes, when the Version has one and
    /// the source provider can show it is current.
    fn current_shipped_dll(
        &self,
        plan: &Plan,
        source_root: &Path,
        progress: &ProgressReporter,
    ) -> Option<PathBuf> {
        // Which DLL matters is the 43-Civs toggle: upstream ships the 43-civ build in
        // `(3b)` and the ordinary one in `(1)`. Either way it is deployed into `(1)`, which
        // is where `(3b)`'s modinfo hook looks for it.
        let folder = match plan.configuration.forty_three_civs {
            crate::FortyThreeCivs::Enabled => ClaimedFolder::FortyThreeCivsCommunityPatch,
            crate::FortyThreeCivs::Disabled => ClaimedFolder::CommunityPatch,
        };
        // Where that folder is is a fact about the Version in hand, exactly as it is for a
        // Deployment - older Versions keep it elsewhere.
        let found = SourceLayout::of(source_root)
            .sources_of(folder)
            .iter()
            .map(|name| (*name, source_root.join(name).join(BUILT_DLL_FILE_NAME)))
            .find(|(_, path)| path.is_file());
        let Some((folder_name, path)) = found else {
            progress.report(
                Stage::Build,
                format!(
                    "{} has no ready-made DLL in {}, so it is built here.",
                    plan.configuration.source.version_label(),
                    folder.folder_name()
                ),
            );
            return None;
        };

        // Forward slashes and no leading `./`: this is a path in a repository, not on this
        // machine's filesystem, and the boundary answers about a commit.
        let repository_path = format!("{folder_name}/{BUILT_DLL_FILE_NAME}");
        match self.source_provider.shipped_dll_is_current(
            &plan.configuration.source,
            &repository_path,
            progress,
        ) {
            Ok(true) => Some(path),
            Ok(false) => {
                // Deliberately not "it is stale". Outside a Release commit nothing here
                // *knows* the checked-in DLL is old - a Local Repo's working tree could hold
                // one its owner compiled a minute ago. What is true in every one of those
                // cases is that no commit vouches for it, and that is enough to build.
                progress.report(
                    Stage::Build,
                    format!(
                        "The DLL in {} might not match its source code, so it is built here.",
                        plan.configuration.source.version_label()
                    ),
                );
                None
            }
            Err(error) => {
                // Not a failure: it costs a build, not the install. The sentence is the
                // boundary's own, so "why is it compiling" reads the same in the log as the
                // thing that actually went wrong.
                progress.report(
                    Stage::Build,
                    format!(
                        "Could not check if the DLL of this version is up to date, so it is \
                         built here. {}",
                        error.message()
                    ),
                );
                None
            }
        }
    }

    /// Copy the Shipped DLL into the Core's own build directory, so Sync is fed exactly what
    /// a build would have fed it.
    ///
    /// The build directory, not the game: nothing in the game is touched until every step
    /// that can fail has succeeded, and that rule does not bend for a copy.
    fn stage_shipped_dll(
        &self,
        shipped: &Path,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, InstallError> {
        let build_dir = self.work_dir.join("build");
        tree::create_dir_all(&build_dir)?;
        let output_path = build_dir.join(BUILT_DLL_FILE_NAME);
        tree::copy_file(shipped, &output_path)?;
        progress.report(
            Stage::Build,
            "This release comes with a DLL, so nothing is built.",
        );
        Ok(output_path)
    }

    /// Build the DLL into the Core's own build directory and return its path there.
    fn build(
        &self,
        plan: &Plan,
        source_root: &Path,
        version_string: &str,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, InstallError> {
        let build_dir = self.work_dir.join("build");
        tree::create_dir_all(&build_dir)?;
        let output_path = build_dir.join(BUILT_DLL_FILE_NAME);

        // Drop any DLL left by an earlier run, so a failed build cannot pass off a stale
        // artifact as a fresh one. Everything else in the build directory stays: the
        // toolchain recompiles incrementally out of it.
        tree::remove_file_if_present(&output_path)?;

        progress.report(
            Stage::Build,
            format!(
                "Building the DLL with {}.",
                self.toolchain_runner.toolchain_identity()
            ),
        );
        let request = BuildRequest {
            source_root: source_root.to_path_buf(),
            forty_three_civs: plan.configuration.forty_three_civs,
            build_configuration: plan.configuration.build_configuration,
            version_string: version_string.to_owned(),
            output_path: output_path.clone(),
        };
        self.toolchain_runner
            .build_dll(&request, progress)
            .map_err(InstallError::Build)?;

        if !output_path.is_file() {
            return Err(InstallError::MissingBuiltDll {
                expected: output_path,
            });
        }

        progress.report(Stage::Build, "DLL built.");
        Ok(output_path)
    }

    /// Make the Claimed Folders match the configuration exactly, and touch nothing else.
    fn sync(
        &self,
        plan: &Plan,
        built: &Built<'_>,
        progress: &ProgressReporter,
    ) -> Result<InstallOutcome, InstallError> {
        let Built {
            from_source,
            modpack: staged_modpack,
            luajit: built_luajit,
            patch64,
        } = *built;
        progress.report(Stage::Sync, "Installing into the game.");
        // The mods the player ticked in the Mods menu beside the modpack in the game, before
        // anything of it is replaced: the cache cleared at the end takes their ticks with it,
        // and a Modpack Deployment writes them again (ADR-0021).
        let ticked_beside = if plan.modpack() {
            crate::launch::ticked_beside(&plan.folders, self.modpack_assembler.as_ref())
        } else {
            Vec::new()
        };

        // Resolved before a single deletion, not between them. `fetch` has already checked the
        // same thing, but Sync must not depend on that: the moment this runs after a removal
        // it becomes a way for a Deployment to stop half-done, and the game must never be
        // left half-modified. Nothing to resolve when nothing came from the source - the
        // plan then deploys nothing from it either.
        let sources = match from_source {
            Some(from) => self.resolve_sources(plan, &from.root)?,
            None => Resolved::default(),
        };

        // The 64-bit patch's switch next, when the patch is leaving: putting the game's own
        // settings back is the one step here that can refuse, and a refusal must find the
        // game as it was.
        let patch64_mode_off = self.patch64_before_sync(plan, patch64, progress)?;

        // From here the game is written: until the record at the end, it is not what the last
        // record says. Not before the two refusals above, which leave the game as it was: the
        // record of what is installed was replaced by "unfinished" before them, and a refused
        // switch-off took the page's Play away for a game nothing had touched (found
        // 2026-12-05).
        crate::deployed::begin(&self.work_dir, &plan.folders);

        // The MODS folders this install adds are made first, before anything leaves MODS: on
        // FAT32 and exFAT an entry deleted from a folder leaves room that a folder made after
        // it may take, ahead of names it should follow. No Claimed Folder shares a name with
        // another, so nothing made here is deleted below.
        let direct_folders: Vec<&ResolvedFolder> = sources
            .folders
            .iter()
            .filter(|folder| plan.deploys_directly(&folder.deployment))
            .collect();
        make_new_mods_folders_in_order(&direct_folders, &plan.folders)?;

        let mut removed = Vec::new();
        for folder in plan.removed_folders(&sources) {
            for path in folder.every_path_in(&plan.folders) {
                if !path.exists() {
                    continue;
                }
                tree::remove_if_present(&path)?;
                if !removed.contains(&folder) {
                    // One line per folder, not one per name it has gone by: a player reading
                    // the log does not care that it was found under an older spelling.
                    progress.report(
                        Stage::Sync,
                        format!("Removed {}: it is not part of this install.", folder.label()),
                    );
                    removed.push(folder);
                }
            }
        }

        // Claimed Files sit among content the installer does not own, so they are removed one
        // by one rather than with the folder around them.
        for file in plan.removed_files(&sources) {
            let path = file.path_in(&plan.folders);
            if path.exists() {
                tree::remove_file_if_present(&path)?;
                progress.report(
                    Stage::Sync,
                    format!("Removed {} - not part of this install.", file.file_name()),
                );
            }
        }

        // Sync direct Claimed Folders and (in Modpack mode) the assembled pack concurrently:
        // their destination paths are disjoint, and progress lines are emitted in the exact
        // deterministic order below.

        let (direct_results, modpack_result) = std::thread::scope(|scope| {
            let direct_handles: Vec<_> = direct_folders
                .iter()
                .map(|ResolvedFolder { deployment, from }| {
                    scope.spawn(move || -> Result<(ClaimedFolder, bool), InstallError> {
                        let destination = deployment.claimed.path_in(&plan.folders);
                        for stale in deployment.claimed.every_path_in(&plan.folders) {
                            if stale != destination {
                                tree::remove_if_present(&stale)?;
                            }
                        }
                        tree::copy_selected(from, &destination, &deployment.selection)?;
                        let added_eui = deployment.claimed == ClaimedFolder::UiBc1
                            && crate::layout::add_missing_eui_packages(&destination)?;
                        if let Some(source) = from_source {
                            crate::completion::write_completed(
                                &source.modinfos,
                                deployment.claimed,
                                &destination,
                            )?;
                        }
                        Ok((deployment.claimed, added_eui))
                    })
                })
                .collect();

            let modpack_result = staged_modpack.map(|modpack| -> Result<(bool, bool), InstallError> {
                let destination = ClaimedFolder::Modpack.path_in(&plan.folders);
                tree::copy_all(&modpack.stage, &destination)?;

                let maps = ClaimedFolder::ModpackMaps.path_in(&plan.folders);
                let has_maps = tree::has_entries(&modpack.map_scripts)?;
                if has_maps {
                    tree::copy_all(&modpack.map_scripts, &maps)?;
                } else {
                    tree::remove_if_present(&maps)?;
                }
                let text = ClaimedFile::ModpackMapScriptText.path_in(&plan.folders);
                tree::remove_file_if_present(&text)?;
                let has_text = if let Some(contents) = &modpack.map_script_text {
                    tree::write_file(&text, contents.as_bytes())?;
                    true
                } else {
                    false
                };
                Ok((has_maps, has_text))
            });

            let mut direct_results = Vec::with_capacity(direct_handles.len());
            for handle in direct_handles {
                let res = handle.join().unwrap_or_else(|_| {
                    Err(InstallError::Deployment {
                        action: "sync folder",
                        path: plan.folders.dlc.clone(),
                        cause: std::io::Error::other("folder sync thread panicked"),
                    })
                });
                direct_results.push(res);
            }
            (direct_results, modpack_result)
        });

        let mut deployed = Vec::new();
        for result in direct_results {
            let (claimed, added_eui) = result?;
            if added_eui {
                progress.report(
                    Stage::Sync,
                    "Added the EUI packages missing from UI_bc1 in this version.",
                );
            }
            progress.report(
                Stage::Sync,
                format!("Installed {}.", claimed.folder_name()),
            );
            deployed.push(claimed);
        }
        deployed.sort_unstable();

        // The assembled Modpack, deployed whole. Verbatim: the stage is the Core's own
        // work, Built DLL included, so the source-tree exclusions must not apply.
        let mut deployed_files = Vec::new();
        if let Some(result) = modpack_result {
            let (has_maps, has_text) = result?;
            progress.report(
                Stage::Sync,
                format!("Installed {}.", ClaimedFolder::Modpack.label()),
            );
            deployed.push(ClaimedFolder::Modpack);

            if has_maps {
                progress.report(
                    Stage::Sync,
                    format!("Installed {}.", ClaimedFolder::ModpackMaps.label()),
                );
                deployed.push(ClaimedFolder::ModpackMaps);
            }
            if has_text {
                progress.report(
                    Stage::Sync,
                    format!(
                        "Installed {}.",
                        ClaimedFile::ModpackMapScriptText.file_name()
                    ),
                );
                deployed_files.push(ClaimedFile::ModpackMapScriptText);
            }
            deployed.sort_unstable();
        }

        // A Flavor that takes nothing from the source resolves no file from it either.
        for (file, from) in &sources.files {
            tree::copy_file(from, &file.path_in(&plan.folders))?;
            progress.report(Stage::Sync, format!("Installed {}.", file.file_name()));
            deployed_files.push(*file);
        }
        deployed_files.sort_unstable();

        let built_dll = match from_source {
            Some(from) => Some(self.deploy_dll(plan, from, staged_modpack.is_none(), progress)?),
            None => None,
        };
        // The patch beside the DLL, once the DLL and its fingerprint are in: the fingerprint
        // describes Vox Populi's DLL, which the patch keeps under its fallback name.
        if let (Some(prepared), Some(dll)) = (patch64, &built_dll)
            && let Some(home) = dll.parent()
        {
            self.patch64_after_dll(plan, prepared, home, patch64_mode_off, progress)?;
        }

        // The Replaced File, last of all: it is the one write outside the Claimed set
        // (ADR-0006), so it happens only once everything the installer owns is already right.
        let engine = self.settle_engine(plan, built_luajit, progress)?;
        self.settle_menu_theme(plan, progress)?;
        self.settle_opening_movie(plan, progress)?;

        clear_game_cache(&plan.folders, progress)?;
        if !ticked_beside.is_empty() {
            self.tick_again_beside(plan, &ticked_beside, progress);
        }

        Ok(InstallOutcome {
            deployed,
            removed,
            deployed_files,
            built_dll,
            engine,
            validation: Vec::new(),
            validation_causes: Vec::new(),
            overwritten: Vec::new(),
            failed_files: Vec::new(),
        })
    }

    /// After a Modpack Deployment, which cleared the cache: tick again in the Mods menu the mods
    /// of `beside`, ticked there beside the pack before it, that the new pack does not hold. A
    /// player who keeps a mod there beside the pack - Really Advanced Setup, which players
    /// advise to keep outside it - would otherwise tick it again after every update and
    /// rebuild. Nothing is remembered past this run: the picks are what the pack holds. A
    /// failure does not fail the Deployment, which is in the game by now; it is said, with the
    /// step that does it by hand.
    fn tick_again_beside(&self, plan: &Plan, beside: &[String], progress: &ProgressReporter) {
        match crate::launch::tick_again_beside(
            &plan.folders,
            beside,
            self.modpack_assembler.as_ref(),
        ) {
            Ok(names) if names.is_empty() => {}
            Ok(names) => progress.report(
                Stage::Sync,
                format!(
                    "Ticked again in the Mods menu, beside the modpack: {}.",
                    names.join(", ")
                ),
            ),
            Err((names, error)) => {
                progress.report(Stage::Sync, error.detail());
                let them = if names.len() == 1 { "it" } else { "them" };
                progress.heads_up(
                    Stage::Sync,
                    format!(
                        "Could not tick {} again in the Mods menu, beside the modpack. In the \
                         game, press 'Mods', tick {them} there, then press 'Next'.",
                        names.join(", ")
                    ),
                );
            }
        }
    }

    /// Put the DLL in place and record its Build Fingerprint beside it, returning where it
    /// is in the game.
    ///
    /// The DLL is the only one deployed. In Mods mode it goes at the root of
    /// `(1) Community Patch`; in Modpack mode the assembly already placed it inside the pack
    /// (`copy` is then false), so it is deployed by now either way and only the sidecar's
    /// home differs.
    fn deploy_dll(
        &self,
        plan: &Plan,
        from: &FromSource,
        copy: bool,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, InstallError> {
        let dll_home = deployed_dll_home(&plan.folders, plan.configuration.install_mode);
        let dll_destination = dll_home.join(BUILT_DLL_FILE_NAME);
        if copy {
            tree::copy_file(&from.dll, &dll_destination)?;
            progress.report(Stage::Sync, "Installed the DLL.");
        }

        // The Build Fingerprint sidecar, beside the DLL it describes (both inside a Claimed
        // Folder). Hashed from the deployed copy, so what is recorded is what a later
        // launch will re-hash. A failure on this path only ever costs a rebuild, never a
        // false skip, so it does not fail an otherwise complete Deployment - but it is said
        // out loud: "it rebuilds every time" must be diagnosable from what the user can
        // show us.
        let sidecar = dll_home.join(FINGERPRINT_FILE_NAME);
        let recorded = match fnv1a64_of_file(&dll_destination) {
            Some(hash) => std::fs::write(&sidecar, from.fingerprint.sidecar_contents(hash)).is_ok(),
            None => false,
        };
        if !recorded {
            progress.report(
                Stage::Sync,
                format!(
                    "Could not write {}, so the next install will build the DLL again.",
                    sidecar.display()
                ),
            );
        }
        Ok(dll_destination)
    }

    /// Bring the game's main menu theme into line with the configuration.
    ///
    /// The replacement is generated here and now: a WAV in the game's own format carrying a
    /// minute of zeros. Only Brave New World's copy is touched. Vox Populi requires Brave New
    /// World, so that is the theme the menu plays; the base game's and Gods & Kings' copies
    /// stay as they are.
    fn settle_menu_theme(
        &self,
        plan: &Plan,
        progress: &ProgressReporter,
    ) -> Result<(), InstallError> {
        let silent = plan.configuration.menu_theme == crate::MenuTheme::Silent;
        let theme = silent.then(crate::replaced::silent_theme);
        self.settle_carried_replacement(
            plan,
            ReplacedFile::MenuTheme,
            theme.as_deref(),
            "Silenced the main menu theme. The original was saved.",
            progress,
        )
    }

    /// Put the game's opening movie back where an earlier installer swapped in the Vox Populi
    /// intro, which this one no longer offers (ADR-0032): the original it saved goes back, and
    /// with none saved the movie is left as it is.
    fn settle_opening_movie(&self, plan: &Plan, progress: &ProgressReporter) -> Result<(), InstallError> {
        self.settle_carried_replacement(plan, ReplacedFile::OpeningMovie, None, "", progress)
    }

    /// Bring a Replaced File that needs nothing built into line with the configuration:
    /// write `replacement` over it, or put the original back when there is none.
    ///
    /// The same shape as [`Self::settle_engine`] and for the same reason - a choice that only
    /// works one way is not a checkbox.
    fn settle_carried_replacement(
        &self,
        plan: &Plan,
        file: ReplacedFile,
        replacement: Option<&[u8]>,
        replaced_message: &str,
        progress: &ProgressReporter,
    ) -> Result<(), InstallError> {
        let destination = file.path_in(&plan.folders);
        let backups = self.backups();
        let what = file.describe();

        let Some(replacement) = replacement else {
            if backups.holds_a_replacement(file) {
                progress.report(
                    Stage::Sync,
                    format!(
                        "The saved {what} came from the installer, not the game, so it was not \
                         put back. To restore the original, verify the game files in Steam."
                    ),
                );
            }
            match backups.restore(file, &destination)? {
                Restored::FromBackup => {
                    progress.report(Stage::Sync, format!("Put the original {what} back."));
                }
                // The installer's file in the game with no original saved - the App Data
                // Store was cleared while it was in: only Steam has the game's own.
                Restored::NothingToRestore
                    if crate::replaced::file_is_a_replacement(file, &destination) =>
                {
                    progress.report(
                        Stage::Sync,
                        format!(
                            "The {what} is still the one from the installer, and the original \
                             was not saved. To restore it, verify the game files in Steam."
                        ),
                    );
                }
                Restored::NothingToRestore => {}
            }
            return Ok(());
        };

        // Nothing to replace. A player without Brave New World cannot be running Vox Populi,
        // so this is a broken installation rather than a choice to act on - and writing a file
        // into a folder the game does not have would be worse than doing nothing.
        if !destination.is_file() && !backups.holds(file) {
            progress.report(
                Stage::Sync,
                format!(
                    "Skipped the {what}: its Brave New World file is missing."
                ),
            );
            return Ok(());
        }

        if backups.discard_replacement(file)? {
            progress.report(
                Stage::Sync,
                format!(
                    "Threw away a saved {what} that came from the installer, not the game. To \
                     save the original, verify the game files in Steam, then install again."
                ),
            );
        }
        backups.back_up_once(file, &destination)?;
        tree::write_file(&destination, replacement)?;
        progress.report(Stage::Sync, replaced_message);
        Ok(())
    }

    /// Bring the game's Lua engine into line with the configuration.
    ///
    /// Symmetric on purpose, and that symmetry is the whole point: turning the choice on
    /// replaces the engine, so turning it off has to put the original back. Without the second
    /// half the checkbox is one-way - a player who tries LuaJIT and dislikes it has no way to
    /// undo it short of uninstalling the entire Deployment, which is not what unticking a box
    /// means anywhere else in this installer.
    fn settle_engine(
        &self,
        plan: &Plan,
        built: Option<&Path>,
        progress: &ProgressReporter,
    ) -> Result<EngineOutcome, InstallError> {
        let destination = ReplacedFile::LuaEngine.path_in(&plan.folders);
        let backups = self.backups();

        let Some(built) = built else {
            // A held backup that is really a LuaJIT cannot put anything back, and the player
            // needs telling rather than a silent "nothing to restore" - their game is still
            // running the replacement.
            if backups.holds_a_replacement(ReplacedFile::LuaEngine) {
                progress.report(
                    Stage::Sync,
                    "The saved Lua engine is LuaJIT, not the original, so it was not put back. \
                     To restore the original, verify the game files in Steam.",
                );
            }
            // Driven by what the Backup Store holds rather than by what the configuration
            // said last time: the remembered settings can be rewritten by an older build
            // that has never heard of this choice, but a held backup is proof that an engine
            // was replaced and still needs putting back.
            return Ok(
                match backups.restore(ReplacedFile::LuaEngine, &destination)? {
                    Restored::FromBackup => {
                        progress.report(Stage::Sync, "Put the original Lua engine back.");
                        EngineOutcome::Restored
                    }
                    Restored::NothingToRestore => EngineOutcome::Untouched,
                },
            );
        };

        // A store written before `back_up_once` learned to recognise a LuaJIT may be holding
        // one. Throwing it away here is what lets the player recover: verify the game's files
        // so the stock engine is back, run the installer again, and the line below banks the
        // real one. Left in place it would never be replaced, because the "once" guard treats
        // any held file as the original.
        if backups.discard_replacement(ReplacedFile::LuaEngine)? {
            progress.report(
                Stage::Sync,
                "Threw away a saved Lua engine that was LuaJIT, not the original. To save the \
                 original, verify the game files in Steam, then install again.",
            );
        }

        // Only from the game's own copy, and only the first time. By the second Deployment
        // the file sitting there is the installer's own engine, and saving that would
        // destroy the only copy of the original.
        backups.back_up_once(ReplacedFile::LuaEngine, &destination)?;
        tree::copy_file(built, &destination)?;
        progress.report(
            Stage::Sync,
            "Installed LuaJIT. The original Lua engine was saved.",
        );
        Ok(EngineOutcome::Replaced)
    }

    /// Check a Local Repo without installing it (ticket 24): the game's database check on what
    /// a Mods Deployment of `plan` would put in MODS, and every mod's `.modinfo` against its
    /// `.civ5proj`. Nothing is written into the checkout or the game; the merge is thrown away.
    pub fn check_local_repo(
        &self,
        plan: &Plan,
        progress: &ProgressReporter,
    ) -> Result<crate::RepoCheck, InstallError> {
        let crate::InstallationSource::LocalRepo { .. } = &plan.configuration.source else {
            return Err(InstallError::UnsupportedConfiguration {
                message: "Only a local checkout can be checked. Choose it under 'For mod \
                          developers'."
                    .to_owned(),
                detail: "check_local_repo: not a Local Repo".to_owned(),
            });
        };
        let (source, modinfos) = self.fetch(plan, progress)?;
        let resolved = self.resolve_sources(plan, &source.root)?;
        // The checkout alone: what a developer is checking is their own data.
        let (data, failed_files) = match crate::modpack::check_data(
            plan,
            &resolved,
            &modinfos,
            &[],
            &self.work_dir,
            self.modpack_assembler.as_ref(),
            progress,
        ) {
            Ok(checked) => (
                crate::DataCheck::Checked(crate::repo_check::locate(
                    checked.lines,
                    &checked.updates,
                    &source.root,
                )),
                checked.failed,
            ),
            Err(skipped) => {
                progress.heads_up(Stage::Check, skipped.clone());
                (crate::DataCheck::Skipped(skipped), Vec::new())
            }
        };
        let modinfos = crate::repo_check::modinfo_drift(&source.root, progress)?;
        Ok(crate::RepoCheck {
            data,
            failed_files,
            modinfos,
        })
    }

    /// Remove every Claimed Folder, restoring an unmodded game.
    ///
    /// Uninstall does not need an Installation Source, a Version, or a build - it is Sync's
    /// removal half on its own, applied to the whole Claimed set rather than to the part of it
    /// that a configuration leaves out.
    pub fn uninstall(
        &self,
        folders: &GameFolders,
        progress: &ProgressReporter,
    ) -> Result<UninstallOutcome, InstallError> {
        folders.check()?;
        progress.report(Stage::Sync, "Removing Vox Populi from the game.");
        // Before anything goes: the game's own settings back in config.ini, which only the
        // patch's switch can tell from its own.
        self.switch_patch64_off(folders, progress)?;
        // Forgotten only once everything is out: an Uninstall that stops partway leaves a
        // game that is not to be played either.
        crate::deployed::begin(&self.work_dir, folders);

        let mut removed = Vec::new();
        for folder in ClaimedFolder::ALL {
            for path in folder.every_path_in(folders) {
                if !path.exists() {
                    continue;
                }
                tree::remove_if_present(&path)?;
                if !removed.contains(&folder) {
                    progress.report(Stage::Sync, format!("Removed {}.", folder.label()));
                    removed.push(folder);
                }
            }
        }

        let mut removed_files = Vec::new();
        for file in ClaimedFile::ALL {
            let path = file.path_in(folders);
            if path.exists() {
                tree::remove_file_if_present(&path)?;
                progress.report(Stage::Sync, format!("Removed {}.", file.file_name()));
                removed_files.push(file);
            }
        }

        // Unconditional, and deliberately so: Uninstall is not given a configuration, so it
        // cannot know whether the engine was ever replaced. Leaving a replaced engine behind
        // would make "restoring an unmodded game" untrue, and restoring when nothing was
        // replaced costs a `is_file` check that answers no.
        let engine_restored = self.backups().restore(
            ReplacedFile::LuaEngine,
            &ReplacedFile::LuaEngine.path_in(folders),
        )?;
        if engine_restored == Restored::FromBackup {
            progress.report(Stage::Sync, "Restored the original Lua engine.");
        }
        // Unconditional for the same reason, and reported separately: a player who silenced
        // the menu and then uninstalled should hear the theme again without being told to go
        // and find it themselves.
        if self.backups().restore(
            ReplacedFile::MenuTheme,
            &ReplacedFile::MenuTheme.path_in(folders),
        )? == Restored::FromBackup
        {
            progress.report(Stage::Sync, "Restored the original main menu theme.");
        }
        if self.backups().restore(
            ReplacedFile::OpeningMovie,
            &ReplacedFile::OpeningMovie.path_in(folders),
        )? == Restored::FromBackup
        {
            progress.report(Stage::Sync, "Restored the original opening movie.");
        }

        clear_game_cache(folders, progress)?;
        crate::deployed::forget(&self.work_dir);
        progress.report(Stage::Sync, "Your game is back to how it was.");

        Ok(UninstallOutcome {
            removed,
            removed_files,
            engine_restored,
        })
    }
}

/// Where the deployed DLL (and its fingerprint sidecar) lives for a given install mode:
/// the root of `(1) Community Patch` - in MODS, or inside the Modpack.
pub(crate) fn deployed_dll_home(folders: &GameFolders, mode: crate::InstallMode) -> PathBuf {
    match mode {
        crate::InstallMode::Mods => ClaimedFolder::CommunityPatch.path_in(folders),
        crate::InstallMode::Modpack => ClaimedFolder::Modpack
            .path_in(folders)
            .join("Mods")
            .join(ClaimedFolder::CommunityPatch.folder_name()),
    }
}

/// Make the MODS folders this Deployment adds, one after another in the order Windows lists
/// folders by name, before the copies into them run side by side.
///
/// On FAT32 and exFAT, Windows lists the entries of a folder in the order they were made, not
/// by name, and the scan the game runs after a cleared cache - a start from Steam rather than
/// from Play - registers the mods in the order it finds them. That order decides which copy of
/// a file of one name the game uses (ADR-0019). Made by the copies themselves, the folders came
/// in whichever order the threads got there. A folder already there keeps its place.
fn make_new_mods_folders_in_order(
    direct_folders: &[&ResolvedFolder],
    folders: &GameFolders,
) -> Result<(), InstallError> {
    let claimed: Vec<ClaimedFolder> =
        direct_folders.iter().map(|folder| folder.deployment.claimed).collect();
    let is_there = |path: &Path| std::fs::symlink_metadata(path).is_ok();
    for path in new_mods_folders_in_order(&claimed, folders, is_there) {
        tree::create_dir_all(&path)?;
    }
    Ok(())
}

/// Of the Claimed Folders `claimed`, the ones in MODS that are not there yet by `is_there`, in
/// the order Windows lists folders by name: where [`make_new_mods_folders_in_order`] makes them,
/// in the order it makes them. Apart from the file system, so that the order is tested where
/// the file system does not show it - by name on NTFS, by hash on ext4.
fn new_mods_folders_in_order(
    claimed: &[ClaimedFolder],
    folders: &GameFolders,
    is_there: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut new: Vec<ClaimedFolder> = claimed
        .iter()
        .copied()
        .filter(|claimed| claimed.target() == crate::DeploymentTarget::ModsFolder)
        .filter(|claimed| !is_there(&claimed.path_in(folders)))
        .collect();
    new.sort_by_cached_key(|claimed| {
        crate::modpack::windows_order(Path::new(claimed.folder_name()))
    });
    new.into_iter().map(|claimed| claimed.path_in(folders)).collect()
}

/// Empty the game's `cache` folder on the player's say-so (More options), the game closed: it
/// builds it again at its next start. The ticks of its Mods menu are in it and go with it; Play
/// here writes them again (`launch.rs`) - with a modpack deployed, all but the ticks of mods
/// beside it, which only the player makes there: the page names them beforehand and says to
/// tick them again. Saves, settings and `ModUserData` are not in it.
pub fn clear_the_game_cache(folders: &GameFolders) -> Result<(), InstallError> {
    clear_game_cache(folders, &ProgressReporter::silent())
}

/// Empty the game's `cache` folder - the one path outside the Claimed Folders the installer
/// may touch, and the fix for the stale-cache corruption the community works around by
/// hand. `ModUserData` is its sibling and is deliberately left alone.
fn clear_game_cache(
    folders: &GameFolders,
    progress: &ProgressReporter,
) -> Result<(), InstallError> {
    // `check` has already established that the MODS and Text Folders agree on where the game
    // is, so this is a real location rather than a guess.
    let Some(cache) = folders.cache() else {
        return Ok(());
    };
    tree::clear_directory_contents(&cache)?;
    progress.report(Stage::Sync, "Cleared the game cache.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> GameFolders {
        GameFolders {
            mods: PathBuf::from("/docs/MODS"),
            dlc: PathBuf::from("/game/Assets/DLC"),
            text: PathBuf::from("/docs/Text"),
            game_root: PathBuf::from("/game"),
        }
    }

    /// The MODS folders an install adds come in the order of their names, as Windows compares
    /// them, whatever order the plan holds them in; one already there and the folders in the
    /// DLC folder are left out. Tested here because the file systems the tests run on, ext4 and
    /// NTFS, do not show the order folders were made in: only tmpfs here does
    /// (`new_mods_folders_are_made_in_the_order_of_their_names` in `tests/deployment.rs`).
    ///
    /// The names of the MODS folders sort the same in upper case as written; where the case
    /// changes the order (`alpha` before `Beta`) is tested with `windows_order` itself, in
    /// `tests/modpack.rs`.
    #[test]
    fn new_mods_folders_come_in_the_order_of_their_names() {
        // In the order of `ClaimedFolder::ALL`, not of the names: by it `(3) CSD for VP` comes
        // after `(6b)`, and `(4a) Promotion Icons for VP` after `(4a) Squads for VP`.
        let claimed = [
            ClaimedFolder::CommunityPatch,
            ClaimedFolder::VoxPopuli,
            ClaimedFolder::EuiCompatibilityFiles,
            ClaimedFolder::FortyThreeCivsCommunityPatch,
            ClaimedFolder::SquadsForVoxPopuli,
            ClaimedFolder::NoEuiCompatibilityFiles,
            ClaimedFolder::CityStateDiplomacy,
            ClaimedFolder::PromotionIcons,
            ClaimedFolder::UiBc1,
        ];
        let there = Path::new("/docs/MODS/(1) Community Patch");

        let new = new_mods_folders_in_order(&claimed, &folders(), |path| path == there);

        let by_name = [
            "(2) Vox Populi",
            "(3) CSD for VP",
            "(3a) VP - EUI Compatibility Files",
            "(3b) 43 Civs Community Patch",
            "(4a) Promotion Icons for VP",
            "(4a) Squads for VP",
            "(6b) Vox Populi - Compatibility Files (No-EUI)",
        ];
        let expected: Vec<PathBuf> =
            by_name.iter().map(|name| folders().mods.join(name)).collect();
        assert_eq!(new, expected);
    }
}
