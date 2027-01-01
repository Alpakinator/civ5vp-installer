//! The headless Core of the Civ 5 VP Installer.
//!
//! This crate is the single primary seam described in `docs/spec.md`: it accepts an
//! [`InstallConfiguration`] plus resolved [`GameFolders`], produces a [`Plan`], executes it,
//! and reports progress and results. It knows nothing about egui - that is enforced by the
//! crate boundary rather than by convention.
//!
//! Exactly three boundaries are injected into [`Core`]: the [`SourceProvider`] (where mod
//! files and DLL sources come from), the [`ToolchainRunner`] (which compiles the Built DLL),
//! and the [`ModpackAssembler`] (which merges and dumps the Modpack's databases). Everything
//! else - planning, exclusions, Sync - is concrete behind this API.
//!
//! Vocabulary is `CONTEXT.md`'s, exactly.

// No panicking paths in code reachable from the UI. These are crate-level, so the
// integration tests under `tests/` (separate crates) are free to `unwrap` as usual.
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

mod blocked_dlc;
mod boundaries;
mod bug_report;
mod share;
mod cache_check;
mod catalogue;
mod catalogue_search;
mod checkout;
mod civ5proj;
mod claimed;
mod completion;
mod configuration;
mod deployed;
mod detect;
mod direct_launch;
mod dll_mods;
mod error;
mod fingerprint;
mod install;
mod launch;
mod layout;
mod lua_replacements;
mod md5;
mod menu_entry;
mod mod_groups;
mod modinfo;
mod parts;
mod modpack;
mod patch64;
mod plan;
mod progress;
mod proton;
mod replaced;
mod run_time;
pub use run_time::install_share;
mod repo_check;
mod settings;
mod sha256;
pub use sha256::sha256_hex_of_file;
mod tree;
mod validation_causes;
mod versions;
mod xml_scan;

pub use share::{
    DlcDifference, GameLua, MULTIPLAYER_NEEDS_LUAJIT, ModpackCode, SHARED_RECIPE, SharedModpack,
    archive_is_a_recipe, differing_files, dlc_name, game_dlc, game_language, game_lua,
    language_name, modpack_code,
};
pub use bug_report::{
    BUG_REPORT_LIMIT, Crash, LAUNCHER_ISSUES_URL, Packed, PackedReport, ReportPart,
    VP_ISSUES_URL, bug_logging, crashes, megabytes, set_bug_logging,
};
pub use boundaries::{
    BoundaryError, BuildRequest, CacheState, CppStandard, LocalizedText, LuaJitBuildRequest, MergedMods,
    DllPostProcessing, FailedUpdate, MaterializedSource, MergeReport, OverwrittenValue, ModRegistration, ModTick, ModpackAssembler, ModsTableRow,
    ModpackDatabaseJob, ModsUnticked, AudioOverrides, Patch64BuildRequest, RegisteredEntryPoint,
    RegisteredFile, RegisteredRelationship, SourceMerge, SourceProvider, TicksWritten, ToolchainRunner,
};
pub use cache_check::{
    CHECKED_DATABASES, CacheComparison, CacheStarts, DatabaseComparison, DatabaseVerdict,
};
pub use catalogue_search::search_catalogue;
pub use catalogue::{
    CatalogueEntry, CatalogueMod, CatalogueOutcome, CatalogueStanding, CatalogueUpdate,
    CatalogueTaken, FetchedMod, MOD_HEADINGS, ModToRemove, SaveVerdict, catalogue,
    check_catalogue, github_repository,
};
pub use checkout::{CheckoutRef, current_ref};
pub use parts::{ModPart, ModParts, mod_parts, set_mod_part};
pub use claimed::{ClaimedFile, ClaimedFolder, DeploymentTarget, GameFolders};
pub use configuration::{
    BuildConfiguration, DllSource, Eui, Flavor, FortyThreeCivs, InstallConfiguration, InstallMode,
    InstallationSource, LuaJitEngine, MenuTheme, Patch64Choice, Version,
};
pub use deployed::DeploymentState;
pub use detect::{
    BrowseField, BrowseRequest, BrowseStart, DetectedGame, Detection, DocumentsFolder, FolderKind,
    FolderRejected, GameInstallation, RejectionReason, SearchLocations, browse_start, detect_game,
    game_folders, home_directory, resolve_game_folders, validate_documents_folder,
    validate_game_installation,
};
pub use direct_launch::{
    DIRECT_LAUNCH_EXE, DirectLaunch, STEAM_APP_ID_FILE, direct_launch, ensure_steam_app_id,
};
pub use error::{GameFolderProblem, InstallError, SourceItem};
pub use fingerprint::{
    DLL_SOURCE_INPUT_ROOTS, DllProvenance, dll_source_identity, label_in_sidecar,
};
pub use install::{Core, InstallOutcome, UninstallOutcome, clear_the_game_cache};
pub use launch::{
    LaunchList, LaunchMod, LaunchOutcome, LaunchTicks, MODS_DATABASE_FILE_NAME, ModDetails,
    registrations_for_every_mod,
};
pub use menu_entry::{
    MenuEntryError, MenuEntryState, MenuPlaces, add_menu_entry, refresh_menu_entry,
    remove_menu_entry,
};
pub use modpack::{
    ExtraModOffer, ExtraModScan, ModNote, Patch64ForMod, RefusedMod, extra_mod_offer, other_packs,
};
pub use patch64::{
    KEPT_DLL_FILE_NAME, KnownExeBuild, OPTIONS_FILE_NAME, OptionSetting, PATCH64_ISSUES_PAGE,
    PATCH64_RELEASES_PAGE, PATCH64_REPOSITORY, PROXY_INI_FILE_NAME, Patch64Catalog, Patch64Lookup,
    Patch64Offer,
    Patch64Option, Patch64OptionGroup, Patch64OptionKind, Patch64OptionSection, Patch64OptionState,
    Patch64DllBuild, Patch64FileChange, Patch64FileRoot,
    Patch64GraphicsCaps, Patch64Pack, Patch64Package, Patch64PackageZip,
    Patch64Payload, Patch64Preset, Patch64PresetValue, Patch64Profile, Patch64Release,
    Patch64Status, Patch64SwitchKeys,
    Patch64ValueChoice,
};
pub use mod_groups::{ModGroup, ModGroupMember, clean_name as clean_mod_group_name};
pub use plan::Plan;
pub use proton::{
    GameProcess, PICK_PROTON_IN_STEAM, ProtonChoice, ProtonRun, ProtonSetup, ProtonSetupError,
    RECOMMENDED_PROTON, SHIM_FILE_NAME, ShimState, StartupCrash, SteamTool, WOW64_SINCE_PROTON,
    last_proton_run, note_proton_run, proton_run, proton_setup, set_up_proton,
    undo_proton_setup,
};
pub use progress::{CancelToken, ProgressEvent, ProgressReporter, Stage};
pub use replaced::{BackupStore, EngineOutcome, ReplacedFile, Restored};
pub use repo_check::{DataCheck, DataFinding, ModinfoDrift, NearMiss, RepoCheck, SourceSpot};
pub use settings::{AppDataStore, Settings, SettingsError, Startup, start_up};
pub use versions::{SaveCompatibility, UnofficialVersion, VersionCatalog};

/// The file name of the Built DLL, in the game's MODS Folder and in the build directory.
pub const BUILT_DLL_FILE_NAME: &str = "CvGameCore_Expansion2.dll";
