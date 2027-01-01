//! The egui shell.
//!
//! Nothing here decides anything. It collects paths, hands them to the Core, and
//! renders what comes back. Which folders are Claimed, whether a Flavor is legal, what order
//! things happen in, whether a folder really is the game, where the MODS Folder lives inside
//! it, what to tell a player whose game cannot be used - all of that lives behind [`Core`] and
//! the Core's detection functions. Every sentence this file puts on screen either came out of
//! the Core or is a fixed label.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use civ5vp_core::{
    AppDataStore, BrowseField, BrowseRequest, BuildConfiguration, CheckoutRef, Core, DllSource,
    Eui, Flavor, FolderRejected, FortyThreeCivs, GameFolders, InstallConfiguration, InstallError,
    InstallMode, InstallationSource, LuaJitEngine, MenuTheme, Patch64Choice,
    ProgressEvent, ProgressReporter, SaveCompatibility, SearchLocations, Settings, Version,
    VersionCatalog, browse_start, home_directory, resolve_game_folders, start_up,
};

use crate::browse::{Browsing, FileSystemChoice};
use crate::deco::{BlocksRays as _, Tip as _};
use crate::{deco, placeholder, theme};

mod about;
mod installed;
pub use about::INSTALLER_GITHUB_LABEL;
pub mod links;
pub mod menu;
mod mod_groups;
mod mod_tip;
mod patch64;
mod proton;
pub use mod_groups::{
    DELETE_MOD_GROUP, DELETE_MOD_GROUP_YES, MOD_GROUP_NAME, REPLACE_MOD_GROUP, SAVE_MOD_GROUP,
};
pub use patch64::{
    PATCH64_OPTIONS_CAPTION, PATCH64_REPORT_LINK, PATCH64_RESET_OPTIONS,
    ALL_PATCH64_OPTIONS, SIXTY_FOUR_BIT_CHOICE, THIRTY_TWO_BIT_CHOICE,
};
use patch64::{Patch64Options, Patch64Releases};

/// The page's scroll area, by name: the held click reads and sets its offset.
const PAGE_SCROLL: &str = "page";

/// How often the Dev-mode branch line re-reads `HEAD`. Short enough that switching branch in
/// another window and looking back here feels immediate; long enough that the cost is a file
/// read a second, of a file the operating system already has in memory.
const CHECKOUT_REF_POLL: Duration = Duration::from_secs(1);

/// How often the MODS folder is re-listed while the modpack's mod list is on screen. Three
/// times the branch line's interval because the work is larger - every `.modinfo` in the
/// folder, not one file - and the answer changes far less often.
const EXTRA_MODS_POLL: Duration = Duration::from_secs(3);

/// How often the window looks for news from a running install, which has no way to wake it.
/// Ten times a second is quicker than anyone reads the activity log; painting every frame
/// instead would redraw an unchanged window at the display's refresh rate, on the CPU the
/// compile beside it is using.
const RUNNING_POLL: Duration = Duration::from_millis(100);

/// How long after Play the game may take to show as running. Until then, or until it shows,
/// Play stays off and the tracery on; after it, the start is taken to have come to nothing
/// (Steam's launch choices closed, say) and Play comes back.
const LAUNCH_WAIT: Duration = Duration::from_secs(90);

/// Why an install or an uninstall waits while the game runs.
const GAME_IN_THE_WAY: &str = "Close the game first: it is using the files this changes.";

/// How often the Play panel looks for a running game. Launch is refused while it runs, and
/// the button has to come back on its own once the player quits.
const GAME_POLL: Duration = Duration::from_secs(2);

/// The widest the page's one column gets: wider, a short list stretches across the screen.
const PAGE_WIDTH: f32 = 860.0;

/// How many lines the Details under the bar are always tall enough to hold: a fixed promise,
/// whatever else the page holds. They scroll within themselves beyond that.
const MIN_ACTIVITY_LINES: f32 = 8.0;

/// Something re-read on a timer, off the thread that draws (2026-12-01): the list of the
/// machine's processes, the MODS folder. Read where the page is drawn, each stopped every
/// frame for as long as it took - tens of milliseconds every two or three seconds here, far
/// more on Windows, where a question to the disk costs more - and that was the page
/// stuttering as it scrolled. The first reading of each is still made in place, so the page
/// is whole on its first frame.
pub(crate) struct Background<T> {
    pending: Option<Receiver<T>>,
    started: Option<Instant>,
}

impl<T> Default for Background<T> {
    fn default() -> Self {
        Self {
            pending: None,
            started: None,
        }
    }
}

impl<T: Send + 'static> Background<T> {
    /// Nothing is being worked out, and the last was started `every` ago or more.
    pub(crate) fn due(&self, every: Duration) -> bool {
        self.pending.is_none()
            && self
                .started
                .is_none_or(|started| started.elapsed() >= every)
    }

    /// Work it out on a thread of its own; the page is drawn again when it is done.
    pub(crate) fn start(&mut self, ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) {
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
        self.pending = Some(receiver);
        self.started = Some(Instant::now());
    }

    /// What was worked out, once, when it is done.
    pub(crate) fn take(&mut self) -> Option<T> {
        match self.pending.as_ref()?.try_recv() {
            Ok(found) => {
                self.pending = None;
                Some(found)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
        }
    }

    /// Something newer was read in place meanwhile: what is being worked out is not wanted.
    pub(crate) fn forget(&mut self) {
        self.pending = None;
    }
}

/// Presentation state, not domain state - deliberately not public.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Ready,
    Installing,
    Installed {
        summary: String,
        /// What the game's own database check would find that this install brought.
        validation: Vec<String>,
        /// What brought it: whose rows, and which mod left out adds what they need.
        causes: Vec<String>,
        /// Two of the player's mods changing the same values, a sentence for each two.
        overwritten: Vec<String>,
        /// Each database file of the mods that failed, a sentence each (ADR-0046).
        failed_files: Vec<String>,
    },
    Failed {
        message: String,
        /// The failure is fixed by uninstalling first: Uninstall is offered beside it.
        uninstall_first: bool,
        /// Steps that can fix it, shown when the message is hovered.
        help: Option<String>,
    },
    /// A Local Repo being checked (ticket 24).
    Checking,
    /// A mod of the catalogue being downloaded, or taken back to its version before
    /// (ADR-0028).
    Downloading,
    /// What Check found.
    Checked(civ5vp_core::RepoCheck),
}

/// The screens `--screenshot` renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    FoldersNeeded,
    Ready,
    Installing,
    Installed,
    /// Installed from a Local Repo whose data the game's own check would fault: the finding
    /// in red under the result (ADR-0017).
    InstalledWithProblems,
    /// A modpack whose player's mods break the data: the findings, and above them which mod
    /// wrote the broken rows and which mod left out adds what they need - a player's report
    /// (2026-12-09).
    ModpackWithProblems,
    /// Dev mode after Check: upstream d88c1c80f's typo pointed back into its sources, and
    /// a `.modinfo` behind its `.civ5proj`.
    CheckedLocalRepo,
    Failed,
    /// The Ready page with the file browser open over it - what a `Browse` click looks like.
    Browsing,
    /// The Ready page with Community Patch alone chosen: the header's tile reads "CP".
    CommunityPatchOnly,
    /// The Ready page building a modpack of only the player's own mods: the tile reads
    /// "MOD", and the mod list shows a mod that is offered only because another one ticked
    /// brings the file it plugs into.
    OwnModsModpack,
    /// The Ready page with the "What to install" list open: each choice's card and emblem.
    ChoosingFlavor,
    /// Vox Populi installed and current - the button reads Play - with More options and the
    /// developers' section unfolded.
    MoreOptions,
    /// Vox Populi installed with the 64-bit patch, its options unfolded (ADR-0022).
    Patch64Options,
    /// An older release installed while a newer one is out: the big button still plays what
    /// is installed, and the update is the smaller button under it.
    NewRelease,
    /// A modpack built by an older launcher: Play stays the big button, and the smaller one
    /// under it rebuilds the pack, with the line above saying why.
    OlderModpack,
    /// A mod baked into the modpack changed in MODS since the build: the big button rebuilds
    /// it, and the line under it names the mod.
    ModpackModsChanged,
    /// A modpack built with database files that fail, as they fail in the game (ADR-0046): a
    /// file of a mod of the player and one of what the launcher installs, in red above the
    /// findings of the check.
    ModpackWithFailingFiles,
    /// A modpack build stopped before the files of Vox Populi, which would fail on the copy of
    /// the game data it is built on, as it holds part of the Community Patch (ADR-0046): the
    /// message says the step, and its hover all the steps that can fix it.
    BaseHoldsTheCommunityPatch,
    /// "Report a bug" after a report was made: its size, where it goes, and the links to both
    /// places (ADR-0037).
    BugReportMade,
    /// "Report a bug" after a report whose needs alone are over the limit: in the colour of a
    /// warning, how to send it through a file host instead.
    BugReportTooLarge,
}

impl Screen {
    pub const ALL: [Self; 21] = [
        Self::FoldersNeeded,
        Self::Ready,
        Self::Installing,
        Self::Installed,
        Self::InstalledWithProblems,
        Self::ModpackWithProblems,
        Self::CheckedLocalRepo,
        Self::Failed,
        Self::Browsing,
        Self::CommunityPatchOnly,
        Self::OwnModsModpack,
        Self::ChoosingFlavor,
        Self::MoreOptions,
        Self::Patch64Options,
        Self::NewRelease,
        Self::OlderModpack,
        Self::ModpackModsChanged,
        Self::ModpackWithFailingFiles,
        Self::BaseHoldsTheCommunityPatch,
        Self::BugReportMade,
        Self::BugReportTooLarge,
    ];

    /// Used to name the PNG this screen renders to.
    pub fn file_stem(self) -> &'static str {
        match self {
            Self::FoldersNeeded => "folders-needed",
            Self::Ready => "ready",
            Self::Installing => "installing",
            Self::Installed => "installed",
            Self::InstalledWithProblems => "installed-with-problems",
            Self::ModpackWithProblems => "modpack-with-problems",
            Self::CheckedLocalRepo => "checked-local-repo",
            Self::Failed => "failed",
            Self::Browsing => "browsing",
            Self::CommunityPatchOnly => "ready-community-patch",
            Self::OwnModsModpack => "ready-own-mods-modpack",
            Self::ChoosingFlavor => "choosing-what-to-install",
            Self::MoreOptions => "more-options",
            Self::Patch64Options => "installed-64-bit-options",
            Self::NewRelease => "new-release",
            Self::OlderModpack => "older-modpack",
            Self::ModpackModsChanged => "modpack-mods-changed",
            Self::ModpackWithFailingFiles => "modpack-with-failing-files",
            Self::BaseHoldsTheCommunityPatch => "base-holds-the-community-patch",
            Self::BugReportMade => "bug-report-made",
            Self::BugReportTooLarge => "bug-report-too-large",
        }
    }
}

/// A Deployment or an Uninstall on the worker thread. The result is the finished sentence -
/// built by the worker from the Core's outcome - so both operations share one shape.
struct RunningInstall {
    progress: Receiver<ProgressEvent>,
    result: Receiver<Result<Finished, InstallError>>,
    /// When the click happened - the finished line reports the honest wall-clock cost,
    /// which on a first run is dominated by the Toolchain Bootstrap.
    started: std::time::Instant,
    /// An install's way to be cancelled while it prepares; none for an uninstall or a check.
    cancel: Option<civ5vp_core::CancelToken>,
    /// An install's choices, and how long the same install took last time: what the main
    /// button's frames turn by while it runs, and what is remembered when it finishes. None
    /// for anything else.
    timed: Option<(InstallConfiguration, Option<std::time::Duration>)>,
    /// The step the run is at, by its last report: what the frames go by with no length
    /// remembered.
    stage: Option<civ5vp_core::Stage>,
}

/// What a finished run hands back: the sentence for the status line, and what the game's
/// own database check found, shown beside it.
enum Finished {
    /// An install or uninstall: the sentence, and what the game's check would find.
    Run {
        summary: String,
        validation: Vec<String>,
        causes: Vec<String>,
        overwritten: Vec<String>,
        failed_files: Vec<String>,
        /// The mods it put in the MODS folder, by ID, for the Launch Picks.
        mods_to_tick: Vec<String>,
    },
    /// A Check of the Local Repo.
    Check(civ5vp_core::RepoCheck),
    /// The installer's own release `tag` put in this program's place (ADR-0030).
    InstallerUpdated { tag: String },
    /// A mod of the catalogue downloaded, updated or taken back: what to say of it, and
    /// whether that is a warning. `replaced`: a version in MODS made way for another, which
    /// a Modpack built before does not hold.
    Mod {
        said: String,
        warning: bool,
        replaced: bool,
    },
}

/// Which kind of Installation Source the player is using. Presentation state - the Core
/// receives a concrete [`InstallationSource`] either way and rules on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceChoice {
    /// The Upstream Cache: pick a Version, the installer downloads it.
    GitHub,
    /// Dev mode: a Local Repo, used as-is.
    OwnCheckout,
}

/// Where the Version list currently is.
enum VersionsState {
    NotAsked,
    /// The lookup thread's result lands here; `Err` is the sentence to show.
    Fetching(Receiver<Result<VersionCatalog, String>>),
    Ready(VersionCatalog),
    Failed(String),
}

/// What the player picked in the Version combo box.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PickedVersion {
    /// The default: whatever the newest Release turns out to be.
    NewestRelease,
    Release(String),
    /// One commit after the newest Release, from the unofficial list.
    Unofficial {
        label: String,
        commit: String,
    },
    /// Any branch, tag, or commit - the advanced escape hatch.
    Custom,
}

/// The unofficial-versions lookup - same life cycle as [`VersionsState`], but
/// started only when the toggle is on and the catalog has named the Releases to span.
enum UnofficialState {
    NotAsked,
    Fetching(Receiver<Result<Vec<civ5vp_core::UnofficialVersion>, String>>),
    Ready(Vec<civ5vp_core::UnofficialVersion>),
    Failed(String),
}

/// Starts the game by a direct plan, or through Steam without one; whether it could.
pub type StartGame = dyn Fn(Option<&civ5vp_core::DirectLaunch>) -> bool + Send + Sync;

/// Whether the player's game runs, given the folders it is in; any copy without them.
pub type IsRunning = dyn Fn(Option<&civ5vp_core::GameFolders>) -> bool + Send + Sync;

/// What Linux shows of the player's running game, given the folders it is in.
pub type ReadProcess =
    dyn Fn(Option<&civ5vp_core::GameFolders>) -> Option<civ5vp_core::GameProcess> + Send + Sync;

/// Whether Steam has refused the start it was asked for ([`crate::steam_log`]).
pub type SteamRefusal = Arc<dyn Fn() -> Option<crate::steam_log::Refusal> + Send + Sync>;

/// Ends the player's game in the folders given and the patch's server, one of the programs given.
pub type ForceClose =
    dyn Fn(&civ5vp_core::GameFolders, &[PathBuf]) -> usize + Send + Sync;

/// How Launch reaches the machine: whether the game is running, and starting it - directly
/// when the Core has a plan for that (ADR-0043), through Steam otherwise.
///
/// Wired only by the real binary ([`GameLauncher::real`]), as the update ping is: a test or a
/// preview that pressed Launch must never start the player's game.
#[derive(Clone)]
pub struct GameLauncher {
    /// Whether the player's game runs: the one in the folders given, not a copy run from
    /// elsewhere; any copy without folders.
    pub is_running: Arc<IsRunning>,
    /// Starts the game by the plan, or asks Steam to without one. Returns whether either could
    /// be made.
    pub start: Arc<StartGame>,
    /// Begins to watch for Steam refusing the start about to be asked for. What it returns says
    /// whether Steam has.
    pub watch_steam: Arc<dyn Fn() -> SteamRefusal + Send + Sync>,
    /// Whether the Steam client runs, and asking it to close: Proton Setup (ADR-0024).
    pub steam_running: Arc<dyn Fn() -> bool + Send + Sync>,
    pub close_steam: Arc<dyn Fn() -> bool + Send + Sync>,
    /// What Linux shows of the running game, once it has settled: whether the Proton setup took
    /// effect (ADR-0024). Blocks until then; `None` without a game to read.
    pub read_process: Arc<ReadProcess>,
    /// Ending the player's game, after the player has confirmed it, and the programs given, the
    /// 64-bit patch's server: how many processes were ended.
    pub force_close: Arc<ForceClose>,
}

impl GameLauncher {
    /// The process list and the desktop's `steam://` handler.
    pub fn real() -> Self {
        Self {
            is_running: Arc::new(crate::game_process::game_is_running),
            start: Arc::new(crate::reveal::start_game),
            watch_steam: Arc::new(|| {
                let log = crate::steam_log::SteamLog::from_now();
                Arc::new(move || log.refusal())
            }),
            steam_running: Arc::new(crate::game_process::steam_is_running),
            close_steam: Arc::new(crate::reveal::close_steam),
            read_process: Arc::new(crate::game_process::read_game_process),
            force_close: Arc::new(crate::game_process::force_close_game),
        }
    }

    /// Sees no game and starts none.
    pub fn inert() -> Self {
        Self {
            is_running: Arc::new(|_| false),
            start: Arc::new(|_| {
                crate::log_detail("launch: no game launcher wired in, nothing started");
                false
            }),
            watch_steam: Arc::new(|| Arc::new(|| None)),
            steam_running: Arc::new(|| false),
            close_steam: Arc::new(|| false),
            read_process: Arc::new(|_| None),
            force_close: Arc::new(|_, _| {
                crate::log_detail("force-close: no game launcher wired in, nothing ended");
                0
            }),
        }
    }
}

/// The whole installer UI.
pub struct InstallerApp {
    core: Arc<Core>,
    store: AppDataStore,
    source_folder: String,
    game_folder: String,
    documents_folder: String,
    /// The Core's answer about the two folders above: the three Deployment targets it works
    /// out from them, or the sentence explaining why there are none. Recomputed whenever a
    /// folder is edited. The shell holds the answer; it never reaches one.
    resolved: Result<GameFolders, String>,
    source_choice: SourceChoice,
    versions: VersionsState,
    picked_version: PickedVersion,
    /// The Version and source the page opened with: a release newer than what is installed is
    /// news only while the player has changed neither - see [`Self::main_button`].
    opened_with: (PickedVersion, SourceChoice),
    /// The Release the settings named while the player followed "Latest release": the pick
    /// stands on that tag until the list of Releases says which is newest, and is then made
    /// "Latest release" again, whichever Release that has become. `None` once the player picks
    /// a Version by name, or adopts a shared modpack, which names one.
    following_newest: Option<String>,
    /// Whether the picker also lists the individual changes around the newest Releases.
    /// Off by default - official Releases are the offer; this is the opt-in.
    show_unofficial: bool,
    unofficial: UnofficialState,
    custom_ref: String,
    flavor: Flavor,
    forty_three_civs: FortyThreeCivs,
    /// Whether the player asked for the game's Lua engine to be replaced with LuaJIT.
    /// Off unless it was turned on: this is the only choice that overwrites a file the game
    /// owns, so a player has to reach for it rather than inherit it. Public so the choice can
    /// be set without a click - the tests prefer clicking, but nothing here needs hiding.
    pub luajit: bool,
    pub silent_menu: bool,
    build_configuration: BuildConfiguration,
    /// Whether the player asked for the DLL to be compiled even where a Release ships a
    /// ready-made one. Off by default: the shipped DLL is the same file, minutes sooner, and
    /// without the Toolchain Bootstrap's download.
    compile_dll: bool,
    install_mode: InstallMode,
    /// The 64-bit patch, or Vox Populi's own 32-bit DLL (ADR-0022).
    patch64: Patch64Choice,
    /// The player's own MODS-folder mods as the Core read them. Re-read on a timer - that
    /// means reading every modinfo and walking every mod, not a per-frame job.
    extra_mods_scan: civ5vp_core::ExtraModScan,
    /// Packs in the game's DLC folder that are not the installer's and bring a game DLL: the
    /// game loads them under whatever is installed here, and the card says so.
    other_packs: Vec<String>,
    /// The mods the Mods menu has ticked while a modpack that holds them is in the game, by
    /// name: through Mods they load twice. Looked at when the page opens, when the game closes,
    /// after Play, after a run and after the cache is cleared; Play unticks them.
    ticked_beside_pack: Vec<String>,
    /// The mods ticked in the Mods menu beside a modpack that does not hold them, by name: Play
    /// leaves them ticked, and they load only through 'Mods', which the page says. Looked at
    /// when `ticked_beside_pack` is.
    ticked_outside_pack: Vec<String>,
    /// The ones a Modpack could bake in and the ones it cannot, as the Core rules for the
    /// current selection, and which of the first are ticked. Asked again whenever the list is
    /// drawn: which mods can be baked in depends on the Flavor and on the other ticks, and
    /// asking is cheap once the scan is in hand.
    extra_mods: civ5vp_core::ExtraModOffer,
    /// The mods that change the game's DLL and cannot in what is selected, in either way to play.
    dll_mod_refusals: Vec<civ5vp_core::RefusedMod>,
    /// The mods last logged as breaking what is installed.
    breaking_logged: Vec<civ5vp_core::ModNote>,
    extra_mods_picked: Vec<String>,
    /// Whether the scan above is stated rather than read - a preview's, whose MODS path is
    /// illustrative - so the timer must not replace it with the empty listing of a folder that
    /// does not exist.
    extra_mods_stated: bool,
    activity: Vec<String>,
    /// The Details under the bar, unfolded: the lines of `activity`. Folded until asked for
    /// (owner, 2026-12-01).
    details_open: bool,
    /// What Clear stored data did, said in the Storage section.
    store_note: Option<String>,
    status: Status,
    running: Option<RunningInstall>,
    /// What the clock beside "Installing…" reads in a preview, which has no run to time.
    preview_elapsed: Option<Duration>,
    /// Whether the theme has been installed on the context yet. Fonts and style are set once
    /// per context, not per frame - rebuilding the font atlas is not free.
    skinned: bool,
    /// The game's own pictures the skin is drawn with, and which game they were read from.
    art: ArtState,
    /// The App Data Store's measured size, when the storage panel is open. `None` between
    /// looks - measuring a multi-gigabyte store is not a per-frame job.
    store_size: Option<u64>,
    /// The Core's up-front cost warning, drawn near Install while the first build would
    /// still bootstrap the toolchain. Refreshed when a Deployment finishes - that is the
    /// moment it can stop being true.
    first_run_note: Option<String>,
    /// The same for the 64-bit DLL's build tools, which mods that change the DLL need.
    patch64_first_run_note: Option<String>,
    /// The launch-time update ping's channel and answer. Wired only by the
    /// real binary - the shell tests and previews never open a socket.
    /// The installer's own releases (ADR-0030): asked whether there is a later version, and
    /// for it when the player presses Update. `None` in previews and tests, which ask
    /// nothing of anyone.
    self_update: Option<Arc<dyn crate::update::SelfUpdate>>,
    /// What the last asking found. `None` until the first answer.
    installer_latest: Option<crate::update::Latest>,
    installer_asking: Background<crate::update::Latest>,
    /// Where the mods catalogue is fetched from (ADR-0036): the repository, in the real
    /// binary; nothing elsewhere, so no test reaches the network.
    catalogue_feed: Option<CatalogueFeed>,
    catalogue_fetching: Background<Result<String, String>>,
    /// How often it is asked.
    installer_asked_every: Duration,
    /// The version an update put in this program's place: running still is the one before,
    /// until Restart.
    installer_updated: Option<String>,
    /// Where this machine keeps Steam, kept from the launch so a `Browse` click can ask the
    /// Core the same question detection asked.
    locations: SearchLocations,
    /// The file browser, while one is open. Presentation state: which window is up.
    browsing: Option<Browsing>,
    /// Open the "What to install" list on the next frame: a preview's way of showing it open,
    /// since which popup is open lives in egui's memory rather than here.
    open_flavor_list: bool,
    /// Scroll the result into view on the next frame: a Check is started from the top of the
    /// page, and its report lands below the fold.
    reveal_result: bool,
    /// The Version label the Build Fingerprint sidecar says is installed, and the Install Mode
    /// it was read for. Cached rather than read per frame - it is a file on disk, and the
    /// answer only moves when the folders, the mode, or an install does.
    installed_version: Option<String>,
    installed_version_for: Option<InstallMode>,
    /// When the MODS folder was last listed. The player adds and removes mods in a file
    /// manager, so the list has to be re-read rather than remembered.
    extra_mods_listed: Option<Instant>,
    /// Which ref the Dev-mode checkout is on, the folder it was read for, and when it was last
    /// looked at. Polled rather than cached outright: the developer switches branch in their
    /// own git, which this has no way of being told about.
    checkout_ref: Option<CheckoutRef>,
    checkout_ref_for: String,
    checkout_ref_read: Option<Instant>,
    /// The mods a Launch can tick (ticket 25), as the Core read them from the MODS folder
    /// and the deployed Modpack, and when. Re-read on a timer, like the extra mods.
    launch_list: civ5vp_core::LaunchList,
    launch_listed: Option<Instant>,
    /// The list's skipped `.modinfo` files already in the log, so the timer adds each once.
    skipped_logged: Vec<String>,
    /// Whether the list above is stated rather than read: a preview's.
    launch_stated: bool,
    /// The Launch Picks, by mod ID. `None` until the player has had any.
    launch_picks: Option<Vec<String>>,
    /// The first-run notice, the build tools' question, and "About and licences".
    notices: about::Notices,
    /// The Menu Entry (ADR-0026); `None` where there is no menu to add to, and in a test or
    /// a picture, which never touch the machine's menu.
    menu: Option<menu::MenuEntry>,
    /// Whether the game was running when last looked, and when that was.
    game_running: bool,
    /// When Play last started the game, until the game is seen running: from the click, not
    /// from when the game's process shows, Play is off and the rays' tracery drawn.
    launch_started: Option<Instant>,
    /// Asked while that start is waited for: whether Steam refused it.
    steam_refusal: Option<SteamRefusal>,
    /// What Play started the game with, said on the main button's rules while the game starts
    /// and runs: how many mods it ticked, whether a modpack is in, and whether mods outside
    /// that modpack are ticked in the Mods menu. `None` for a game started some other way.
    launched_with: Option<(usize, bool, bool)>,
    game_checked: Option<Instant>,
    /// The timers' work, off the thread that draws: whether the game runs, the Launch list,
    /// the extra mods and other packs, and the note of the game's cache.
    game_probe: Background<bool>,
    launch_listing: Background<civ5vp_core::LaunchList>,
    extra_mods_listing: Background<(Vec<String>, civ5vp_core::ExtraModScan)>,
    cache_noting: Background<civ5vp_core::CacheStarts>,
    /// The mods the installer offers to download, each as it stands in the MODS folder
    /// (ADR-0028): read again whenever the Launch list is.
    catalogue: Vec<civ5vp_core::CatalogueEntry>,
    /// "Mods to download", unfolded.
    catalogue_open: bool,
    /// The kinds of mod folded away under it, as the player left them: remembered.
    folded_mod_kinds: Vec<String>,
    /// The player's Mod Groups, remembered (`Settings::mod_groups`).
    mod_groups: Vec<civ5vp_core::ModGroup>,
    /// What is typed in the name field beside "Save the ticked mods as a group".
    mod_group_name: String,
    /// The group whose deletion is asked under it.
    mod_group_deleting: Option<String>,
    /// The group last ticked, and its mods that could not be ticked, each with why.
    mod_group_refused: Option<(String, Vec<(String, String)>)>,
    /// A group was saved, replaced or deleted: to remember.
    mod_groups_changed: bool,
    /// Play starts the game's EXE itself, not through Steam: remembered, off until the player
    /// turns it on (`Settings::start_directly`).
    start_directly: bool,
    /// What is typed in its search box: while there is something, the mods it finds are listed
    /// instead of every kind.
    catalogue_query: String,
    /// "Report a bug", unfolded (ADR-0037).
    report_open: bool,
    /// "Multiplayer", unfolded (ADR-0038).
    together_open: bool,
    /// The installed modpack's code, worked out off the drawing thread when the page opens and
    /// after every run - a pack is hundreds of megabytes.
    pack_code: Option<civ5vp_core::ModpackCode>,
    pack_coding: Background<Option<civ5vp_core::ModpackCode>>,
    pack_code_due: bool,
    /// The code of a shared modpack opened here, to hold the pack built from it against; and
    /// whether a run has finished since it was opened.
    shared_expected: Option<(civ5vp_core::ModpackCode, bool)>,
    /// The DLC this game does not share with the shared modpack's: with any, the codes cannot
    /// match, and no build changes that.
    shared_dlc: Option<civ5vp_core::DlcDifference>,
    /// The languages of the shared modpack's game and of this one, when they differ: said
    /// beside the codes, which leave the game's text out.
    shared_language: Option<(String, String)>,
    /// The map packs this game does not share with the shared modpack's: the codes match all
    /// the same (ADR-0045), only a map from one of them cannot be played together.
    shared_map_packs: Option<civ5vp_core::DlcDifference>,
    /// A shared modpack being packed or opened, off the thread that draws.
    sharing: Background<Result<PathBuf, String>>,
    share_result: Option<Result<PathBuf, String>>,
    opening_shared: Background<Result<civ5vp_core::SharedModpack, String>>,
    /// What opening a shared modpack came to, and whether it failed.
    shared_note: Option<(String, bool)>,
    /// A report being packed, off the thread that draws: where it is, and what it came to.
    report_making: Background<Result<(PathBuf, civ5vp_core::PackedReport), String>>,
    /// The last report made, or why not.
    report_result: Option<Result<(PathBuf, civ5vp_core::PackedReport), String>>,
    /// Whether the game logs as Vox Populi asks for a report; `None` without its config.ini.
    /// Read when the game is first looked for and again when it closes, not every frame.
    bug_logging: Option<bool>,
    /// Why the logging could not be switched, said under the switch.
    bug_logging_note: Option<String>,
    /// A recent crash of the game the player has not been told of: said under the card.
    new_crash: Option<civ5vp_core::Crash>,
    /// Whether the author of each mod the installer downloaded has another version, by key,
    /// as far as the place it is kept says without a download: asked off the thread that
    /// draws, at the start and now and then.
    mod_updates: BTreeMap<String, civ5vp_core::CatalogueUpdate>,
    mod_updates_asking: Background<Vec<(String, civ5vp_core::CatalogueUpdate)>>,
    /// How often that is asked.
    mod_updates_every: Duration,
    /// The parts of the player's mods (ADR-0029), by mod ID, each with the mod it was read
    /// of: worked out off the thread that draws, and again when the mod has changed.
    mod_parts: BTreeMap<String, (PartsOf, civ5vp_core::ModParts)>,
    mod_parts_reading: Background<Vec<(String, PartsOf, civ5vp_core::ModParts)>>,
    /// A part being left out or put back.
    mod_part_setting: Background<PartSet>,
    /// The window was asked to close while something wrote: it closes once that is done.
    closing: bool,
    /// The mods whose parts are unfolded, by ID.
    mod_parts_open: BTreeSet<String>,
    /// A mod the player asked to remove (ADR-0031), by ID: what the removal would take, or why
    /// it cannot, shown under its row until the player answers.
    mod_removal: Option<(String, Result<civ5vp_core::ModToRemove, String>)>,
    /// What moves a folder to the system's trash. Only the real binary passes the real one;
    /// previews and tests have their own, and never reach the player's trash.
    trash: crate::trash::Trash,
    /// What the last change of a part carried with it, or why it was refused: the mod's ID,
    /// the line, and whether it is a failure.
    mod_parts_note: Option<(String, String, bool)>,
    /// Where the page is drawn, from its first frame on: what a thread wakes when it is done.
    drawn_on: Option<egui::Context>,
    /// How many starts of the game its cache can be compared over, and when that was last
    /// looked at: at start, when the game closes, and while the developers' section is open.
    cache_starts: Option<(Instant, civ5vp_core::CacheStarts)>,
    /// What "Compare the game's cache" last found, until the game starts again.
    cache_comparison: Option<civ5vp_core::CacheComparison>,
    /// The game's Mods menu is to be read for the player's changes: at start, and each time
    /// the game closes.
    game_changes_due: bool,
    /// What the last Launch said: the sentence, and whether it went wrong.
    launch_note: Option<(String, bool)>,
    /// What was said under Play when the ticked mods could not be put in the order the game
    /// loads them, until a later try puts them in order and takes it away.
    order_note: Option<String>,
    /// Force-close was pressed and its warning is open, waiting for the second click.
    force_close_asked: bool,
    /// When the game was force-closed, until it is seen closed.
    force_closing: Option<Instant>,
    /// What clearing the game's cache by hand came to: the sentence, and whether it failed.
    cache_note: Option<(String, bool)>,
    /// The last install was cancelled: said under the main button until the next run.
    cancelled: bool,
    launcher: GameLauncher,
    /// Which folded sections are open. Presentation state, kept here so a preview or a test
    /// can open them, and a developer finds theirs open.
    more_open: bool,
    developer_open: bool,
    /// Storage, inside More options, unfolded.
    storage_open: bool,
    /// The 64-bit patch's releases (ADR-0022), looked up once.
    patch64_releases: Patch64Releases,
    /// The installed patch's options, read when their fold opens.
    patch64_options: Patch64Options,
    patch64_options_open: bool,
    /// The keys of the patch's main switches whose parts are open under them (owner,
    /// 2026-12-11: a main switch ticked with every part off did nothing, and the parts were a
    /// scroll away).
    patch64_parts_open: BTreeSet<String>,
    /// The page is to scroll to the 64-bit options at the next frame: they were just opened for
    /// the player to look through before the patch goes in.
    patch64_options_scroll: bool,
    /// Proton Setup (ADR-0024), on Linux.
    proton: proton::ProtonState,
    /// How the installed patch stands, and when that was read.
    patch64_status: Option<(civ5vp_core::Patch64Status, Instant)>,
    /// The release of the patch that is in the game, as last read with the status above: the
    /// options' section asks at every frame.
    patch64_installed: Option<(Option<civ5vp_core::Patch64Release>, Instant)>,
    /// A preview's installed patch release, as its paths are illustrative.
    patch64_installed_stated: Option<civ5vp_core::Patch64Release>,
    /// The Core's word on what is installed, the configuration it was asked for, and when.
    deployment: Option<(InstallConfiguration, civ5vp_core::DeploymentState, Instant)>,
    /// A preview's stated answer instead: its paths are illustrative.
    deployment_stated: Option<civ5vp_core::DeploymentState>,
    /// What is installed now, as the Core last said, and when: listed under "Play what is
    /// installed".
    installed_now: Option<(Option<InstallConfiguration>, Instant)>,
}

/// The game's pictures for the skin (`game_art`): which game they were last read from, and
/// the read still under way, if one is.
struct ArtState {
    /// Whether to read any. A launch does; a preview never, as its folders are illustrative -
    /// `--screenshot --game-art` hands the skin its art itself.
    wanted: bool,
    read_for: Option<PathBuf>,
    loading: Option<Receiver<(PathBuf, crate::game_art::GameArt)>>,
}

impl Default for ArtState {
    fn default() -> Self {
        Self {
            wanted: true,
            read_for: None,
            loading: None,
        }
    }
}

/// The first `max` characters of a commit summary, with an ellipsis when it was cut -
/// dropdown rows are narrow and commit messages are not.
fn truncated(summary: &str, max: usize) -> String {
    let mut taken: String = summary.chars().take(max).collect();
    if summary.chars().count() > max {
        taken.push('…');
    }
    taken
}

/// How many Releases back the unofficial-versions list reaches.
///
/// Two: the changes since the newest Release, and the changes that *became* it. One was not
/// enough - right after a Release the list is empty, and the changes a player most wants to
/// look up are the ones that release just shipped. Each one costs a small round trip, which
/// is what keeps this from being "all of them".
const SPANNED_RELEASES: usize = 2;

/// The Flavor choices, as the player reads them.
///
/// The Vox Populi ones are listed whole, not as two-plus-a-checkbox, and that is the point: EUI is
/// legal only with Vox Populi, and listing the legal combinations means the shell cannot offer the
/// illegal one without a rule of its own to enforce. [`Flavor`] makes the same guarantee at the
/// type level; this is that guarantee drawn. The last one is legal only as a modpack, which the
/// Core rules on and the panel draws (see [`Flavor::is_legal_with`]). What Vox Populi is, as its
/// repository's README says it (Vox-Populi, then Community-Patch-DLL, "What is Vox Populi",
/// 2026-11-25): the tips of the choice of what to install quote it, not paraphrase it (owner,
/// 2026-12-03: "the way it is phrased officially").
macro_rules! vox_populi_says {
    () => {
        "expands and changes the core mechanics of the game, offering an entirely new \
         Civilization V experience that feels and plays like an evolution of the series."
    };
}

/// What the Community Patch is, from the same README; alone, it adds "but minimal gameplay
/// changes", which beside Vox Populi would mislead.
macro_rules! community_patch_says {
    () => {
        "the base mod - bugfixes (also for multiplayer), performance improvements and many AI \
         enhancements"
    };
}

fn flavor_choices() -> [deco::EmblemChoice<Flavor>; 4] {
    // The emblems are the selection's letters the way players abbreviate it, as the header's
    // tile has them, with EUI under VP where it comes too. The default first, then less and less
    // of Vox Populi (owner, 2026-12-02).
    [
        deco::EmblemChoice {
            value: Flavor::VoxPopuli { eui: Eui::Enabled },
            emblem: &["VP", "EUI"],
            // The letters are on the ring: the words spell them out (owner, 2026-12-03).
            label: "Community Patch + Vox Populi + Enhanced User Interface",
            note: None,
            tip: Some(concat!("Vox Populi: ", vox_populi_says!(), "\n", "Community Patch: ",
                community_patch_says!(), ".\n", "EUI: Enhanced User Interface.")),
        },
        deco::EmblemChoice {
            value: Flavor::VoxPopuli { eui: Eui::Disabled },
            emblem: &["VP"],
            label: "Community Patch + Vox Populi",
            note: None,
            tip: Some(concat!("Vox Populi: ", vox_populi_says!(), "\n", "Community Patch: ",
                community_patch_says!(), ".")),
        },
        deco::EmblemChoice {
            value: Flavor::CommunityPatch,
            emblem: &["CP"],
            label: "Community Patch only",
            note: None,
            tip: Some(concat!("Community Patch: ", community_patch_says!(), ", but minimal \
                gameplay changes. It can be used standalone and is the basis for many other mods.")),
        },
        deco::EmblemChoice {
            value: Flavor::OwnModsOnly,
            emblem: &["MOD"],
            label: "Neither - only other mods, as a modpack",
            note: None,
            tip: Some("This installs neither the Community Patch nor Vox Populi. Other mods are \
                built into one package the game loads by itself."),
        },
    ]
}

/// The letters on the header's hex tile: what the selection installs, the way players
/// abbreviate it. The Community Patch on its own is "CP" (the owner, 2026-12-03: no longer
/// "CBP", the Community Balance Patch it was before Vox Populi was split out of it); a pack
/// without either is a pack of mods.
fn emblem(flavor: &Flavor) -> &'static str {
    match flavor {
        Flavor::VoxPopuli { .. } => "VP",
        Flavor::CommunityPatch => "CP",
        Flavor::OwnModsOnly => "MOD",
    }
}

impl InstallerApp {
    /// A launch: the Core reconciles what was remembered in the App Data Store with what it
    /// can detect, and the shell renders the answer.
    pub fn launch(core: Arc<Core>, store: AppDataStore, locations: &SearchLocations) -> Self {
        let startup = start_up(&store, locations);
        for line in &startup.log {
            crate::log_detail(line);
        }

        // The remembered Installation Source, translated into picker state. A new player
        // starts on the GitHub path with the newest Release - the spec's default.
        let mut source_choice = SourceChoice::GitHub;
        let mut source_folder = String::new();
        let mut picked_version = PickedVersion::NewestRelease;
        let mut custom_ref = String::new();
        // A checkout named once is pre-filled forever, even while GitHub is the active
        // source - the field is only drawn in Dev mode, but it must not come back empty.
        if let Some(path) = &startup.dev_checkout {
            source_folder = display_path(path);
        }
        let mut show_unofficial = false;
        match startup.configuration.as_ref().map(|c| &c.source) {
            Some(InstallationSource::LocalRepo { path }) if !path.as_os_str().is_empty() => {
                source_choice = SourceChoice::OwnCheckout;
                source_folder = display_path(path);
            }
            Some(InstallationSource::UpstreamCache { version }) => match version {
                Version::Release(tag) => picked_version = PickedVersion::Release(tag.clone()),
                // The Latest Development Version is not a Version this picker offers, so
                // a configuration remembered before it stopped being one opens on the
                // default instead of on a choice that has no row to select. The newest
                // Unofficial Build is that same commit under a name that says what it is.
                Version::LatestDevelopmentVersion => {
                    picked_version = PickedVersion::NewestRelease;
                }
                Version::ArbitraryRef(reference) => {
                    picked_version = PickedVersion::Custom;
                    custom_ref = reference.clone();
                }
                Version::UnofficialBuild { label, commit } => {
                    picked_version = PickedVersion::Unofficial {
                        label: label.clone(),
                        commit: commit.clone(),
                    };
                    // A remembered unofficial pick means the player uses the toggle.
                    show_unofficial = true;
                }
            },
            _ => {}
        }
        let (
            flavor,
            forty_three_civs,
            luajit,
            silent_menu,
            build_configuration,
            compile_dll,
            install_mode,
            extra_mods_picked,
            patch64,
        ) = match &startup.configuration {
            Some(configuration) => (
                configuration.flavor.clone(),
                configuration.forty_three_civs,
                configuration.luajit == LuaJitEngine::LuaJit,
                configuration.menu_theme == MenuTheme::Silent,
                configuration.build_configuration,
                configuration.dll_source == DllSource::AlwaysCompile,
                configuration.install_mode,
                configuration.extra_mods.clone(),
                configuration.patch64.clone(),
            ),
            None => (
                Flavor::suggested(),
                FortyThreeCivs::Disabled,
                // LuaJIT on for a first run (owner, 2026-12-11). A player who has installed
                // before keeps what their settings say: an update of the installer never
                // replaces a file of the game they did not choose to.
                true,
                false,
                BuildConfiguration::Release,
                false,
                InstallMode::Mods,
                Vec::new(),
                Patch64Choice::default(),
            ),
        };
        let game_folder = startup
            .game_installation
            .as_deref()
            .map_or_else(String::new, display_path);
        let documents_folder = startup
            .documents_folder
            .as_deref()
            .map_or_else(String::new, display_path);

        // Start-up may have something more specific to say than a field-by-field rejection -
        // that the game is the native Aspyr port, say. Which of the two a player sees is the
        // Core's judgement, made by `Startup::explanation`, not the shell's.
        let resolved = resolve(&game_folder, &documents_folder)
            .map_err(|rejected| startup.explanation(&rejected));

        let first_run_note = core.first_run_expectation();
        let patch64_first_run_note = core.patch64_first_run_expectation();
        // A player who never launched from here starts from what the game itself has ticked,
        // or from what a modpack in the game holds.
        let launch_picks = startup.launch_picks.clone().or_else(|| {
            resolved
                .as_ref()
                .ok()
                .and_then(|folders| core.first_picks(folders))
        });
        // A Release remembered while the player followed "Latest release" is not a Release
        // picked by name: the page opens as following the newest, which is what makes a newer
        // Release news (`main_button`).
        let following_newest = match &picked_version {
            PickedVersion::Release(tag)
                if startup.follows_newest_release && source_choice == SourceChoice::GitHub =>
            {
                Some(tag.clone())
            }
            _ => None,
        };
        let opened_with = if following_newest.is_some() {
            (PickedVersion::NewestRelease, SourceChoice::GitHub)
        } else {
            (picked_version.clone(), source_choice)
        };
        let mut app = Self {
            core,
            store,
            opened_with,
            following_newest,
            source_choice,
            versions: VersionsState::NotAsked,
            picked_version,
            show_unofficial,
            unofficial: UnofficialState::NotAsked,
            custom_ref,
            source_folder,
            game_folder,
            documents_folder,
            resolved,
            flavor,
            forty_three_civs,
            luajit,
            silent_menu,
            build_configuration,
            compile_dll,
            install_mode,
            patch64,
            extra_mods_scan: civ5vp_core::ExtraModScan::default(),
            other_packs: Vec::new(),
            ticked_beside_pack: Vec::new(),
            ticked_outside_pack: Vec::new(),
            extra_mods: civ5vp_core::ExtraModOffer::default(),
            dll_mod_refusals: Vec::new(),
            breaking_logged: Vec::new(),
            extra_mods_picked,
            extra_mods_stated: false,
            activity: Vec::new(),
            details_open: false,
            store_note: None,
            status: Status::Ready,
            running: None,
            preview_elapsed: None,
            skinned: false,
            art: ArtState::default(),
            store_size: None,
            first_run_note,
            patch64_first_run_note,
            installed_version: None,
            installed_version_for: None,
            extra_mods_listed: None,
            checkout_ref: None,
            checkout_ref_for: String::new(),
            checkout_ref_read: None,
            self_update: None,
            installer_latest: None,
            installer_asking: Background::default(),
            catalogue_feed: None,
            catalogue_fetching: Background::default(),
            installer_asked_every: INSTALLER_ASKED_EVERY,
            installer_updated: None,
            locations: locations.clone(),
            browsing: None,
            open_flavor_list: false,
            reveal_result: false,
            launch_list: civ5vp_core::LaunchList::default(),
            skipped_logged: Vec::new(),
            launch_listed: None,
            launch_stated: false,
            launch_picks,
            notices: about::Notices::remembered(&startup),
            menu: None,
            game_running: false,
            launch_started: None,
            steam_refusal: None,
            launched_with: None,
            game_checked: None,
            game_probe: Background::default(),
            launch_listing: Background::default(),
            extra_mods_listing: Background::default(),
            cache_noting: Background::default(),
            catalogue: Vec::new(),
            catalogue_open: false,
            folded_mod_kinds: startup.folded_mod_kinds.clone(),
            mod_groups: startup.mod_groups.clone(),
            mod_group_name: String::new(),
            mod_group_deleting: None,
            mod_group_refused: None,
            mod_groups_changed: false,
            start_directly: startup.start_directly,
            catalogue_query: String::new(),
            report_open: false,
            together_open: false,
            pack_code: None,
            pack_coding: Background::default(),
            pack_code_due: true,
            shared_expected: None,
            shared_dlc: None,
            shared_language: None,
            shared_map_packs: None,
            sharing: Background::default(),
            share_result: None,
            opening_shared: Background::default(),
            shared_note: None,
            report_making: Background::default(),
            report_result: None,
            bug_logging: None,
            bug_logging_note: None,
            new_crash: None,
            mod_updates: BTreeMap::new(),
            mod_updates_asking: Background::default(),
            mod_updates_every: MOD_UPDATES_EVERY,
            mod_parts: BTreeMap::new(),
            mod_parts_reading: Background::default(),
            mod_part_setting: Background::default(),
            closing: false,
            mod_parts_open: BTreeSet::new(),
            mod_removal: None,
            trash: Arc::new(|_: &std::path::Path| {
                Err("there is no trash here to move it to".to_owned())
            }),
            mod_parts_note: None,
            drawn_on: None,
            cache_starts: None,
            cache_comparison: None,
            game_changes_due: true,
            launch_note: None,
            order_note: None,
            force_close_asked: false,
            force_closing: None,
            cache_note: None,
            cancelled: false,
            launcher: GameLauncher::inert(),
            more_open: false,
            developer_open: false,
            storage_open: false,
            patch64_releases: Patch64Releases::NotAsked,
            patch64_options: Patch64Options::NotAsked,
            patch64_options_open: false,
            patch64_parts_open: BTreeSet::new(),
            patch64_options_scroll: false,
            proton: proton::ProtonState::default(),
            patch64_status: None,
            patch64_installed: None,
            patch64_installed_stated: None,
            deployment: None,
            installed_now: None,
            deployment_stated: None,
        };
        app.developer_open = app.dev_mode();
        // Detected folders are worth remembering too: the next launch then starts from them
        // without searching.
        if app.resolved.is_ok() {
            app.remember();
        }
        app.refresh_extra_mods();
        app.refresh_launch_list();
        app
    }

    /// An app frozen in one screen, for `--screenshot` and for snapshot baselines. Nothing is
    /// installed from a preview and nothing is remembered - it only ever gets rendered.
    pub fn preview(screen: Screen) -> Self {
        let store = AppDataStore::at(PathBuf::from("/preview/app-data"));
        let core = Arc::new(placeholder::core(store.root().to_path_buf()));
        let game = "/home/player/…/Sid Meier's Civilization V";
        let documents = "/home/player/…/Sid Meier's Civilization 5";
        let mut app = Self {
            core,
            store,
            opened_with: (PickedVersion::NewestRelease, SourceChoice::GitHub),
            following_newest: None,
            source_choice: SourceChoice::GitHub,
            // A pre-loaded catalog: previews are pictures, they never open a socket.
            versions: VersionsState::Ready(placeholder::fixture_version_catalog()),
            picked_version: PickedVersion::NewestRelease,
            show_unofficial: false,
            unofficial: UnofficialState::NotAsked,
            custom_ref: String::new(),
            source_folder: "/home/player/src/Vox-Populi".to_owned(),
            game_folder: game.to_owned(),
            documents_folder: documents.to_owned(),
            // The illustrative paths above are not on this machine, so the Core would reject
            // them. A preview states what it wants drawn rather than asking: it is a picture,
            // not a session.
            resolved: Ok(GameFolders {
                mods: PathBuf::from(format!("{documents}/MODS")),
                dlc: PathBuf::from(format!("{game}/Assets/DLC")),
                text: PathBuf::from(format!("{documents}/Text")),
                game_root: PathBuf::from(game),
            }),
            flavor: Flavor::suggested(),
            forty_three_civs: FortyThreeCivs::Disabled,
            // A picture of a first run, and a first run has LuaJIT ticked (owner, 2026-12-11).
            luajit: true,
            silent_menu: false,
            build_configuration: BuildConfiguration::Release,
            // A picture of the ordinary case: a Release install takes the DLL it ships.
            compile_dll: false,
            install_mode: InstallMode::Mods,
            patch64: Patch64Choice::default(),
            extra_mods_scan: civ5vp_core::ExtraModScan::default(),
            other_packs: Vec::new(),
            ticked_beside_pack: Vec::new(),
            ticked_outside_pack: Vec::new(),
            extra_mods: civ5vp_core::ExtraModOffer::default(),
            dll_mod_refusals: Vec::new(),
            breaking_logged: Vec::new(),
            extra_mods_picked: Vec::new(),
            extra_mods_stated: false,
            activity: Vec::new(),
            details_open: false,
            store_note: None,
            status: Status::Ready,
            running: None,
            preview_elapsed: None,
            skinned: false,
            art: ArtState {
                wanted: false,
                ..ArtState::default()
            },
            store_size: None,
            first_run_note: None,
            patch64_first_run_note: None,
            installed_version: None,
            installed_version_for: None,
            extra_mods_listed: None,
            checkout_ref: None,
            checkout_ref_for: String::new(),
            checkout_ref_read: None,
            self_update: None,
            installer_latest: None,
            installer_asking: Background::default(),
            catalogue_feed: None,
            catalogue_fetching: Background::default(),
            installer_asked_every: INSTALLER_ASKED_EVERY,
            installer_updated: None,
            // A preview never detects anything: the paths above are stated, not found.
            locations: SearchLocations::default(),
            browsing: None,
            open_flavor_list: false,
            reveal_result: false,
            // The Play panel's list is stated like the extra mods are: the MODS path above is
            // illustrative. Vox Populi ticked, as after an install.
            launch_list: placeholder::preview_launch_list(),
            skipped_logged: Vec::new(),
            launch_listed: None,
            launch_stated: true,
            launch_picks: Some(
                placeholder::PREVIEW_LAUNCH_PICKS
                    .iter()
                    .map(|id| (*id).to_owned())
                    .collect(),
            ),
            // A picture is of the page, not of its first run.
            notices: about::Notices::settled(),
            menu: None,
            // A picture never looks at the machine's processes.
            game_running: false,
            launch_started: None,
            steam_refusal: None,
            launched_with: None,
            game_checked: Some(Instant::now()),
            game_probe: Background::default(),
            launch_listing: Background::default(),
            extra_mods_listing: Background::default(),
            cache_noting: Background::default(),
            catalogue: Vec::new(),
            catalogue_open: false,
            folded_mod_kinds: Vec::new(),
            mod_groups: Vec::new(),
            mod_group_name: String::new(),
            mod_group_deleting: None,
            mod_group_refused: None,
            mod_groups_changed: false,
            start_directly: false,
            catalogue_query: String::new(),
            report_open: false,
            together_open: false,
            pack_code: None,
            pack_coding: Background::default(),
            pack_code_due: true,
            shared_expected: None,
            shared_dlc: None,
            shared_language: None,
            shared_map_packs: None,
            sharing: Background::default(),
            share_result: None,
            opening_shared: Background::default(),
            shared_note: None,
            report_making: Background::default(),
            report_result: None,
            bug_logging: None,
            bug_logging_note: None,
            new_crash: None,
            mod_updates: BTreeMap::new(),
            mod_updates_asking: Background::default(),
            mod_updates_every: MOD_UPDATES_EVERY,
            mod_parts: BTreeMap::new(),
            mod_parts_reading: Background::default(),
            mod_part_setting: Background::default(),
            closing: false,
            mod_parts_open: BTreeSet::new(),
            mod_removal: None,
            trash: Arc::new(|_: &std::path::Path| {
                Err("there is no trash here to move it to".to_owned())
            }),
            mod_parts_note: None,
            drawn_on: None,
            cache_starts: None,
            cache_comparison: None,
            game_changes_due: false,
            launch_note: None,
            order_note: None,
            force_close_asked: false,
            force_closing: None,
            cache_note: None,
            cancelled: false,
            launcher: GameLauncher::inert(),
            more_open: false,
            developer_open: false,
            storage_open: false,
            // Pre-loaded, as the Version catalog is: a picture never opens a socket.
            patch64_releases: Patch64Releases::Ready(placeholder::fixture_patch64_catalog()),
            patch64_options: Patch64Options::NotAsked,
            patch64_options_open: false,
            patch64_parts_open: BTreeSet::new(),
            patch64_options_scroll: false,
            proton: proton::ProtonState::default(),
            patch64_status: Some((
                civ5vp_core::Patch64Status::NotInstalled,
                Instant::now() + Duration::from_secs(3600),
            )),
            patch64_installed: None,
            patch64_installed_stated: None,
            deployment: None,
            installed_now: None,
            deployment_stated: Some(civ5vp_core::DeploymentState::NotInstalled),
        };
        match screen {
            Screen::Ready => {}
            Screen::CommunityPatchOnly => app.flavor = Flavor::CommunityPatch,
            Screen::ChoosingFlavor => app.open_flavor_list = true,
            Screen::OwnModsModpack => {
                app.flavor = Flavor::OwnModsOnly;
                app.install_mode = InstallMode::Modpack;
                // The overlay is tickable only because the panel rework beside it is ticked;
                // the map hook has nothing in the selection to plug into; and the rebalance's
                // game DLL leaves no room for the overhaul's.
                let (scan, list) = placeholder::preview_extra_mods();
                app.extra_mods_scan = scan;
                app.extra_mods_stated = true;
                app.launch_list = list;
                app.launch_picks = Some(vec![
                    "preview-overlay".to_owned(),
                    "preview-panel".to_owned(),
                    "preview-rebalance".to_owned(),
                ]);
            }
            // The native Aspyr port: the refusal a player is most likely to meet and least
            // likely to work out unaided. The wording is the Core's, quoted.
            Screen::FoldersNeeded => {
                app.documents_folder = String::new();
                app.resolved = Err(format!(
                    "{game} is the native Linux version of Civilization V from Aspyr. Vox \
                     Populi needs the Windows version running under Proton and cannot be \
                     installed into the native port. In Steam, open the game's properties, set \
                     a Proton compatibility tool, run the game once, then try again."
                ));
            }
            Screen::Installing => {
                app.status = Status::Installing;
                // Illustrative sample lines, not asserted against the Core's wording - a
                // preview never runs an install.
                app.activity = vec![
                    "Fetching sources: Getting the mod files ready.".to_owned(),
                    "Fetching sources: Mod files ready.".to_owned(),
                    "Preparing the DLL: Compiling 172 of 172 source files.".to_owned(),
                ];
                app.preview_elapsed = Some(Duration::from_secs(131));
            }
            Screen::MoreOptions => {
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                app.more_open = true;
                app.developer_open = true;
            }
            Screen::Patch64Options => {
                // A player who chose the patch: it is never there unasked (ADR-0022). Visual
                // additions just ticked, none of its parts yet: they open under the main
                // switches, saying the switch alone changes nothing.
                app.patch64 = Patch64Choice::newest();
                app.patch64_parts_open.insert("EnableVisualAdditions".to_owned());
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                let catalog = placeholder::fixture_patch64_catalog();
                let installed = catalog.releases().first().cloned();
                app.patch64_status = Some((
                    civ5vp_core::Patch64Status::On {
                        label: installed.as_ref().map(|release| release.label.clone()),
                    },
                    Instant::now() + Duration::from_secs(3600),
                ));
                let tree = placeholder::fixture_patch64_options();
                let mut values = match &app.resolved {
                    Ok(folders) => app.core.patch64_option_values(folders, &tree),
                    Err(_) => Vec::new(),
                };
                for state in values.iter_mut().flat_map(|section| &mut section.options) {
                    if state.option.key == "EnableVisualAdditions" {
                        state.value = 1;
                    }
                    if state.option.needs.as_deref() == Some("EnableVisualAdditions") {
                        state.in_effect = true;
                    }
                }
                app.patch64_options = Patch64Options::Ready {
                    label: installed
                        .as_ref()
                        .map(|release| release.label.clone())
                        .unwrap_or_default(),
                    vp_release: installed
                        .as_ref()
                        .map(|release| release.vp_release.clone())
                        .unwrap_or_default(),
                    tree,
                    values,
                    read: Instant::now() + Duration::from_secs(3600),
                };
                app.patch64_installed_stated = installed;
                app.patch64_options_open = true;
            }
            Screen::NewRelease => {
                app.deployment_stated = Some(civ5vp_core::DeploymentState::OtherVersion {
                    installed: "Release-5.1".to_owned(),
                });
            }
            Screen::OlderModpack => {
                app.install_mode = InstallMode::Modpack;
                app.deployment_stated = Some(civ5vp_core::DeploymentState::OlderModpack);
            }
            Screen::ModpackModsChanged => {
                app.install_mode = InstallMode::Modpack;
                app.deployment_stated = Some(civ5vp_core::DeploymentState::ModsChanged {
                    mods: vec!["Quest Log".to_owned()],
                });
            }
            Screen::Installed => {
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                // The Flavor above is Vox Populi with EUI, so this says what that installs.
                let summary = "Installed (1) Community Patch, (2) Vox Populi, \
                               (3a) VP - EUI Compatibility Files, (4a) Squads for VP, VPUI, \
                               UI_bc1.";
                app.status = Status::Installed {
                    summary: "Done: Vox Populi is installed.".to_owned(),
                    validation: Vec::new(),
                    causes: Vec::new(),
                    overwritten: Vec::new(),
                    failed_files: Vec::new(),
                };
                app.activity = vec![
                    "Fetching sources: Mod files ready.".to_owned(),
                    "Preparing the DLL: DLL built.".to_owned(),
                    format!("Installing into the game: {summary}"),
                ];
            }
            // Upstream d88c1c80f, the commit that sent a typo to the 5.5 release preparations.
            Screen::InstalledWithProblems => {
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                let summary = "Installed (1) Community Patch, (2) Vox Populi, (4a) Squads for VP, \
                               VPUI.";
                app.status = Status::Installed {
                    summary: "Done: Vox Populi is installed.".to_owned(),
                    validation: vec![PREVIEW_FINDING.to_owned()],
                    causes: Vec::new(),
                    overwritten: Vec::new(),
                    failed_files: Vec::new(),
                };
                app.activity = vec![
                    "Preparing the DLL: DLL built.".to_owned(),
                    "Checking the game data: Checking this install's data the way the game \
                     does: merging 418 database updates."
                        .to_owned(),
                    format!("Installing into the game: {summary}"),
                ];
            }
            Screen::ModpackWithProblems => {
                app.install_mode = InstallMode::Modpack;
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                let resource = |name: &str| {
                    format!(
                        "Invalid Reference on Resource_YieldChanges.ResourceType - \"{name}\" \
                         does not exist in Resources"
                    )
                };
                let mut validation: Vec<String> = [
                    "RESOURCE_BEER",
                    "RESOURCE_BIRDS_NEST",
                    "RESOURCE_CHAMPAGNE",
                    "RESOURCE_CHAMPAGNE",
                    "RESOURCE_CHEESE",
                ]
                .map(resource)
                .to_vec();
                validation
                    .push("Missing Entry for UNIT_SUPERSETTLER in UnitGameplay2DScripts".to_owned());
                // The Core's wording, quoted.
                app.status = Status::Installed {
                    summary: "Done: the modpack is built.".to_owned(),
                    validation,
                    causes: vec![
                        "VP Fun Rebalance (v 1) writes rows of Resource_YieldChanges for \
                         RESOURCE_BEER, RESOURCE_BIRDS_NEST, RESOURCE_CHAMPAGNE, RESOURCE_CHEESE \
                         and 2 more, and nothing in the pack adds them to Resources."
                            .to_owned(),
                        "(qua) Supersettler (v 2) adds UNIT_SUPERSETTLER without a row in \
                         UnitGameplay2DScripts."
                            .to_owned(),
                        "RESOURCE_BEER, RESOURCE_CHAMPAGNE, RESOURCE_CHEESE, RESOURCE_HONEY and 1 \
                         more are added to Resources by (overhaul) Unique City States for VP, \
                         which is in the MODS folder but not in the pack."
                            .to_owned(),
                    ],
                    overwritten: Vec::new(),
                    failed_files: Vec::new(),
                };
            }
            Screen::CheckedLocalRepo => {
                app.source_choice = SourceChoice::OwnCheckout;
                app.developer_open = true;
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                app.status = Status::Checked(preview_check());
                app.activity = vec![
                    "Checking the game data: Checking this install's data the way the game \
                     does: merging 418 database updates."
                        .to_owned(),
                ];
            }
            // The Ready page with a browser over it. The folder tree it walks is a fixed
            // fake one (see `placeholder::preview_file_system`), so this picture is of the
            // browser rather than of whoever's machine rendered it.
            Screen::Browsing => {
                app.browsing = Some(Browsing::open(
                    BrowseField::Documents,
                    Some(PathBuf::from(placeholder::PREVIEW_BROWSER_DIRECTORY)),
                    FileSystemChoice::Fake(placeholder::preview_file_system()),
                ));
            }
            Screen::ModpackWithFailingFiles => {
                app.install_mode = InstallMode::Modpack;
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                // The wording of the Core, quoted: a file of a ticked mod that adds a row the
                // game has, and WorkerPlanner.sql, which failed for a player on 1.0.0
                // (2026-12-02).
                app.status = Status::Installed {
                    summary: "Done: the modpack is built.".to_owned(),
                    validation: vec![
                        "Missing Entry for UNIT_SUPERSETTLER in UnitGameplay2DScripts".to_owned(),
                    ],
                    causes: vec![
                        "(qua) Supersettler (v 2) adds UNIT_SUPERSETTLER without a row in \
                         UnitGameplay2DScripts."
                            .to_owned(),
                    ],
                    overwritten: Vec::new(),
                    failed_files: vec![
                        "SupersettlerArt.xml in the mod \"(qua) Supersettler (v 2)\" failed: it \
                         adds rows that are already there. The game leaves out the whole file, \
                         and so does the pack. If the mod does not work as it should, untick it \
                         or ask its author for an update."
                            .to_owned(),
                        "WorkerPlanner.sql in \"(1) Community Patch\" failed: it adds rows that \
                         are already there. The game skips the rest of that file, and so does \
                         the pack. That file is not from a mod you ticked: most often this means \
                         the copy of the game data the pack is built on is not clean. Press \
                         'Clear stored data' under 'More options', 'Storage', then build the \
                         modpack again. If the file fails again, it fails in the game too."
                            .to_owned(),
                    ],
                };
            }
            Screen::BaseHoldsTheCommunityPatch => {
                // The wording of the assembler, quoted.
                app.status = Status::Failed {
                    message: "The copy of the game data that the launcher keeps to build on \
                              already holds part of the Community Patch. Press 'Clear stored \
                              data' under 'More options', 'Storage', then try again."
                        .to_owned(),
                    uninstall_first: false,
                    help: Some(civ5vp_modpack::FRESH_BASE_STEPS.to_owned()),
                };
            }
            Screen::Failed => {
                app.status = Status::Failed {
                    message: "Could not download the mod files. Check the internet connection \
                              and try again."
                        .to_owned(),
                    uninstall_first: false,
                    help: None,
                };
            }
            // The sizes of reports made on the owner's machine: 15.8 MB from its 649 MB of
            // Logs; and one over the limit, as two saves of a long game can make it.
            Screen::BugReportMade | Screen::BugReportTooLarge => {
                app.deployment_stated = Some(civ5vp_core::DeploymentState::Current);
                app.bug_logging = Some(true);
                app.report_open = true;
                let fits = screen == Screen::BugReportMade;
                app.report_result = Some(Ok((
                    PathBuf::from(
                        "/home/player/.local/share/civ5vp-installer/bug-reports/\
                         VP bug report 2026-12-21 14-52-07.zip",
                    ),
                    civ5vp_core::PackedReport {
                        size: if fits { 15_760_564 } else { 27_301_442 },
                        fits,
                        unreadable: Vec::new(),
                        attempts: if fits { 1 } else { 2 },
                    },
                )));
            }
        }
        app
    }

    /// The one line describing where the install has got to. Rendered as a label, which is
    /// also how the tests read it - there is no accessor for the shell's state, so the tests
    /// see exactly what a user (or a screen reader) sees.
    fn status_line(&self) -> String {
        match &self.status {
            Status::Ready => "Ready.".to_owned(),
            Status::Installing => "Installing…".to_owned(),
            Status::Installed { summary, .. } => summary.clone(),
            Status::Failed { message, .. } => message.clone(),
            Status::Checking => "Checking…".to_owned(),
            Status::Downloading => "Downloading…".to_owned(),
            Status::Checked(report) => {
                if report.is_clean() {
                    "Checked. Neither the game nor ModBuddy would object to anything.".to_owned()
                } else {
                    "Checked. Here is what to fix:".to_owned()
                }
            }
        }
    }

    /// Draw the whole UI. Shared by the real binary, `--screenshot`, and the kittest harness,
    /// so all three show the same pixels - which is what makes a snapshot baseline mean
    /// anything about the shipped window.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        if !self.skinned {
            // Takes effect from the next frame, which every caller - the window, the
            // screenshot renderer, the kittest harness - runs plenty of before anyone looks.
            theme::apply(ui.ctx());
            self.skinned = true;
        }
        if self.drawn_on.is_none() {
            self.drawn_on = Some(ui.ctx().clone());
        }
        self.poll();
        self.hold_the_window_open(ui.ctx());
        // A preview of the page mid-install: the frames half way, as a real one would show.
        if self.running.is_none() && matches!(self.status, Status::Installing) {
            deco::turn_frames_by_install(ui.ctx(), 0.5);
        }
        self.take_dropped_files(ui.ctx());
        self.keep_art(ui.ctx());
        deco::backdrop(ui);
        deco::page(ui.style()).show(ui, |ui| {
            // Fill the window rather than shrink-wrapping the widgets, so the page
            // background covers the whole surface.
            ui.set_min_size(ui.available_size());
            // The top bar stays put while the page scrolls under it, as the Civilopedia's
            // does. The build's own version rides at its right: the one moment anyone looks
            // for it is while checking it against the newer-version notice below, or while
            // writing a bug report. The tile follows the Flavor. It is drawn before the choice
            // below is read, so a click there discards this frame and redraws it at once.
            let tile = deco::header(
                ui,
                ["Civilization 5", emblem(&self.flavor), "Launcher"],
                Some(&format!("v{}", crate::update::CURRENT_VERSION)),
            );
            self.community_links(ui, &tile);
            // The whole page scrolls: the extra-mod list and a long activity
            // log can outgrow any window, and on small screens even the base layout does.
            // A click's control is held on its pixel while what it changed glides into place:
            // the scroll offset follows it (motion.rs).
            let (held, slack) = crate::motion::hold_clicked(ui.ctx());
            let mut area = egui::ScrollArea::vertical().id_salt(PAGE_SCROLL);
            if let Some(offset) = held {
                area = area.vertical_scroll_offset(offset);
            }
            let area = area
                .auto_shrink([false, false])
                // Both side margins, held inside the scrolling area rather than outside it:
                // see [`deco::page`]. The bar is centred in the right one by [`theme`], and
                // holding them here is what lets the wheel work over either edge.
                .content_margin(egui::Margin {
                    left: deco::PAGE_MARGIN,
                    right: deco::PAGE_MARGIN,
                    top: deco::BELOW_TOP_BAR as i8,
                    ..egui::Margin::ZERO
                });
            let page = deco::gold_bars(ui, |ui, bars| {
                area.show(ui, |ui| {
                    bars.inside(ui);
                    if slack.top > 0.0 {
                        ui.add_space(slack.top);
                    }
                    self.contents(ui);
                    if slack.bottom > 0.0 {
                        ui.add_space(slack.bottom);
                    }
                })
            });
            crate::motion::after_page(
                ui.ctx(),
                page.id,
                page.content_size.y,
                page.inner_rect.height(),
            );
            // Over the page: the tile's lower point hangs below the bar.
            tile.paint(ui);
        });
        // Last, and outside the page: the browser is a window of its own, drawn over
        // everything the page just put on screen.
        self.update_browser(ui.ctx());
    }

    /// The page, top to bottom: the card - what is installed, the one button, your mods - then
    /// More options and the developers' section, folded. The activity log is the card's, under
    /// the bar (`details`).
    fn contents(&mut self, ui: &mut egui::Ui) {
        self.newer_installer_line(ui);
        // One column, no wider than reads well: on a wide window the card would otherwise
        // stretch a short list across the screen.
        let width = ui.available_width().min(PAGE_WIDTH);
        let side = (ui.available_width() - width) / 2.0;
        ui.horizontal_top(|ui| {
            ui.add_space(side);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(width);
                    // Once, before anything: what this is and what it changes.
                    if self.first_notice(ui) {
                        ui.add_space(6.0);
                    }
                    // Folders the installer could not find come first: nothing else works
                    // without them.
                    if self.resolved.is_err() {
                        self.game_folders_panel(ui);
                        ui.add_space(6.0);
                    }
                    self.main_card(ui);
                    ui.add_space(6.0);
                    if self.new_crash.is_some() {
                        self.crash_note(ui);
                        ui.add_space(6.0);
                    }
                    if self.multiplayer(ui) {
                        ui.add_space(6.0);
                    }
                    if self.report_a_bug(ui) {
                        ui.add_space(6.0);
                    }
                    if self.proton_section(ui) {
                        ui.add_space(6.0);
                    }
                    self.more_options(ui);
                    ui.add_space(6.0);
                    if self.patch64_options_section(ui) {
                        ui.add_space(6.0);
                    }
                    self.developer_section(ui);
                    ui.add_space(6.0);
                    self.about_section(ui);
                },
            );
        });

        if self.running.is_some() {
            // Keyed on a real running install, not on the status, so a preview of the
            // installing screen still settles into a still frame for the renderer.
            ui.ctx().request_repaint_after(RUNNING_POLL);
        }
    }

    /// The card: what is installed and what to do about it - Install, Update, Apply changes or
    /// Play, one button - what the last run said, and the player's own mods.
    fn main_card(&mut self, ui: &mut egui::Ui) {
        self.poll_launch(ui);
        self.poll_extra_mods(ui);
        self.poll_mod_parts(ui);
        self.poll_mod_updates(ui);
        self.poll_installer_update(ui);
        self.poll_catalogue(ui);
        self.poll_versions(ui);
        self.poll_patch64_releases(ui);
        // Every frame, after the choices have been read: a Flavor, a tick or the Modpack
        // option changes what can be baked in.
        self.settle_extra_mods();
        let mut chosen = false;
        deco::panel(ui, None, |ui| {
            // Under everything on the card: the rays, painted once the card is laid out.
            let rays = deco::ray_field(ui);
            let state = self.deployment_state();
            // The one button first: what it does follows from the choices under it, and a long
            // list of mods never pushes it off the window. A choice made below this frame
            // discards the frame, so the button never shows the choice before.
            ui.add_space(14.0);
            self.main_button(ui, &state);
            // What is installed, and what the last run said, come under it.
            ui.add_space(10.0);
            crate::motion::morph(ui, "installed", |ui| {
                let installed = self.installed_line(&state);
                if !installed.is_empty() {
                    deco::centered_note(
                        ui,
                        egui::RichText::new(installed)
                            .small()
                            .color(theme::PARCHMENT_DIM),
                    );
                }
                self.patch64_status_line(ui);
            });
            crate::motion::morph(ui, "other-packs", |ui| self.other_packs_notice(ui));
            crate::motion::morph(ui, "ticked-beside-pack", |ui| {
                self.ticked_beside_pack_notice(ui);
            });
            chosen |= crate::motion::morph(ui, "breaking-mods", |ui| {
                self.breaking_mods_notice(ui)
            });
            crate::motion::morph(ui, "status", |ui| self.status_area(ui));
            ui.add_space(10.0);
            // Then everything that goes into the game, one section (owner, 2026-12-05): how it
            // gets there on the heading's row, Vox Populi first and apart, then your mods, then
            // the mods to download.
            chosen |= self.how_it_reaches_the_game(ui);
            ui.add_space(6.0);
            chosen |= self.vox_populi_block(ui);
            ui.add_space(8.0);
            // Again, after the editions: one picked this frame changes what a pack can carry,
            // and the list below must say so in the same frame.
            self.settle_extra_mods();
            chosen |= crate::motion::morph(ui, "own-mods", |ui| self.own_mods_list(ui));
            ui.add_space(6.0);
            self.mods_to_download(ui);
            // The rays and their tracery, from a start that worked until the game is closed -
            // while the main button is the game's, Play. With nothing installed the button
            // offers an install, and that never draws them (owner, 2026-11-30).
            let installed = !matches!(state, civ5vp_core::DeploymentState::NotInstalled);
            deco::ray_tracery_on(
                ui.ctx(),
                installed && (self.game_running || self.game_starting()),
            );
            rays.paint(ui);
        });
        if chosen && self.resolved.is_ok() {
            self.remember();
        }
    }

    /// Vox Populi, first among the mods and apart from them (owner, 2026-12-05: it is a mod too,
    /// in a place of its own at their top): which of it, as four cards side by side - the whole
    /// choice in sight, where a dropdown hid three of them - and, with the Community Patch in,
    /// 32 or 64 bits.
    fn vox_populi_block(&mut self, ui: &mut egui::Ui) -> bool {
        let mut chosen = false;
        deco::group(ui, |ui| {
            // The header's tile asks for the choice of what to install: brought into view.
            if std::mem::take(&mut self.open_flavor_list) {
                ui.scroll_to_cursor(Some(egui::Align::Center));
            }
            // No heading: the cards' words say what the block is (owner, 2026-12-05).
            let mut flavor = self.flavor.clone();
            // One centred row, as the bits under it: four cards fit the narrowest window
            // (900 px) with room to spare.
            deco::centered_row(ui, "editions", |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                for (choice, shown) in flavor_choices().into_iter().zip(FLAVOR_SHOWN) {
                    deco::lettered_choice(
                        ui,
                        &mut flavor,
                        choice.value,
                        choice.emblem,
                        shown,
                        choice.label,
                        choice.tip,
                    );
                }
            });
            if flavor != self.flavor {
                self.flavor = flavor;
                // Only your own mods exist only as a modpack.
                if !self.flavor.is_legal_with(self.install_mode) {
                    self.install_mode = InstallMode::Modpack;
                }
                // The button above, and the header's tile, name the choice and are drawn
                // already: draw the frame again rather than show the old one.
                ui.ctx().request_discard("the page follows the edition of Vox Populi");
                chosen = true;
            }
            let with_patch = self.flavor.includes_community_patch();
            chosen |= crate::motion::reveal(ui, "bitness", with_patch, |ui| {
                ui.add_space(8.0);
                let changed = self.bitness_choice(ui);
                if changed {
                    ui.ctx().request_discard("the button follows the 32 or 64 bits");
                }
                changed
            })
            .unwrap_or(false);
        });
        chosen
    }

    /// How the selection reaches the game: through the Mods menu, or as a Modpack - two tiles
    /// side by side, each said by its tooltip.
    fn how_it_reaches_the_game(&mut self, ui: &mut egui::Ui) -> bool {
        let before = self.install_mode;
        let forced = !self.flavor.is_legal_with(InstallMode::Mods);
        // The section's heading, with how all of it reaches the game right after it, and the
        // rule running on to the right edge (owner, 2026-12-06): the choice is the whole
        // section's, Vox Populi's and your mods' alike.
        ui.horizontal(|ui| {
            let _ = ui
                .label(
                    egui::RichText::new(MODS_HEADING)
                        .heading()
                        .color(theme::HEADING),
                )
                .blocks_rays(ui);
            ui.add_space(14.0);
            ui.add_enabled_ui(!forced, |ui| {
                // The default, the Mods menu, on the left.
                deco::choice_value(
                    ui,
                    &mut self.install_mode,
                    InstallMode::Mods,
                    MODS_MENU_CHOICE,
                )
                .tip(if forced {
                    "Other mods without Vox Populi can only go in as a modpack."
                } else {
                    "The mods go into the MODS folder. Press 'Play', and it ticks them in \
                     the Mods menu: there, press 'Next', or tick and untick mods first. The \
                     game has no multiplayer through the Mods menu: for that, choose 'As a \
                     modpack'."
                });
                ui.add_space(6.0);
                deco::choice_value(
                    ui,
                    &mut self.install_mode,
                    InstallMode::Modpack,
                    MODPACK_CHOICE,
                )
                .tip(
                    "Everything ticked here is built into one package the game loads by \
                     itself. With it, you go to 'Single Player' or 'Multiplayer' in the \
                     main menu, NOT through 'Mods'! After you tick or untick a mod, press \
                     'Rebuild the modpack'.",
                );
            });
            // The rule from the choices to the right edge.
            let room = ui.available_rect_before_wrap();
            if room.width() > 20.0 {
                let y = room.center().y;
                ui.painter().hline(
                    (room.left() + 10.0)..=room.right(),
                    y,
                    egui::Stroke::new(1.0, theme::GOLD_DARK),
                );
            }
        });
        // What to do in the game, said without a hover (owner, 2026-12-05: a player built a
        // modpack, missed Vox Populi in the Mods menu, ticked it there as well, and every new
        // game ended on its first turn). What either choice is stays in its tooltip.
        let in_the_game = match self.install_mode {
            InstallMode::Modpack if forced => format!("{ONLY_A_MODPACK} {IN_THE_GAME_MODPACK}"),
            InstallMode::Modpack => IN_THE_GAME_MODPACK.to_owned(),
            InstallMode::Mods => IN_THE_GAME_MODS.to_owned(),
        };
        // With a modpack in the game, the mods ticked in the Mods menu beside it come after:
        // Play leaves them ticked, and the line above sends the player past them.
        let outside = (self.install_mode == InstallMode::Modpack)
            .then(|| ticked_outside_pack_says(&self.ticked_outside_pack))
            .flatten();
        let says = Some(match outside {
            Some(outside) => format!("{in_the_game}\n{outside}"),
            None => in_the_game,
        });
        crate::motion::reveal(ui, "mode-note", says.is_some(), |ui| {
            if let Some(says) = says {
                deco::centered_note(
                    ui,
                    egui::RichText::new(says)
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
            }
        });
        let changed = self.install_mode != before;
        if changed {
            // The button and the list below follow the choice: draw them again now.
            ui.ctx()
                .request_discard("the page follows the modpack choice");
        }
        changed
    }

    /// One line on what is installed, under the dropdown.
    fn installed_line(&mut self, state: &civ5vp_core::DeploymentState) -> String {
        use civ5vp_core::DeploymentState;
        let how = if self.install_mode == InstallMode::Modpack {
            " as a modpack"
        } else {
            ""
        };
        let chosen = self.chosen_label();
        let patch = match self.installed_patch64_label() {
            Some(label) if label.is_empty() => " with the 64-bit patch".to_owned(),
            Some(label) => format!(" with the 64-bit patch {label}"),
            None => String::new(),
        };
        match state {
            _ if self.resolved.is_err() => "Choose the game folders first.".to_owned(),
            DeploymentState::NotInstalled => "Nothing is installed yet.".to_owned(),
            // The list under the button says these: what is in the game, in gold, and what the
            // button would change (owner, 2026-12-07: "... is installed" said it twice). Empty
            // for all of them alike, so a click between them never brings a line in or takes
            // it away above the clicked card.
            DeploymentState::Current
            | DeploymentState::OtherVersion { .. }
            | DeploymentState::OtherChoices
                if self.lists_installed() =>
            {
                String::new()
            }
            DeploymentState::Current => format!("{chosen}{patch} is installed{how}."),
            DeploymentState::NewerPatch64 { installed, newest } => {
                format!("{chosen} with the 64-bit patch {installed} is installed; {newest} is out.")
            }
            DeploymentState::NewerLuaJit => {
                format!("{chosen}{patch} is installed; {NEWER_LUAJIT}")
            }
            DeploymentState::OlderModpack => {
                format!("{chosen}{patch} is installed{how}; {OLDER_MODPACK}")
            }
            DeploymentState::ModsChanged { mods } => mods_changed_line(mods),
            // A Local Repo is "Local" to the Core: to the player, a checkout. Said as what is
            // in the game, not as two labels side by side (owner, 2026-12-06: "Local is
            // installed; Your checkout is chosen." was clumsy).
            DeploymentState::OtherVersion { installed } => {
                let local = self.chosen_is_checkout();
                let chosen = chosen.replacen("The newest", "the newest", 1);
                match (installed.as_str() == "Local", local) {
                    (true, true) => "Another checkout is installed.".to_owned(),
                    (true, false) => format!("A checkout is installed, not {chosen}."),
                    (false, true) => format!("{installed} is installed, not your checkout."),
                    (false, false) => format!("{installed} is installed, not {chosen}."),
                }
            }
            DeploymentState::CheckoutChanged => {
                "Your checkout has changed since it was installed.".to_owned()
            }
            DeploymentState::OtherChoices => {
                "What is installed differs from what is selected below.".to_owned()
            }
        }
    }

    /// Whether a checkout on this computer is chosen.
    fn chosen_is_checkout(&self) -> bool {
        matches!(self.configuration().source, InstallationSource::LocalRepo { .. })
    }

    /// What is chosen, named: the Release, or "your checkout".
    fn chosen_label(&self) -> String {
        match self.configuration().source {
            InstallationSource::LocalRepo { .. } => "Your checkout".to_owned(),
            source => match source.version_label() {
                label if label.is_empty() => "The newest release".to_owned(),
                label => label,
            },
        }
    }

    /// The one button: Install, Update, Apply changes, or Play, whichever the Core says the
    /// game needs - and, while something else is installed, a quieter way to play that.
    fn main_button(&mut self, ui: &mut egui::Ui, state: &civ5vp_core::DeploymentState) {
        use civ5vp_core::DeploymentState;
        let product = match self.flavor {
            Flavor::VoxPopuli { .. } => "Vox Populi",
            Flavor::CommunityPatch => "the Community Patch",
            Flavor::OwnModsOnly => "your modpack",
        };
        let modpack = self.install_mode == InstallMode::Modpack;
        let something_installed = matches!(
            state,
            DeploymentState::OtherVersion { .. }
                | DeploymentState::OtherChoices
                | DeploymentState::NewerPatch64 { .. }
                | DeploymentState::NewerLuaJit
                | DeploymentState::OlderModpack
                | DeploymentState::ModsChanged { .. }
                | DeploymentState::CheckoutChanged
        );
        // The game started with what is installed - from the quieter button below, or from
        // Steam - is this button's too while it is on (owner, 2026-11-30): it reads Play, and
        // its frames lock and its rays light, whatever it offered before. Nothing can be
        // installed under the running game anyway.
        let stands_in = something_installed && self.game_in_the_way();
        // What the world brought, not the player: a new release of Vox Populi while the newest
        // is the pick, or a new 64-bit patch. The big button stays Play - players press it to
        // play, and an update can stop a game in progress loading - and the update is the
        // smaller button under it (owner, 2026-12-02). What the player changed on the page,
        // the big button does.
        // A release installed, the newest picked, and neither changed since the page opened:
        // the newer release came, the player did not ask for it. A player who has just switched
        // to the newest, or away from their own checkout, gets it from the big button.
        // A shared modpack opened and not yet built (ADR-0038): the big button builds it, in
        // the words of the note under Multiplayer, until the pack in the game has the shared
        // pack's code - what is in the game, not whether the choices look the same. Players
        // reported "Play" over "Open the modpack" for a pack they had built themselves, and
        // "Update to …" over "Play what is installed" (2026-12-02): no build at all, to them.
        // Unless the two games have other DLC: then the codes cannot match, and a build is
        // offered only where the choices differ, as for any other change.
        let shared_unbuilt = modpack
            && match (&self.shared_expected, &self.shared_dlc) {
                (Some((_, false)), Some(_)) => !matches!(state, DeploymentState::Current),
                (Some((expected, false)), None) => self
                    .pack_code
                    .as_ref()
                    .is_none_or(|code| code.code != expected.code),
                _ => false,
            };
        let news = match state {
            _ if shared_unbuilt => None,
            DeploymentState::OtherVersion { installed }
                if installed.starts_with("Release-")
                    && self.picked_version == PickedVersion::NewestRelease
                    && self.source_choice == SourceChoice::GitHub
                    && self.opened_with
                        == (PickedVersion::NewestRelease, SourceChoice::GitHub) =>
            {
                Some(format!("Update to {}", self.chosen_label()))
            }
            DeploymentState::NewerPatch64 { .. } => Some("Update the 64-bit patch".to_owned()),
            // An engine the launcher brought, not the player: the smaller button too.
            DeploymentState::NewerLuaJit => Some(UPDATE_LUAJIT.to_owned()),
            // A pack the launcher builds otherwise now: brought by the launcher update, not
            // asked for, so the smaller button too - a rebuild can stop a game in progress
            // loading, and players press the big one to play.
            DeploymentState::OlderModpack => Some(REBUILD_THE_MODPACK.to_owned()),
            _ => None,
        };
        let play = (matches!(state, DeploymentState::Current) && !shared_unbuilt)
            || stands_in
            || news.is_some();
        // What the big button installs, named as it names it: what it reads whenever it does
        // not read Play, and what the list under it names while it does - a game running, or
        // a new release taken by the smaller button.
        let install_label = match state {
            _ if shared_unbuilt => "Build the modpack".to_owned(),
            DeploymentState::Current => "Play".to_owned(),
            DeploymentState::NotInstalled if modpack => "Build the modpack".to_owned(),
            DeploymentState::NotInstalled => format!("Install {product}"),
            DeploymentState::OtherVersion { .. } => {
                if self.picked_version == PickedVersion::NewestRelease
                    && self.source_choice == SourceChoice::GitHub
                {
                    format!("Update to {}", self.chosen_label())
                } else {
                    format!("Install {}", self.chosen_label())
                }
            }
            DeploymentState::OtherChoices | DeploymentState::CheckoutChanged if modpack => {
                "Rebuild the modpack".to_owned()
            }
            DeploymentState::CheckoutChanged => "Install the changes".to_owned(),
            DeploymentState::OtherChoices => "Apply changes".to_owned(),
            DeploymentState::NewerPatch64 { .. } => "Update the 64-bit patch".to_owned(),
            DeploymentState::NewerLuaJit => UPDATE_LUAJIT.to_owned(),
            DeploymentState::OlderModpack | DeploymentState::ModsChanged { .. } => {
                REBUILD_THE_MODPACK.to_owned()
            }
        };
        let label = match state {
            _ if self.busy() => match self.status {
                Status::Checking => "Checking…".to_owned(),
                Status::Downloading => "Downloading…".to_owned(),
                _ => "Installing…".to_owned(),
            },
            // What the click did, on the button itself (owner, 2026-12-05): the line under it
            // comes only once the game is seen, every two seconds.
            _ if play && self.game_running && self.force_closing.is_some() => {
                "Closing…".to_owned()
            }
            _ if play && self.game_running => "Playing".to_owned(),
            _ if play && self.game_starting() => "Starting…".to_owned(),
            _ if play => "Play".to_owned(),
            _ => install_label.clone(),
        };
        // Whether the reason the button is off is said somewhere in sight already: the line
        // under it asks for the folders, the progress says what runs, the rules say the game
        // is running or starting.
        let said_elsewhere = self.resolved.is_err()
            || self.busy()
            || (play && (self.game_running || self.game_starting()));
        let (enabled, why) = if self.resolved.is_err() {
            (false, "Choose the game folders first.".to_owned())
        } else if self.busy() {
            (false, "Wait for this to finish.".to_owned())
        } else if self.writing() {
            (false, STILL_WORKING.to_owned())
        } else if play && self.game_running {
            (false, "The game is already running.".to_owned())
        } else if play && self.game_starting() {
            (false, "The game is starting.".to_owned())
        } else if !play && self.game_in_the_way() {
            (false, GAME_IN_THE_WAY.to_owned())
        } else if !play && !self.can_install() {
            // A lookup that failed is not one still out: say so, and where to try again.
            match &self.versions {
                VersionsState::Failed(message) => (
                    false,
                    format!("{message} To try again, open 'More options' and press 'Try again'."),
                ),
                _ => (
                    false,
                    "Looking up the newest release and the 64-bit patch…".to_owned(),
                ),
            }
        } else {
            (true, String::new())
        };
        // Installing through the Mods menu takes a built pack out of the game, since a pack
        // left in would load every time: said before the click, not discovered after it.
        let removes_the_pack = !modpack
            && !play
            && !self.busy()
            && self.resolved.as_ref().is_ok_and(|folders| {
                dir_there(
                    ui.ctx(),
                    &civ5vp_core::ClaimedFolder::Modpack.path_in(folders),
                )
            });
        let clicked = ui
            .vertical_centered(|ui| {
                let caption = self.button_caption();
                let (button, captioned) = deco::main_button(
                    ui,
                    enabled,
                    &label,
                    caption.as_ref().map(|(left, right, spoken, colour)| deco::Caption {
                        left,
                        right,
                        spoken,
                        colour: *colour,
                    }).as_ref(),
                );
                let clicked = button.tip_when_disabled(why.clone()).clicked();
                // Too long for the rules, in a narrow window: under the button.
                if let Some((_, _, spoken, colour)) = caption.filter(|_| !captioned) {
                    let _ = ui
                        .label(egui::RichText::new(spoken).color(colour))
                        .blocks_rays(ui);
                }
                // Why it is off and what to do, in sight, not only under the pointer (owner,
                // 2026-12-05: "if the player reads, they will never make a mistake").
                let shown_why = (!enabled && !said_elsewhere && !why.is_empty()).then_some(&why);
                crate::motion::morph(ui, "button-why", |ui| {
                    if let Some(why) = shown_why {
                        ui.add_space(2.0);
                        let _ = ui
                            .label(egui::RichText::new(why).small().color(theme::PARCHMENT_DIM))
                            .blocks_rays(ui);
                    }
                });
                if removes_the_pack {
                    ui.add_space(2.0);
                    let _ = ui
                        .label(
                            egui::RichText::new(REMOVES_THE_MODPACK)
                                .small()
                                .color(theme::EMBER),
                        )
                        .blocks_rays(ui);
                }
                clicked
            })
            .inner;
        if clicked {
            if play {
                self.start_launch();
            } else {
                self.start_install();
            }
        }
        // A pack maker's next step is the pack itself - to zip it, to look in it - so its
        // folder is a click from the card, not under More options.
        let pack = self
            .resolved
            .as_ref()
            .ok()
            .map(|folders| civ5vp_core::ClaimedFolder::Modpack.path_in(folders))
            .filter(|pack| modpack && dir_there(ui.ctx(), pack) && !self.busy());
        ui.vertical_centered(|ui| {
            if let Some(pack) = &pack {
                ui.add_space(2.0);
                let open = deco::button(
                    ui,
                    true,
                    egui::Button::new(egui::RichText::new(OPEN_THE_MODPACK).small()),
                )
                .tip(pack.display().to_string());
                if open.clicked() {
                    crate::reveal::folder(pack);
                }
            }
            if let Some(update) = news.as_ref().filter(|_| self.resolved.is_ok() && !self.busy()) {
                ui.add_space(2.0);
                let why_not = if self.game_in_the_way() {
                    Some(GAME_IN_THE_WAY.to_owned())
                } else if !self.can_install() {
                    Some("Looking up the newest release and the 64-bit patch…".to_owned())
                } else {
                    None
                };
                // Only the engine is new, or only how the pack is built: what is selected goes
                // in again as it is.
                let engine_only = matches!(state, DeploymentState::NewerLuaJit);
                let pack_only = matches!(state, DeploymentState::OlderModpack);
                let button = deco::button(
                    ui,
                    why_not.is_none(),
                    egui::Button::new(egui::RichText::new(update.as_str()).small()),
                )
                .tip(why_not.unwrap_or_else(|| {
                    if engine_only {
                        UPDATE_LUAJIT_TIP.to_owned()
                    } else if pack_only {
                        REBUILD_THE_MODPACK_TIP.to_owned()
                    } else {
                        "Replaces what is installed now. A game in progress may not load with \
                         the new version: finish it first, or press 'Play' to go on with what \
                         is installed."
                            .to_owned()
                    }
                }));
                if button.clicked() {
                    self.start_install();
                }
                // What it costs, in sight before the click.
                if !engine_only {
                    let _ = ui
                        .label(
                            egui::RichText::new(AFTER_AN_UPDATE)
                                .small()
                                .color(theme::PARCHMENT_DIM),
                        )
                        .blocks_rays(ui);
                }
            } else if something_installed && !stands_in && self.resolved.is_ok() && !self.busy() {
                ui.add_space(2.0);
                let quiet = deco::button(
                    ui,
                    !self.game_running && !self.game_starting(),
                    egui::Button::new(egui::RichText::new("Play what is installed").small()),
                )
                .tip(if self.game_running {
                    "The game is already running."
                } else if self.game_starting() {
                    "The game is starting."
                } else {
                    "Starts the game with what is in it now. It installs nothing."
                });
                if quiet.clicked() {
                    self.start_launch();
                }
            }
            if !self.game_running {
                // Closed: nothing left to ask.
                self.force_close_asked = false;
            }
            if self.game_running {
                self.force_close_row(ui);
            } else if let Some((note, failed)) = &self.launch_note {
                let colour = if *failed { theme::EMBER } else { theme::LAUREL };
                let _ = ui
                    .label(egui::RichText::new(note.as_str()).color(colour))
                    .blocks_rays(ui);
            }
            // What is in the game, whenever something is (owner, 2026-12-07: while the game ran,
            // "differs from what is selected below" said nothing of what was installed). What
            // an install would change is named by the button that would make it: the smaller
            // one for a new release, else the big one.
            if self.lists_installed() {
                let installs = news.clone().unwrap_or_else(|| install_label.clone());
                let running = self.game_running || self.game_starting();
                self.installed_list(ui, &installs, running);
            }
        });
    }

    /// What the game is doing, for the main button's rules: its left half, its right half, the
    /// whole as a sentence, and its colour. Short, routine words only - a failure is said
    /// under the button, in full.
    fn button_caption(&self) -> Option<(String, String, String, egui::Color32)> {
        // Its right half, and the same said whole after "Starting the game" or "The game is
        // running.".
        // While it starts: what with on the left, and on the right what to do in the game -
        // the moment it is needed. While it runs, what it runs with.
        let (starting_left, starting_right, running_right, starting, running) =
            match self.launched_with {
                // Mods outside the pack ticked in the Mods menu, which Play left: the player
                // ticked them there to play them, and only 'Mods' loads them.
                Some((0, true, true)) => (
                    "Starting with the modpack".to_owned(),
                    "In the game: press 'Mods', then 'Next'".to_owned(),
                    "with the modpack".to_owned(),
                    " with the modpack. In the game, press 'Mods', then 'Next', for the mods \
                     ticked there as well, or 'Single Player' for the modpack alone."
                        .to_owned(),
                    " It runs with the modpack.".to_owned(),
                ),
                Some((0, true, false)) => (
                    "Starting with the modpack".to_owned(),
                    "In the game: press 'Single Player'".to_owned(),
                    "with the modpack".to_owned(),
                    " with the modpack. In the game, press 'Single Player', not 'Mods'."
                        .to_owned(),
                    " It runs with the modpack.".to_owned(),
                ),
                Some((0, false, _)) => (
                    "Starting the game".to_owned(),
                    "without mods".to_owned(),
                    "without mods".to_owned(),
                    " without mods.".to_owned(),
                    " It runs without mods.".to_owned(),
                ),
                Some((n, _, _)) => {
                    let mods = if n == 1 { "1 mod".to_owned() } else { format!("{n} mods") };
                    let are = if n == 1 { "is" } else { "are" };
                    (
                        format!("Starting with {mods} ticked"),
                        "In the game: press 'Mods', then 'Next'".to_owned(),
                        format!("{mods} ticked in the Mods menu"),
                        format!(
                            ": {mods} {are} ticked in the Mods menu. In the game, press 'Mods', \
                             then 'Next'."
                        ),
                        format!(" {mods} {are} ticked in the Mods menu."),
                    )
                }
                None => (
                    "Starting the game".to_owned(),
                    String::new(),
                    String::new(),
                    ".".to_owned(),
                    String::new(),
                ),
            };
        if self.game_running && self.force_closing.is_some() {
            Some((
                "Closing the game".to_owned(),
                String::new(),
                "Closing the game…".to_owned(),
                theme::PARCHMENT_DIM,
            ))
        } else if self.game_running {
            Some((
                "The game is running".to_owned(),
                running_right,
                format!("The game is running.{running}"),
                theme::PARCHMENT_DIM,
            ))
        } else if self.game_starting() {
            Some((
                starting_left,
                starting_right,
                format!("Starting the game{starting}"),
                theme::LAUREL,
            ))
        } else {
            None
        }
    }

    /// Under a running game, a small button to force-close it. A click on it only asks: the
    /// warning opens under it, and only its own button ends the game (owner, 2026-12-05).
    fn force_close_row(&mut self, ui: &mut egui::Ui) {
        // A game still up long after it was ended is offered again, not "closing" for ever.
        if self.force_closing.is_some_and(|at| at.elapsed() > FORCE_CLOSE_GIVES_UP) {
            self.force_closing = None;
        }
        // Closing is said on the main button's rules.
        if self.force_closing.is_some() {
            return;
        }
        ui.add_space(2.0);
        if !self.force_close_asked {
            let asked = deco::button(
                ui,
                self.resolved.is_ok(),
                egui::Button::new(egui::RichText::new(FORCE_CLOSE).small()),
            )
            .tip("Ends the game at once, without saving. It asks first.")
            .clicked();
            if asked {
                self.force_close_asked = true;
            }
            return;
        }
        let _ = ui
            .label(egui::RichText::new(FORCE_CLOSE_WARNING).color(theme::EMBER))
            .blocks_rays(ui);
        ui.add_space(4.0);
        // Keeping the game is the default, so it is on the left.
        let (keep, close) = deco::centered_row(ui, "force-close", |ui| {
            let keep = deco::button(ui, true, egui::Button::new("Keep playing")).clicked();
            let close = deco::button(ui, true, egui::Button::new(FORCE_CLOSE_CONFIRM))
                .tip("Ends the game now. Anything not saved is lost.")
                .clicked();
            (keep, close)
        });
        if keep {
            self.force_close_asked = false;
        } else if close {
            self.force_close_asked = false;
            self.force_close();
        }
    }

    /// End the game, the player having said so twice.
    fn force_close(&mut self) {
        let Ok(folders) = &self.resolved else {
            return;
        };
        let ended = (self.launcher.force_close)(folders, &self.core.patch64_servers(folders));
        crate::log_detail(&format!("force-close: ended {ended} processes of the game"));
        if ended == 0 {
            self.launch_note = Some((
                "No game was found to close. Steam may still be starting or closing it."
                    .to_owned(),
                true,
            ));
            return;
        }
        self.force_closing = Some(Instant::now());
    }

    /// A pack in the game's DLC folder that the installer did not build: said on the card,
    /// with the way to the folder. Never removed - it is not the installer's.
    fn other_packs_notice(&mut self, ui: &mut egui::Ui) {
        if self.other_packs.is_empty() || !self.flavor.includes_community_patch() {
            return;
        }
        let Ok(folders) = &self.resolved else {
            return;
        };
        let dlc = folders.dlc.clone();
        let names = self
            .other_packs
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let (subject, it, that_folder) = if self.other_packs.len() == 1 {
            ("Another modpack is", "it", "that folder")
        } else {
            ("Other modpacks are", "them", "those folders")
        };
        ui.add_space(4.0);
        deco::blocking_rays(ui, |ui| {
            deco::notice(ui, theme::EMBER, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{subject} in the DLC folder: {names}. The game loads {it} at every \
                         start, on top of what is installed here, so Vox Populi loads twice: \
                         unique buildings are doubled and numbers change twice. To play what \
                         is installed here, close the game and move {that_folder} out of the \
                         DLC folder."
                    ))
                    .color(theme::EMBER),
                );
                if deco::button(ui, true, egui::Button::new("Show the DLC folder"))
                    .tip(dlc.display().to_string())
                    .clicked()
                {
                    crate::reveal::folder(&dlc);
                }
            });
        });
    }

    /// Read the Mods menu's ticks for what a modpack in the game holds already, and for the
    /// mods ticked beside it that it does not hold.
    fn look_for_ticks_beside_the_pack(&mut self) {
        (self.ticked_beside_pack, self.ticked_outside_pack) = match &self.resolved {
            Ok(folders) if !self.game_running => (
                self.core.ticked_beside_the_modpack(folders),
                self.core
                    .ticked_outside_the_modpack(folders, &self.launch_list),
            ),
            _ => (Vec::new(), Vec::new()),
        };
    }

    /// The mods ticked in the Mods menu beside a modpack that holds them - Vox Populi, the
    /// Community Patch, or a mod of the player's baked into it: said in the page, with what to
    /// do, before the next game breaks (a player's report, 2026-12-05: the modpack installed,
    /// Vox Populi ticked in Mods as well, and every new game ended in defeat at once).
    fn ticked_beside_pack_notice(&mut self, ui: &mut egui::Ui) {
        let Some(says) = ticked_beside_pack_says(&self.ticked_beside_pack) else {
            return;
        };
        ui.add_space(4.0);
        deco::blocking_rays(ui, |ui| {
            deco::notice(ui, theme::EMBER, |ui| {
                ui.label(egui::RichText::new(says).color(theme::EMBER));
            });
        });
    }

    /// The ticked mods that break Vox Populi (ADR-0049), under the button that would start the
    /// game with them: which, why, and the way out. In red, as a game that ends at once is what
    /// the player gets otherwise; Play stays, since the mod is theirs to keep. Whether one was
    /// unticked here.
    fn breaking_mods_notice(&mut self, ui: &mut egui::Ui) -> bool {
        let mut unticked = None;
        for broken in &self.extra_mods.breaking {
            let mods: Vec<&civ5vp_core::LaunchMod> = self
                .launch_list
                .own_mods()
                .filter(|own| self.launch_list.top_folder(&own.id) == Some(broken.name.as_str()))
                .collect();
            let name = match mods[..] {
                [only] => only.name.as_str(),
                _ => broken.name.as_str(),
            };
            ui.add_space(4.0);
            deco::blocking_rays(ui, |ui| {
                deco::notice(ui, theme::NEGATIVE, |ui| {
                    ui.label(
                        egui::RichText::new(breaking_mod_says(name, &broken.note))
                            .color(theme::NEGATIVE),
                    );
                    if !mods.is_empty()
                        && deco::button(ui, true, egui::Button::new(format!("Untick {name}")))
                            .clicked()
                    {
                        unticked = Some(
                            mods.iter().map(|own| own.id.clone()).collect::<Vec<String>>(),
                        );
                    }
                });
            });
        }
        let Some(ids) = unticked else {
            return false;
        };
        let mut picks = self.launch_picks.clone().unwrap_or_default();
        for id in &ids {
            picks = self.launch_list.untick(&picks, id);
        }
        self.launch_picks = Some(picks);
        self.launch_note = None;
        ui.ctx().request_discard("the ticks follow the notice");
        true
    }

    /// What the last run said, under the button.
    fn status_area(&mut self, ui: &mut egui::Ui) {
        self.build_tools_question(ui);
        // The Core's up-front cost warning: the 1.1 GB first-run bootstrap must be known
        // before the click, and the sentence disappears once it is untrue.
        if !matches!(self.status, Status::Installing | Status::Installed { .. })
            && let Some(note) = self.build_tools_note()
        {
            ui.add_space(4.0);
            deco::centered_note(
                ui,
                egui::RichText::new(note)
                    .small()
                    .color(theme::PARCHMENT_DIM),
            );
        }
        let line = self.status_line();
        match &self.status {
            // Nothing has happened yet, and nothing needs saying: the button says it - unless
            // the last run was cancelled, which is said until the next one.
            Status::Ready => {
                if self.cancelled {
                    ui.add_space(4.0);
                    deco::centered_note(
                        ui,
                        egui::RichText::new(CANCELLED_NOTE).color(theme::PARCHMENT_DIM),
                    );
                }
            }
            Status::Installing | Status::Checking | Status::Downloading => {
                ui.add_space(4.0);
                deco::blocking_rays(ui, |ui| deco::progress(ui, None));
                ui.add_space(2.0);
                // The time the run has taken so far. Linking the DLL is minutes with nothing
                // to report, and the bar never moves, so a clock still counting is what says
                // the window has not stopped.
                let elapsed = self
                    .running
                    .as_ref()
                    .map(|run| run.started.elapsed())
                    .or(self.preview_elapsed);
                // One row (owner, 2026-11-30): the line on the left, Cancel on the bar's middle.
                let middle = ui.cursor().left() + ui.available_width() / 2.0;
                ui.horizontal(|ui| {
                    deco::blocking_rays(ui, |ui| deco::plate_row(ui, |ui| {
                        ui.label(egui::RichText::new(line).color(theme::GOLD_BRIGHT));
                        if let Some(elapsed) = elapsed {
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(elapsed_label(elapsed))
                                    .color(theme::PARCHMENT_DIM),
                            );
                        }
                    }));
                    self.cancel_button(ui, middle);
                    // At the row's right end: what opens every step of the run.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.details_toggle(ui);
                    });
                });
                if self.closing {
                    ui.label(egui::RichText::new(CLOSING_WHEN_DONE).color(theme::GOLD_BRIGHT));
                }
                self.details(ui);
                // Clear of the rule over the mod list, which the button would stand on.
                ui.add_space(6.0);
            }
            Status::Installed {
                validation,
                causes,
                overwritten,
                failed_files,
                ..
            } => {
                ui.add_space(4.0);
                deco::centered_note(ui, egui::RichText::new(line).color(theme::LAUREL));
                // First: a file that stopped part way explains some of what the check finds.
                if !failed_files.is_empty() {
                    ui.add_space(4.0);
                    deco::blocking_rays(ui, |ui| failed_files_notice(ui, failed_files));
                }
                if !validation.is_empty() {
                    ui.add_space(4.0);
                    deco::blocking_rays(ui, |ui| validation_notice(ui, validation, causes));
                }
                if !overwritten.is_empty() {
                    ui.add_space(4.0);
                    deco::blocking_rays(ui, |ui| overwritten_notice(ui, overwritten));
                }
            }
            // A developer's report, with the developer's controls (`developer_section`): the
            // card stays the player's.
            Status::Checked(_) => {}
            Status::Failed {
                uninstall_first,
                help,
                ..
            } => {
                // The message says to press 'Uninstall': the button is here, not three panels
                // down under More options (owner, 2026-12-01).
                let offer = uninstall_first.then(|| self.game_running || self.game_starting());
                let mut uninstall = false;
                ui.add_space(4.0);
                deco::blocking_rays(ui, |ui| {
                    deco::notice(ui, theme::EMBER, |ui| {
                        let said = ui.label(line.clone());
                        if let Some(help) = help {
                            let _ = said.tip(help.as_str());
                        }
                        // The full detail is in the log file; these put it in
                        // reach without raw compiler output ever entering the panel.
                        uninstall = self.support_buttons(ui, &line, offer);
                    });
                });
                if uninstall {
                    self.start_uninstall();
                }
            }
        }
        // After a run its steps stay a click away, under what it came to.
        if !self.busy() && !self.activity.is_empty()
        {
            ui.add_space(4.0);
            deco::centered_row(ui, "details", |ui| self.details_toggle(ui));
            self.details(ui);
        }
    }

    /// The word that opens the Details: every step of the run, folded until asked for.
    fn details_toggle(&mut self, ui: &mut egui::Ui) {
        let toggle = deco::detail_toggle(ui, DETAILS, self.details_open).tip(DETAILS_TIP);
        if toggle.clicked() {
            self.details_open = !self.details_open;
            // What follows changes height: lay the page out again now.
            ui.ctx().request_discard("the details opened or closed");
        }
    }

    /// Cancel, in the row under the bar, centred on `middle` - the bar's - beside the line that
    /// says what is running (owner, 2026-11-30), for an install only. It stops the run while it
    /// downloads, compiles or builds - nothing of the game is written before all of that is
    /// done - and is off once the files are going into the game: that part takes seconds and
    /// is never left half done.
    fn cancel_button(&mut self, ui: &mut egui::Ui, middle: f32) {
        let token = self.running.as_ref().and_then(|run| run.cancel.clone());
        let (label, tip, enabled) = match &token {
            Some(token) if token.is_cancelled() => (CANCELLING, CANCELLING_TIP, false),
            Some(token) if token.is_committed() => (CANCEL, CANCEL_TOO_LATE_TIP, false),
            Some(_) => (CANCEL, CANCEL_TIP, true),
            // A preview of the page mid-install shows the button as an install has it.
            None if self.running.is_none() && matches!(self.status, Status::Installing) => {
                (CANCEL, CANCEL_TIP, true)
            }
            // An uninstall, or a check: nothing to cancel.
            None => return,
        };
        // Its width is known once it is laid out: remembered from the frame before, and a
        // first frame is measured unseen, as `deco::centered_row` does.
        let id = ui.id().with(("cancel-width", label));
        let known: Option<f32> = ui.ctx().data(|data| data.get_temp(id));
        let ppp = ui.ctx().pixels_per_point();
        let from = middle - known.unwrap_or(0.0) / 2.0;
        let gap = (((from - ui.cursor().left()).max(8.0)) * ppp).round() / ppp;
        ui.add_space(gap);
        if known.is_none() {
            ui.set_invisible();
        }
        let start = ui.cursor().left();
        let clicked = deco::blocking_rays(ui, |ui| {
            deco::button(ui, enabled, egui::Button::new(label)).tip(tip).clicked()
        });
        let width = ui.min_rect().right() - start;
        if known.is_none_or(|known| (known - width).abs() > 0.5) {
            ui.ctx().data_mut(|data| data.insert_temp(id, width));
            ui.ctx().request_repaint();
        }
        if clicked && token.is_some_and(|token| token.cancel()) {
            self.activity.push("Cancelling: stopping at the next safe point.".to_owned());
        }
    }

    /// The player's own mods, one list whatever reaches the game: ticked here, a mod is
    /// ticked in the Mods menu at Play - or, with the Modpack option, baked into the pack. A
    /// mod that cannot be ticked says why under its name, since a phone has no hover.
    /// Returns whether a tick changed something to remember.
    fn own_mods_list(&mut self, ui: &mut egui::Ui) -> bool {
        let modpack = self.install_mode == InstallMode::Modpack;
        let mods: Vec<civ5vp_core::LaunchMod> = self.launch_list.own_mods().cloned().collect();
        // One heading either way: "In the modpack" read as if every mod listed were in it, and
        // players asked whether a pack takes their MODS folder at all (2026-12-05). The line
        // under it says both: where the list comes from, and what a tick does.
        // "Other mods", not "Your mods": Vox Populi, in its block above, is the player's mod
        // too (owner, 2026-12-05).
        let heading = OTHER_MODS_HEADING;
        // Where the list comes from, a click from the list: a player adds, removes and updates
        // mods there, and the list follows (owner, 2026-11-30).
        let mods_folder = self
            .resolved
            .as_ref()
            .ok()
            .map(|folders| folders.mods.clone())
            .filter(|folder| dir_there(ui.ctx(), folder));
        // Wrapped: on a narrow window the link goes under the heading.
        ui.horizontal_wrapped(|ui| {
            let _ = ui
                .label(egui::RichText::new(heading).color(theme::GOLD_BRIGHT))
                .blocks_rays(ui);
            if let Some(folder) = &mods_folder {
                ui.add_space(6.0);
                let open = deco::button(
                    ui,
                    true,
                    egui::Button::new(egui::RichText::new(OPEN_THE_MODS_FOLDER).small()),
                )
                .tip(folder.display().to_string());
                if open.clicked() {
                    crate::reveal::folder(folder);
                }
            }
            // And where more of them are.
            ui.add_space(6.0);
            self.mods_forum_link(ui);
        });
        if !mods.is_empty() {
            let _ = ui
                .label(
                    egui::RichText::new(if modpack {
                        OWN_MODS_IN_A_MODPACK
                    } else {
                        OWN_MODS_IN_THE_MODS_MENU
                    })
                    .small()
                    .color(theme::PARCHMENT_DIM),
                )
                .blocks_rays(ui);
        }
        if mods.is_empty() {
            let _ = ui
                .label(
                    egui::RichText::new(
                        "Mods in the MODS folder show up here. Tick them to play with them.",
                    )
                    .small()
                    .color(theme::PARCHMENT_DIM),
                )
                .blocks_rays(ui);
            return false;
        }
        let picks = self.launch_picks.clone().unwrap_or_default();
        let configuration = self.configuration();
        self.launch_list.expect_from(&configuration);
        // The groups first: one tick for several mods (owner, 2026-12-11).
        let mut changed = self.mod_groups_block(ui, &picks);
        let mut mod_asked: Option<(String, ModAsk)> = None;
        let mut removal_asked: Option<String> = None;
        let mut removal_answer: Option<bool> = None;
        let older_patch = self.patch64_for_a_mod();
        let compiles = self
            .extra_mods_scan
            .compiles_for_dll_mods(&self.configuration(), self.patch64_lookup());
        for listed in &mods {
            let mut ticked = picks.contains(&listed.id);
            let folder = self.launch_list.top_folder(&listed.id).unwrap_or_default();
            // In a pack, the pack's own rules: what it needs is what the pack holds.
            let why = if modpack {
                let left_out: Vec<&str> = self
                    .launch_list
                    .folder_mates(&listed.id)
                    .into_iter()
                    .filter(|mate| !picks.contains(&mate.id))
                    .map(|mate| mate.name.as_str())
                    .collect();
                self.extra_mods
                    .refused
                    .iter()
                    .find(|refused| refused.name == folder)
                    .map(|refused| refused.reason.clone())
                    .or_else(|| {
                        (ticked && !left_out.is_empty()).then(|| {
                            format!(
                                "This is not in the pack: \"{folder}\" also holds {}, and a \
                                 pack takes a folder whole. Tick that too, or move this mod to a \
                                 separate folder.",
                                left_out.join(", ")
                            )
                        })
                    })
            } else {
                self.launch_list.why_not(&picks, &listed.id).or_else(|| {
                    self.dll_mod_refusals
                        .iter()
                        .find(|refused| refused.name == folder)
                        .map(|refused| refused.reason.clone())
                })
            };
            // A pick a pack cannot carry is kept, not lost - it is still the player's for the
            // Mods menu, and comes back ticked when the pack can carry it again - but it is
            // shown as what it is for this pack: not in it.
            if modpack && why.is_some() {
                ticked = false;
            }
            // One the installer downloaded can be updated from its author, and taken back to
            // the version before (ADR-0028).
            let kept = self.catalogue.iter().find_map(|entry| match entry.standing {
                civ5vp_core::CatalogueStanding::Downloaded { previous, .. }
                    if entry.listed.id == listed.id =>
                {
                    Some((entry.listed.key.clone(), previous, entry.listed.changes_page()))
                }
                _ => None,
            });
            let mut parts_toggled = false;
            // A ticked mod that can no longer be ticked can still be unticked.
            let response = ui
                .horizontal(|ui| {
                    let response = ui
                        .add_enabled_ui(why.is_none() || ticked, |ui| {
                            deco::checkbox(ui, &mut ticked, &listed.name)
                        })
                        .inner
                        // Made only under the pointer: a mod's whole description, marked up.
                        .tip_with(|| mod_tip::job(listed, ui.style()));
                    if let Some((key, previous, changes)) = &kept {
                        let why_not = self.why_no_mod_download();
                        // "Update" only where its author is known to have another version;
                        // nothing where the one here is known to be the newest; and where the
                        // place it is kept cannot say, a button that says what it does.
                        let answer = self.mod_updates.get(key);
                        let offer = match answer {
                            Some(civ5vp_core::CatalogueUpdate::Available) => {
                                Some((UPDATE_MOD, UPDATE_MOD_TIP))
                            }
                            Some(civ5vp_core::CatalogueUpdate::AvailableKept) => {
                                Some((UPDATE_MOD, UPDATE_MOD_KEPT_TIP))
                            }
                            Some(civ5vp_core::CatalogueUpdate::Newest) => None,
                            Some(civ5vp_core::CatalogueUpdate::Unknown) => {
                                Some((CHECK_MOD, CHECK_MOD_TIP))
                            }
                            // Not asked yet: a moment at the start, and after each change.
                            None => None,
                        };
                        if let Some((label, tip)) = offer {
                            let update = deco::blocking_rays(ui, |ui| {
                                deco::button(
                                    ui,
                                    why_not.is_none(),
                                    egui::Button::new(egui::RichText::new(label).small()),
                                )
                            })
                            .tip(why_not.unwrap_or(tip));
                            if update.clicked() {
                                mod_asked = Some((key.clone(), ModAsk::Download));
                            }
                            // What the new version changes, where its authors say it: a GitHub
                            // mod's releases, or its forum thread (owner, 2026-12-07).
                            if let Some(page) = changes {
                                let _ = deco::blocking_rays(ui, |ui| {
                                    ui.hyperlink_to(
                                        egui::RichText::new(MOD_CHANGES).small(),
                                        page,
                                    )
                                })
                                .tip(MOD_CHANGES_TIP);
                            }
                        }
                        // The version kept beside it, back - unless that is the newest, which
                        // "Update" puts back (owner, 2026-12-11: two buttons for one thing). Not
                        // before the author is asked, so it never stands for a moment and goes.
                        let revertible = match answer {
                            None | Some(civ5vp_core::CatalogueUpdate::AvailableKept) => None,
                            Some(_) => *previous,
                        };
                        if let Some(previous) = revertible {
                            let revert = deco::blocking_rays(ui, |ui| {
                                deco::button(
                                    ui,
                                    why_not.is_none(),
                                    egui::Button::new(
                                        egui::RichText::new(format!(
                                            "{REVERT_MOD} {previous}"
                                        ))
                                        .small(),
                                    ),
                                )
                            })
                            .tip(why_not.unwrap_or(REVERT_MOD_TIP));
                            if revert.clicked() {
                                mod_asked = Some((key.clone(), ModAsk::Revert));
                            }
                        }
                    }
                    // A mod of several database files, some of which can be left out
                    // (ADR-0029).
                    if let Some(parts) = self.parts_to_choose(listed) {
                        let all = parts.parts.len();
                        let on = parts.parts.iter().filter(|part| part.on).count();
                        let caption = if on == all {
                            format!("{MOD_PARTS}: {all}")
                        } else {
                            format!("{MOD_PARTS}: {on} of {all}")
                        };
                        let open = self.mod_parts_open.contains(&listed.id);
                        let toggle = deco::detail_toggle(ui, &caption, open).tip(MOD_PARTS_TIP);
                        // Each toggle is the mod's, for a screen reader as for the eye.
                        let spoken = format!("{caption}, {}", listed.name);
                        ui.ctx().accesskit_node_builder(toggle.id, |node| {
                            node.set_label(spoken.clone());
                        });
                        parts_toggled = toggle.clicked();
                    }
                    // Out of MODS, to the system's trash, after a question (ADR-0031).
                    let why_not = self.why_no_mod_download();
                    let remove = deco::blocking_rays(ui, |ui| {
                        deco::button(
                            ui,
                            why_not.is_none(),
                            egui::Button::new(egui::RichText::new(REMOVE_MOD).small()),
                        )
                    })
                    .tip(why_not.unwrap_or(REMOVE_MOD_TIP));
                    ui.ctx().accesskit_node_builder(remove.id, |node| {
                        node.set_label(format!("{REMOVE_MOD} {}", listed.name));
                    });
                    if remove.clicked() {
                        removal_asked = Some(listed.id.clone());
                    }
                    response
                })
                .inner;
            if parts_toggled && !self.mod_parts_open.remove(&listed.id) {
                self.mod_parts_open.insert(listed.id.clone());
            }
            if response.changed() {
                self.mod_group_refused = None;
                changed = Some(match (ticked, modpack) {
                    // In a pack, what the pack can carry is the pack's to say: the offer above.
                    (true, true) => self.launch_list.tick_regardless(&picks, &listed.id),
                    (true, false) => self.launch_list.tick(&picks, &listed.id),
                    (false, _) => self.launch_list.untick(&picks, &listed.id),
                });
            }
            if let Some(why) = &why {
                note_under_mod(ui, why);
            } else if ticked {
                if self.extra_mods_scan.dll_mods().contains(&folder) {
                    note_under_mod(ui, if compiles { DLL_MOD_NOTE } else { READY_DLL_MOD_NOTE });
                }
                if let Some(taken) = older_patch.as_ref().filter(|taken| taken.folder == folder) {
                    note_under_mod(
                        ui,
                        &format!(
                            "It is made for the 64-bit patch {}, so that one is installed and \
                             not the latest.",
                            taken.release
                        ),
                    );
                }
                if self.extra_mods.breaking.iter().any(|broken| broken.name == folder) {
                    note_under_mod(ui, BREAKS_VOX_POPULI);
                }
                for note in self.extra_mods.notes.iter().filter(|n| n.name == folder) {
                    note_under_mod(ui, &note.note);
                }
            }
            // Ticked or not: which of the two the player gets is not theirs to see otherwise.
            if let Some(note) = listed.same_id_note() {
                note_under_mod(ui, &note);
            }
            if self.mod_parts_open.contains(&listed.id) {
                self.mod_parts_list(ui, listed);
            }
            if let Some((asked, removal)) = &self.mod_removal
                && *asked == listed.id
            {
                removal_answer = removal_answer.or(removal_question(ui, &listed.name, removal));
            }
        }
        if let Some((key, ask)) = mod_asked {
            self.start_mod_run(&key, ask);
        }
        if let Some(id) = removal_asked {
            let removal = match &self.resolved {
                Ok(folders) => self
                    .core
                    .mod_to_remove(folders, &self.launch_list, &id)
                    .map_err(|error| error.user_message().to_owned()),
                Err(_) => Err("The game folders are not found yet.".to_owned()),
            };
            // On Windows, shown in Explorer for the player to delete there: to the Recycle
            // Bin, or after Explorer's own question - never by the installer (ADR-0031).
            #[cfg(windows)]
            {
                self.launch_note = Some(match removal {
                    Ok(removal) if crate::reveal::select(&removal.path) => (
                        format!(
                            "\"{}\" is selected in Explorer. Delete it there, and the list \
                             here updates.",
                            removal.folder
                        ),
                        false,
                    ),
                    Ok(removal) => (
                        format!("Explorer could not be opened at \"{}\".", removal.folder),
                        true,
                    ),
                    Err(why) => (why, true),
                });
            }
            // Elsewhere, a question under the row, and then the trash. Asked again, the
            // question goes.
            #[cfg(not(windows))]
            {
                let again = self.mod_removal.as_ref().is_some_and(|(asked, _)| *asked == id);
                self.mod_removal = (!again).then_some((id, removal));
                ui.ctx().request_discard("the question under the mod");
            }
        }
        match removal_answer {
            Some(true) => {
                self.remove_asked_mod();
                ui.ctx().request_discard("the mod is gone from the list");
                return true;
            }
            Some(false) => {
                self.mod_removal = None;
                ui.ctx().request_discard("the question under the mod");
            }
            None => {}
        }
        self.save_mod_group_row(ui, &picks);
        let groups_changed = std::mem::take(&mut self.mod_groups_changed);
        let Some(picks) = changed else {
            return groups_changed;
        };
        self.launch_picks = Some(picks);
        self.launch_note = None;
        // A tick can tick or untick others, or change what the pack can carry; redraw now.
        ui.ctx().request_discard("the ticks follow each other");
        true
    }

    /// Whether the mods the installer downloaded have another version at their authors',
    /// asked now and then while there are such mods: a request for a few headers each, on a
    /// thread of its own. A preview asks nothing.
    fn poll_mod_updates(&mut self, ui: &egui::Ui) {
        if let Some(answers) = self.mod_updates_asking.take() {
            self.mod_updates = answers.into_iter().collect();
        }
        let downloaded = self.catalogue.iter().any(|entry| {
            matches!(
                entry.standing,
                civ5vp_core::CatalogueStanding::Downloaded { .. }
            )
        });
        if !downloaded
            || self.launch_stated
            || self.busy()
            || !self.mod_updates_asking.due(self.mod_updates_every)
        {
            return;
        }
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        let core = Arc::clone(&self.core);
        self.mod_updates_asking
            .start(ui.ctx(), move || core.catalogue_updates(&folders));
        // The answer is looked for when it is there, and the next asking when it is due.
        ui.ctx().request_repaint_after(self.mod_updates_every);
    }

    /// How often the mods' authors are asked for another version: for a test, which cannot
    /// wait half an hour.
    #[must_use]
    pub fn with_mod_updates_every(mut self, every: Duration) -> Self {
        self.mod_updates_every = every;
        self
    }

    /// The parts of the player's mods, kept as the mods are now: what a reading or a change
    /// finished with is taken in, and a mod whose parts are not known, or are known of a mod
    /// that has changed since, is read - every SQL, XML and Lua file of it, so on a thread of
    /// its own.
    fn poll_mod_parts(&mut self, ui: &egui::Ui) {
        if let Some(read) = self.mod_parts_reading.take() {
            for (id, of, parts) in read {
                self.mod_parts.insert(id, (of, parts));
            }
        }
        if let Some(set) = self.mod_part_setting.take() {
            let label = |file: &String| {
                set.read
                    .1
                    .parts
                    .iter()
                    .find(|part| &part.file == file)
                    .map_or_else(|| file.clone(), civ5vp_core::ModPart::label)
            };
            let mut note = match &set.outcome {
                Ok(carried) if carried.is_empty() => None,
                Ok(carried) => {
                    let names: Vec<String> = carried.iter().map(label).collect();
                    Some((
                        if set.on {
                            format!(
                                "These were ticked too, because it uses them: {}.",
                                names.join(", ")
                            )
                        } else {
                            format!(
                                "These were unticked too, because they use it: {}.",
                                names.join(", ")
                            )
                        },
                        false,
                    ))
                }
                Err(why) => Some((why.clone(), true)),
            };
            if set.outcome.is_ok() && self.install_mode == InstallMode::Modpack {
                let built = "The modpack keeps the old parts until it is built again.";
                note = Some(match note {
                    Some((said, failed)) => (format!("{said} {built}"), failed),
                    None => (built.to_owned(), false),
                });
            }
            self.mod_parts_note = note.map(|(said, failed)| (set.id.clone(), said, failed));
            self.mod_parts.insert(set.id, set.read);
            // The `.modinfo` has changed: the list, and what a pack would carry, follow.
            self.refresh_launch_list();
            self.refresh_extra_mods();
        }
        if self.launch_stated || !self.mod_parts_reading.due(Duration::ZERO) {
            return;
        }
        let wanted: Vec<(String, PartsOf, PathBuf)> = self
            .launch_list
            .own_mods()
            .filter_map(|listed| {
                let of = parts_of(listed)?;
                (self.mod_parts.get(&listed.id).map(|(known, _)| known) != Some(&of))
                    .then(|| (listed.id.clone(), of, listed.root().to_path_buf()))
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.mod_parts_reading.start(ui.ctx(), move || {
            wanted
                .into_iter()
                .map(|(id, of, root)| {
                    let parts = civ5vp_core::mod_parts(&root);
                    (id, of, parts)
                })
                .collect()
        });
    }

    /// The parts of `listed`, when they are known of the mod as it is now and there is a
    /// choice among them.
    fn parts_to_choose(&self, listed: &civ5vp_core::LaunchMod) -> Option<&civ5vp_core::ModParts> {
        let of = parts_of(listed)?;
        self.mod_parts
            .get(&listed.id)
            .filter(|(known, parts)| *known == of && parts.offers_a_choice())
            .map(|(_, parts)| parts)
    }

    /// Under a mod's line, unfolded: its parts, a tick each (ADR-0029). One that cannot be
    /// left out is greyed, with the reason under the pointer.
    fn mod_parts_list(&mut self, ui: &mut egui::Ui, listed: &civ5vp_core::LaunchMod) {
        let Some(parts) = self.parts_to_choose(listed).cloned() else {
            return;
        };
        let why_not = self.why_no_mod_download().or_else(|| {
            (!self.mod_part_setting.due(Duration::ZERO)).then_some("One moment.")
        });
        let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
        let mut asked: Option<(String, bool)> = None;
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: indent as i8,
                ..egui::Margin::ZERO
            })
            .show(ui, |ui| {
                let _ = ui
                    .label(
                        egui::RichText::new(MOD_PARTS_NOTE)
                            .small()
                            .color(theme::PARCHMENT_DIM),
                    )
                    .blocks_rays(ui);
                // Two columns for a long list, down the first and then the second.
                let columns = if parts.parts.len() > 6 { 2 } else { 1 };
                let rows = parts.parts.len().div_ceil(columns);
                ui.columns(columns, |column| {
                    for (at, part) in parts.parts.iter().enumerate() {
                        let ui = &mut column[at / rows];
                        let mut ticked = part.on;
                        let enabled = part.fixed.is_none() && why_not.is_none();
                        let response = ui
                            .add_enabled_ui(enabled, |ui| {
                                deco::checkbox(ui, &mut ticked, &part.label())
                            })
                            .inner
                            .tip_with(|| part_tip(part, why_not));
                        if response.changed() {
                            asked = Some((part.file.clone(), ticked));
                        }
                    }
                });
                if let Some((_, said, failed)) = self
                    .mod_parts_note
                    .as_ref()
                    .filter(|(id, ..)| *id == listed.id)
                {
                    let colour = if *failed { theme::EMBER } else { theme::PARCHMENT_DIM };
                    let _ = ui
                        .label(egui::RichText::new(said.as_str()).small().color(colour))
                        .blocks_rays(ui);
                }
            });
        let (Some((file, on)), Some(of)) = (asked, parts_of(listed)) else {
            return;
        };
        self.look_for_the_game();
        if self.game_running || self.game_starting() || self.busy() {
            return;
        }
        let (id, root) = (listed.id.clone(), listed.root().to_path_buf());
        self.mod_parts_note = None;
        self.mod_part_setting.start(ui.ctx(), move || {
            let outcome = civ5vp_core::set_mod_part(&root, &file, on).map_err(|error| {
                crate::log_detail(&error.log_detail());
                error.user_message()
            });
            let parts = civ5vp_core::mod_parts(&root);
            let (folder, version, ..) = of;
            let now_on = parts.parts.iter().filter(|part| part.on).count();
            PartSet {
                id,
                read: ((folder, version, now_on, parts.parts.len()), parts),
                outcome,
                on,
            }
        });
    }

    /// Why a mod of the catalogue cannot be downloaded, updated or taken back right now.
    fn why_no_mod_download(&self) -> Option<&'static str> {
        if self.game_running || self.game_starting() {
            Some("Close the game first: it is using the mods.")
        } else if self.busy() || self.writing() {
            Some("Wait for what is running to finish.")
        } else if self.resolved.is_err() {
            Some("The game folders are not found yet.")
        } else {
            None
        }
    }

    /// Move the folder of the mod the player asked to remove to the system's trash, and take
    /// it out of everything that knew it: the ticks, the parts, the list.
    fn remove_asked_mod(&mut self) {
        let Some((_, Ok(removal))) = self.mod_removal.take() else {
            return;
        };
        if let Some(why) = self.why_no_mod_download() {
            self.launch_note = Some((why.to_owned(), true));
            return;
        }
        let trash = Arc::clone(&self.trash);
        match self.core.remove_mod(&removal, |path| trash(path)) {
            Ok(()) => {
                crate::log_detail(&format!(
                    "remove: {} to the trash, with {:?}",
                    removal.folder, removal.mods
                ));
                let gone: BTreeSet<&String> = removal.mods.iter().map(|(id, _)| id).collect();
                if let Some(picks) = &mut self.launch_picks {
                    picks.retain(|id| !gone.contains(id));
                }
                for id in &gone {
                    self.mod_parts.remove(*id);
                    self.mod_parts_open.remove(*id);
                }
                self.launch_note = Some((
                    format!("\"{}\" is in the trash.", removal.folder),
                    false,
                ));
                self.refresh_launch_list();
                self.remember();
            }
            Err(error) => {
                crate::log_detail(&error.log_detail());
                self.launch_note = Some((error.user_message().to_owned(), true));
            }
        }
    }

    /// "Mods to download", folded, under the card (ADR-0028): the mods of the catalogue that
    /// are not in the MODS folder yet, a button each, under their kinds - each kind a fold of its
    /// own, remembered - and a search box over them. One that is there is in the list on the
    /// card, as every mod is. Whether it drew anything.
    fn mods_to_download(&mut self, ui: &mut egui::Ui) -> bool {
        let offered: Vec<civ5vp_core::CatalogueMod> = self
            .catalogue
            .iter()
            .filter(|entry| entry.standing == civ5vp_core::CatalogueStanding::NotDownloaded)
            .map(|entry| entry.listed.clone())
            .collect();
        if offered.is_empty() {
            return false;
        }
        let why_not = self.why_no_mod_download();
        let mut asked = None;
        let mut open = self.catalogue_open;
        let mut query = std::mem::take(&mut self.catalogue_query);
        let mut folded = self.folded_mod_kinds.clone();
        let downloaded: Vec<civ5vp_core::CatalogueMod> = self
            .catalogue
            .iter()
            .filter(|entry| entry.standing != civ5vp_core::CatalogueStanding::NotDownloaded)
            .map(|entry| entry.listed.clone())
            .collect();
        deco::sub_fold(ui, MODS_TO_DOWNLOAD, offered.len(), &mut open, |ui| {
            ui.label(
                egui::RichText::new(
                    "These are well-made, maintained mods for Vox Populi. This list grows and \
                     changes by itself. Download puts the newest version in the MODS folder: \
                     it then shows up in the list above, and the launcher checks it for \
                     updates.",
                )
                .small()
                .color(theme::PARCHMENT_DIM),
            );
            ui.add_space(6.0);
            search_box(ui, &mut query);
            let row = |ui: &mut egui::Ui, listed: &civ5vp_core::CatalogueMod, kind: bool| {
                ui.add_space(4.0);
                if catalogue_row(ui, listed, why_not, kind) {
                    asked = Some(listed.key.clone());
                }
            };
            if query.trim().is_empty() {
                let mut row = row;
                for (heading, group) in by_heading(&offered) {
                    ui.add_space(6.0);
                    let was_open = !folded.iter().any(|kind| kind.eq_ignore_ascii_case(&heading));
                    let mut kind_open = was_open;
                    deco::sub_fold(ui, &heading, group.len(), &mut kind_open, |ui| {
                        for listed in group {
                            row(ui, listed, false);
                        }
                    });
                    if kind_open != was_open {
                        folded.retain(|kind| !kind.eq_ignore_ascii_case(&heading));
                        if !kind_open {
                            folded.push(heading.clone());
                            folded.sort();
                        }
                    }
                }
            } else {
                let mut row = row;
                let found = civ5vp_core::search_catalogue(&offered, &query);
                let there = civ5vp_core::search_catalogue(&downloaded, &query);
                ui.add_space(4.0);
                let said = match (found.len(), there.is_empty()) {
                    (0, true) => format!("No mod to download matches \"{}\".", query.trim()),
                    (0, false) => String::new(),
                    (1, _) => "1 mod found.".to_owned(),
                    (n, _) => format!("{n} mods found, the closest first."),
                };
                if !said.is_empty() {
                    ui.label(egui::RichText::new(said).small().color(theme::PARCHMENT_DIM));
                }
                for listed in found {
                    row(ui, listed, true);
                }
                // A mod the search finds that is downloaded already is in the list above.
                for listed in there {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "{} is already in the MODS folder, in the list above.",
                            listed.name
                        ))
                        .small()
                        .color(theme::PARCHMENT_DIM),
                    );
                }
            }
        });
        self.catalogue_open = open;
        self.catalogue_query = query;
        if folded != self.folded_mod_kinds {
            self.folded_mod_kinds = folded;
            self.remember();
        }
        if let Some(key) = asked {
            self.start_mod_run(&key, ModAsk::Download);
        }
        true
    }

    /// A shared modpack dropped on the window is opened as if picked (ADR-0038).
    fn take_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        });
        if let Some(path) = dropped.into_iter().next() {
            self.together_open = true;
            self.start_opening_shared(&path, ctx);
        }
    }

    /// Unpack the shared modpack `zip` and take it in, on a thread of its own: its mods into
    /// MODS, and then - see [`Self::adopt`] - its choices on the page.
    fn start_opening_shared(&mut self, zip: &Path, ctx: &egui::Context) {
        let Ok(folders) = self.resolved.clone() else {
            self.shared_note = Some(("Choose the game folders first.".to_owned(), true));
            return;
        };
        if self.busy() || !self.opening_shared.due(Duration::ZERO) {
            return;
        }
        if self.game_up() {
            self.shared_note = Some((GAME_IN_THE_WAY.to_owned(), true));
            return;
        }
        self.shared_note = None;
        let core = Arc::clone(&self.core);
        let zip = zip.to_path_buf();
        let scratch = self.store.root().join("shared-modpack-opened");
        self.opening_shared.start(ctx, move || {
            let _ = std::fs::remove_dir_all(&scratch);
            // Its names first: anything but a recipe is refused before it is unpacked.
            let taken = civ5vp_sources::archive_names(&zip)
                .and_then(|names| civ5vp_core::archive_is_a_recipe(&names))
                .and_then(|()| civ5vp_sources::unpack_archive(&zip, &scratch))
                .and_then(|()| core.take_shared_modpack(&scratch, &folders));
            let _ = std::fs::remove_dir_all(&scratch);
            taken
        });
    }

    /// The page's choices made a shared modpack's, so the main button builds the same pack.
    fn adopt(&mut self, configuration: &InstallConfiguration) {
        self.source_choice = SourceChoice::GitHub;
        self.following_newest = None;
        self.show_unofficial = false;
        if let InstallationSource::UpstreamCache { version } = &configuration.source {
            match version {
                Version::Release(tag) => self.picked_version = PickedVersion::Release(tag.clone()),
                Version::LatestDevelopmentVersion => {
                    self.picked_version = PickedVersion::NewestRelease;
                }
                Version::ArbitraryRef(reference) => {
                    self.picked_version = PickedVersion::Custom;
                    self.custom_ref = reference.clone();
                }
                Version::UnofficialBuild { label, commit } => {
                    self.picked_version = PickedVersion::Unofficial {
                        label: label.clone(),
                        commit: commit.clone(),
                    };
                    self.show_unofficial = true;
                }
            }
        }
        self.flavor = configuration.flavor.clone();
        self.forty_three_civs = configuration.forty_three_civs;
        self.luajit = configuration.luajit == LuaJitEngine::LuaJit;
        self.silent_menu = configuration.menu_theme == MenuTheme::Silent;
        self.build_configuration = configuration.build_configuration;
        self.compile_dll = configuration.dll_source == DllSource::AlwaysCompile;
        self.install_mode = InstallMode::Modpack;
        self.patch64 = configuration.patch64.clone();
        // The ticks are one list, by mod ID: every mod in the shared pack's folders ticked,
        // read from MODS as it is now - the shared mods have just arrived there - and nothing
        // else, so the pack holds what the shared one held.
        self.refresh_launch_list();
        let picks: Vec<String> = self
            .launch_list
            .own_mods()
            .filter(|listed| {
                let top = listed.folder.split('/').next().unwrap_or_default();
                configuration.extra_mods.iter().any(|folder| folder == top)
            })
            .map(|listed| listed.id.clone())
            .collect();
        self.launch_picks = Some(picks);
        self.extra_mods_picked = configuration.extra_mods.clone();
        self.refresh_extra_mods();
        self.deployment = None;
        self.installed_now = None;
        self.remember();
    }

    /// The installed modpack's code, and a shared modpack packed or taken in: taken when done.
    fn poll_multiplayer(&mut self, ctx: &egui::Context) {
        if let Some(code) = self.pack_coding.take() {
            self.pack_code = code;
        }
        if self.pack_code_due
            && !self.busy()
            && self.pack_coding.due(Duration::ZERO)
            && let Ok(folders) = self.resolved.clone()
        {
            self.pack_code_due = false;
            self.pack_coding
                .start(ctx, move || civ5vp_core::modpack_code(&folders));
        }
        if let Some(shared) = self.sharing.take() {
            match &shared {
                Ok(path) => crate::log_detail(&format!("modpack shared: {}", path.display())),
                Err(error) => crate::log_detail(&format!("modpack not shared: {error}")),
            }
            self.share_result = Some(shared);
        }
        if let Some(opened) = self.opening_shared.take() {
            match opened {
                Ok(shared) => {
                    crate::log_detail(&format!(
                        "shared modpack opened: code {}, mods added {:?}",
                        shared.expected.code, shared.mods_added
                    ));
                    self.adopt(&shared.configuration);
                    let added = match shared.mods_added.len() {
                        0 => String::new(),
                        1 => " Its mod is now in the MODS folder.".to_owned(),
                        n => format!(" Its {n} mods are now in the MODS folder."),
                    };
                    let next = match &shared.dlc_difference {
                        None => format!(
                            "Now press 'Build the modpack' at the top. Your code should \
                             then be {}.",
                            shared.expected.code
                        ),
                        Some(dlc) => format!(
                            "It was built with other DLC. {} So your code will never be {}: \
                             the same code needs the same DLC.",
                            dlc_difference_words(dlc),
                            shared.expected.code
                        ),
                    };
                    self.shared_note = Some((
                        format!("Opened: the recipe's settings are now selected.{added} {next}"),
                        false,
                    ));
                    self.shared_expected = Some((shared.expected, false));
                    self.shared_dlc = shared.dlc_difference;
                    self.shared_language = shared.language_difference;
                    self.shared_map_packs = shared.map_pack_difference;
                }
                Err(error) => {
                    crate::log_detail(&format!("shared modpack not opened: {error}"));
                    self.shared_note = Some((error, true));
                }
            }
        }
    }

    /// "Multiplayer", folded (ADR-0038): the modpack's code, and a modpack shared as one file
    /// or opened from one. Whether it drew anything.
    fn multiplayer(&mut self, ui: &mut egui::Ui) -> bool {
        if self.resolved.is_err() {
            return false;
        }
        self.poll_multiplayer(ui.ctx());
        let busy = self.busy()
            || !self.sharing.due(Duration::ZERO)
            || !self.opening_shared.due(Duration::ZERO);
        let mut open = self.together_open;
        let mut share = false;
        let mut pick = false;
        deco::fold(ui, MULTIPLAYER, &mut open, |ui| {
            ui.label(
                egui::RichText::new(
                    "To play together, everyone needs the same modpack, and LuaJIT. Press \
                     'Share this modpack's recipe' to save how it is built as one file, your \
                     mods included. Friends press 'Open a modpack recipe' (or drop the file on \
                     this window), then 'Build the modpack'. When everyone sees the same code \
                     and the same LuaJIT below, everyone has the same game.",
                )
                .small()
                .color(theme::PARCHMENT_DIM),
            );
            ui.add_space(4.0);
            let (line, colour) = match &self.pack_code {
                Some(code) => (
                    format!(
                        "Modpack code: {}{}{}{}",
                        code.code,
                        bits_words(code.sixty_four),
                        lua_words(code.lua.as_ref()),
                        language_words(code.language.as_deref())
                    ),
                    theme::GOLD_BRIGHT,
                ),
                None if !self.pack_coding.due(Duration::ZERO) => {
                    ("Working out the code…".to_owned(), theme::PARCHMENT_DIM)
                }
                None => ("No modpack is built.".to_owned(), theme::PARCHMENT_DIM),
            };
            let _ = ui
                .label(egui::RichText::new(line).color(colour))
                .blocks_rays(ui);
            // Multiplayer is played with LuaJIT (owner, 2026-12-12), said where the code is.
            if let Some(code) = &self.pack_code
                && code.lua == Some(civ5vp_core::GameLua::Stock)
            {
                let _ = ui
                    .label(egui::RichText::new(STOCK_LUA_IN_MULTIPLAYER).color(theme::EMBER))
                    .blocks_rays(ui);
            }
            if let (Some((expected, _)), Some(code)) = (&self.shared_expected, &self.pack_code)
                && let Some(words) = lua_difference_words(expected.lua.as_ref(), code.lua.as_ref())
            {
                let _ = ui
                    .label(egui::RichText::new(words).color(theme::EMBER))
                    .blocks_rays(ui);
            }
            if let (Some((expected, built)), Some(code)) =
                (&self.shared_expected, &self.pack_code)
            {
                if expected.code == code.code {
                    let _ = ui
                        .label(
                            egui::RichText::new("It matches the recipe's code.")
                                .color(theme::LAUREL),
                        )
                        .blocks_rays(ui);
                } else if let Some(dlc) = &self.shared_dlc {
                    let _ = ui
                        .label(
                            egui::RichText::new(format!(
                                "It does not match the recipe's code ({}): the DLC differ. {}",
                                expected.code,
                                dlc_difference_words(dlc)
                            ))
                            .color(theme::EMBER),
                        )
                        .blocks_rays(ui);
                } else if let (Some(theirs), Some(ours)) = (expected.sixty_four, code.sixty_four)
                    && theirs != ours
                    && *built
                {
                    // The difference that matters most, said first: 32-bit and 64-bit players
                    // desync (owner, 2026-12-07), and the files that differ would only name
                    // the patch's.
                    let bits = |on: bool| if on { "64-bit" } else { "32-bit" };
                    let _ = ui
                        .label(
                            egui::RichText::new(format!(
                                "It does not match the recipe's code ({}): its modpack runs \
                                 the game in {}, yours in {}. Players in 32-bit and 64-bit desync, \
                                 so everyone needs the same: select {} under 'Vox Populi' \
                                 and press 'Build the modpack' again.",
                                expected.code,
                                bits(theirs),
                                bits(ours),
                                bits(theirs)
                            ))
                            .color(theme::EMBER),
                        )
                        .blocks_rays(ui);
                } else if *built && !self.busy() && self.pack_coding.due(Duration::ZERO) {
                    let differ = civ5vp_core::differing_files(expected, code);
                    let shown: Vec<&str> = differ.iter().take(5).map(String::as_str).collect();
                    let _ = ui
                        .label(
                            egui::RichText::new(format!(
                                "It does not match the recipe's code ({}). These files \
                                 differ: {}{}",
                                expected.code,
                                shown.join(", "),
                                if differ.len() > shown.len() {
                                    format!(" and {} more", differ.len() - shown.len())
                                } else {
                                    String::new()
                                }
                            ))
                            .color(theme::EMBER),
                        )
                        .blocks_rays(ui);
                }
            }
            if let Some(map_packs) = &self.shared_map_packs {
                let _ = ui
                    .label(
                        egui::RichText::new(format!(
                            "The map packs differ: {} The code does not depend on them, but \
                             pick a map all of you have.",
                            dlc_difference_words(map_packs)
                        ))
                        .small()
                        .color(theme::PARCHMENT_DIM),
                    )
                    .blocks_rays(ui);
            }
            if let Some((theirs, ours)) = &self.shared_language {
                let _ = ui
                    .label(
                        egui::RichText::new(format!(
                            "The recipe's game is in {}, yours in {}. This rarely matters: the \
                             code leaves the game's text out, and games in different languages \
                             play together.",
                            civ5vp_core::language_name(theirs),
                            civ5vp_core::language_name(ours)
                        ))
                        .small()
                        .color(theme::PARCHMENT_DIM),
                    )
                    .blocks_rays(ui);
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                share = deco::button(
                    ui,
                    !busy && self.pack_code.is_some(),
                    egui::Button::new(SHARE_MODPACK),
                )
                .tip_when_disabled(if busy {
                    "Wait for this to finish."
                } else {
                    "Press 'Build the modpack' first."
                })
                .clicked();
                pick = deco::button(ui, !busy, egui::Button::new(OPEN_SHARED_MODPACK))
                    .tip_when_disabled("Wait for this to finish.")
                    .clicked();
            });
            if !self.sharing.due(Duration::ZERO) {
                let _ = ui
                    .label(
                        egui::RichText::new("Packing the recipe…").color(theme::PARCHMENT_DIM),
                    )
                    .blocks_rays(ui);
            } else if !self.opening_shared.due(Duration::ZERO) {
                let _ = ui
                    .label(
                        egui::RichText::new("Opening the recipe…")
                            .color(theme::PARCHMENT_DIM),
                    )
                    .blocks_rays(ui);
            }
            match &self.share_result {
                Some(Ok(path)) => {
                    let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
                    let _ = ui
                        .label(
                            egui::RichText::new(format!(
                                "The recipe is saved as {} ({}). Send this file to your friends.",
                                path.display(),
                                human_size(size)
                            ))
                            .color(theme::LAUREL),
                        )
                        .blocks_rays(ui);
                    if deco::button(ui, true, egui::Button::new("Show the file")).clicked() {
                        crate::reveal::file(path);
                    }
                }
                Some(Err(error)) => {
                    let _ = ui
                        .label(egui::RichText::new(error.as_str()).color(theme::EMBER))
                        .blocks_rays(ui);
                }
                None => {}
            }
            // The note after opening a recipe says what to do next; once the built code
            // matches the recipe's, that is done and "It matches the recipe's code." says so.
            let matched = matches!(
                (&self.shared_expected, &self.pack_code),
                (Some((expected, _)), Some(code)) if expected.code == code.code
            );
            if let Some((note, failed)) =
                self.shared_note.as_ref().filter(|(_, failed)| *failed || !matched)
            {
                let colour = if *failed { theme::EMBER } else { theme::LAUREL };
                let _ = ui
                    .label(egui::RichText::new(note.as_str()).color(colour))
                    .blocks_rays(ui);
            }
        });
        self.together_open = open;
        if share {
            self.start_sharing(ui.ctx());
        }
        if pick {
            self.open_browser(BrowseField::SharedModpack);
        }
        true
    }

    /// Pack the installed modpack as a shared one, into the installer's data folder.
    fn start_sharing(&mut self, ctx: &egui::Context) {
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        self.share_result = None;
        let core = Arc::clone(&self.core);
        let folder = self.store.root().join("shared-modpacks");
        let code = self
            .pack_code
            .as_ref()
            .map(|code| code.code.clone())
            .unwrap_or_default();
        self.sharing.start(ctx, move || {
            let parts = core.share_modpack(&folders)?;
            std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
            let path = folder.join(format!("Vox Populi modpack recipe {code}.zip"));
            crate::report_zip::write(&parts, &path).map_err(|error| error.to_string())?;
            Ok(path)
        });
    }

    /// Whether the game has crashed since the player was last told, and whether it logs for a
    /// report: read from the disk when the game is first looked for and when it closes.
    fn read_game_reports(&mut self) {
        let Ok(folders) = &self.resolved else {
            return;
        };
        self.new_crash = self.core.new_crash(folders);
        self.bug_logging = civ5vp_core::bug_logging(folders);
        if let Some(crash) = &self.new_crash {
            crate::log_detail(&format!("the game crashed: {}", crash.dump));
        }
    }

    /// Pack a bug report on a thread of its own, into the installer's data folder.
    fn start_report(&mut self, ui: &egui::Ui) {
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        if !self.report_making.due(Duration::ZERO) {
            return;
        }
        if let Some(crash) = self.new_crash.take() {
            self.core.crash_noted(&crash.dump);
        }
        self.report_open = true;
        self.report_result = None;
        let core = Arc::clone(&self.core);
        let folder = self.store.root().join("bug-reports");
        let about = format!(
            "Made by Vox Populi Launcher {} on {}{}.\nMade at {}.",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            if cfg!(unix) {
                " (the game runs under Proton)"
            } else {
                ""
            },
            jiff::Zoned::now().strftime("%Y-%m-%d %H:%M %Z"),
        );
        self.report_making.start(ui.ctx(), move || {
            std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
            let path = folder.join(format!(
                "VP bug report {}.zip",
                jiff::Zoned::now().strftime("%Y-%m-%d %H-%M-%S")
            ));
            let packed = core.pack_bug_report(
                &folders,
                &about,
                crate::log_file(),
                civ5vp_core::BUG_REPORT_LIMIT,
                &mut |parts| crate::report_zip::pack(parts, &path),
            );
            // Each attempt writes over the one before: one that failed after a zip over the
            // limit was written - a full disk - would leave that zip while the page says no
            // report was made.
            if packed.is_err() {
                let _ = std::fs::remove_file(&path);
            }
            Ok((path, packed?))
        });
    }

    /// The game crashed and the player has not been told: one line under the card, with the
    /// report a click away (ADR-0037).
    fn crash_note(&mut self, ui: &mut egui::Ui) {
        let Some(crash) = &self.new_crash else {
            return;
        };
        if self.game_running || self.busy() {
            return;
        }
        let when = jiff::Timestamp::try_from(crash.when).map_or_else(
            |_| String::new(),
            |stamp| {
                stamp
                    .to_zoned(jiff::tz::TimeZone::system())
                    .strftime(" on %Y-%m-%d at %H:%M")
                    .to_string()
            },
        );
        let dump = crash.dump.clone();
        let mut report = false;
        let mut dismiss = false;
        ui.vertical_centered(|ui| {
            let _ = ui
                .label(
                    egui::RichText::new(format!(
                        "The game crashed{when}. A bug report helps the Vox Populi developers \
                         find out why."
                    ))
                    .color(theme::EMBER),
                )
                .blocks_rays(ui);
            ui.horizontal(|ui| {
                report = deco::button(ui, true, egui::Button::new(MAKE_BUG_REPORT)).clicked();
                dismiss = deco::button(ui, true, egui::Button::new("Not now")).clicked();
            });
        });
        if report {
            self.start_report(ui);
        } else if dismiss {
            self.core.crash_noted(&dump);
            self.new_crash = None;
        }
    }

    /// "Report a bug", folded (ADR-0037): the game's logging as Vox Populi asks for it, and one
    /// button that packs everything its bug reports ask for. Whether it drew anything.
    fn report_a_bug(&mut self, ui: &mut egui::Ui) -> bool {
        let Ok(folders) = self.resolved.clone() else {
            return false;
        };
        if let Some(made) = self.report_making.take() {
            self.report_result = Some(match made {
                Ok((path, packed)) => {
                    crate::log_detail(&format!(
                        "bug report: {}, {} bytes, made {} time(s){}{}",
                        path.display(),
                        packed.size,
                        packed.attempts,
                        if packed.fits { "" } else { ", larger than GitHub takes" },
                        if packed.unreadable.is_empty() {
                            String::new()
                        } else {
                            let unreadable: Vec<String> = packed
                                .unreadable
                                .iter()
                                .map(|(name, reason)| format!("{name}: {reason}"))
                                .collect();
                            format!(", left out: {}", unreadable.join("; "))
                        }
                    ));
                    Ok((path, packed))
                }
                Err(error) => {
                    crate::log_detail(&format!("bug report not made: {error}"));
                    Err(error)
                }
            });
        }
        let making = !self.report_making.due(Duration::ZERO);
        let mut open = self.report_open;
        let mut make = false;
        let mut switch = None;
        deco::fold(ui, REPORT_A_BUG, &mut open, |ui| {
            ui.label(
                egui::RichText::new(
                    format!(
                        "To fix a bug, its developers need the game logs, a save from the turn \
                         before it, and after a crash, the crash files. This packs them into \
                         one zip, with what is installed, to attach to an issue on GitHub: a \
                         problem with the launcher - installing, building the modpack, or mods \
                         that behave otherwise than without it - goes to '{LAUNCHER_ISSUES}', \
                         a bug in Vox Populi itself to '{VOX_POPULI_ISSUES}'. Both links are \
                         below."
                    ),
                )
                .small()
                .color(theme::PARCHMENT_DIM),
            );
            ui.add_space(4.0);
            let running = self.game_up();
            let mut on = self.bug_logging == Some(true);
            let logging = ui
                .add_enabled_ui(self.bug_logging.is_some() && !running, |ui| {
                    deco::checkbox(ui, &mut on, BUG_LOGGING)
                })
                .inner
                .tip(if running {
                    "Close the game first: it overwrites its settings when it closes."
                } else if self.bug_logging.is_none() {
                    "Start the game once first: that creates its settings."
                } else {
                    "Turns on the logs Vox Populi asks for, and an autosave every turn. Turn it \
                     on before the bug happens: the logs only cover the time it is on. They \
                     slow late turns a little and grow large, so turn it off when you are done."
                });
            if logging.changed() {
                switch = Some(on);
            }
            if let Some(note) = &self.bug_logging_note {
                let _ = ui
                    .label(egui::RichText::new(note.as_str()).small().color(theme::EMBER))
                    .blocks_rays(ui);
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                make = deco::button(ui, !making, egui::Button::new(MAKE_BUG_REPORT))
                    .tip_when_disabled("Packing the report…")
                    .clicked();
                ui.hyperlink_to(LAUNCHER_ISSUES, civ5vp_core::LAUNCHER_ISSUES_URL);
                ui.hyperlink_to(VOX_POPULI_ISSUES, civ5vp_core::VP_ISSUES_URL);
            });
            match &self.report_result {
                _ if making => {
                    let _ = ui
                        .label(
                            egui::RichText::new("Packing the report…").color(theme::PARCHMENT_DIM),
                        )
                        .blocks_rays(ui);
                }
                Some(Ok((path, packed))) => {
                    // In decimal megabytes, rounded up, as the limit is said: a report over it
                    // never reads as less than it.
                    let made = format!(
                        "The report is in {} ({})",
                        path.display(),
                        civ5vp_core::megabytes(packed.size)
                    );
                    let places = format!(
                        "in '{LAUNCHER_ISSUES}' for a problem with the launcher, in \
                         '{VOX_POPULI_ISSUES}' for a bug in Vox Populi"
                    );
                    let (said, colour) = if packed.fits {
                        (
                            format!(
                                "{made}. Attach it to a new issue - {places} - and say there \
                                 what happened. Note that it contains file paths with your user \
                                 name in them."
                            ),
                            theme::LAUREL,
                        )
                    } else {
                        (
                            format!(
                                "{made}: over the {} a report can have to be attached on \
                                 GitHub, though it holds only what a bug report needs. Make a \
                                 new issue without it - {places} - and say there what happened. \
                                 Then upload the zip to a file host such as Google Drive or \
                                 Dropbox, and send its link in a private message on the \
                                 CivFanatics forums to the developer who answers. Note that it \
                                 contains file paths with your user name in them.",
                                civ5vp_core::megabytes(civ5vp_core::BUG_REPORT_LIMIT)
                            ),
                            theme::EMBER,
                        )
                    };
                    let _ = ui
                        .label(egui::RichText::new(said).color(colour))
                        .blocks_rays(ui);
                    if deco::button(ui, true, egui::Button::new("Show the report")).clicked() {
                        crate::reveal::file(path);
                    }
                }
                Some(Err(error)) => {
                    let _ = ui
                        .label(
                            egui::RichText::new(format!("The report could not be made: {error}"))
                                .color(theme::EMBER),
                        )
                        .blocks_rays(ui);
                }
                None => {}
            }
        });
        self.report_open = open;
        if let Some(on) = switch {
            self.look_for_the_game();
            if self.game_up() {
                self.bug_logging_note = Some(
                    "Close the game first: it overwrites its settings when it closes.".to_owned(),
                );
            } else {
                match civ5vp_core::set_bug_logging(&folders, on) {
                    Ok(()) => {
                        let now = if on { "on" } else { "off" };
                        crate::log_detail(&format!("bug logging {now}"));
                        self.bug_logging_note = None;
                    }
                    Err(error) => self.bug_logging_note = Some(error),
                }
                self.bug_logging = civ5vp_core::bug_logging(&folders);
            }
        }
        if make {
            self.start_report(ui);
        }
        true
    }

    /// Download the catalogue's mod `key` into the MODS folder, or take its last update
    /// back: on a thread, with the bar and the steps an install has. Not under a running
    /// game, which has its mods open.
    fn start_mod_run(&mut self, key: &str, ask: ModAsk) {
        self.look_for_the_game();
        if self.game_running || self.game_starting() || self.busy() {
            return;
        }
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        let (progress_sender, progress) = channel();
        let (result_sender, result) = channel();
        let core = Arc::clone(&self.core);
        let cancel = (ask == ModAsk::Download).then(civ5vp_core::CancelToken::default);
        let token = cancel.clone();
        let key = key.to_owned();
        let name = self
            .catalogue
            .iter()
            .find(|entry| entry.listed.key == key)
            .map_or_else(|| key.clone(), |entry| entry.listed.name.clone());
        std::thread::spawn(move || {
            let reporter = ProgressReporter::to_channel(progress_sender);
            let reporter = match token {
                Some(token) => reporter.cancellable(token),
                None => reporter,
            };
            let finished = match ask {
                ModAsk::Download => core
                    .download_catalogue_mod(&key, &folders, &reporter)
                    .map(|outcome| {
                        let (said, warning) = mod_outcome_said(&outcome);
                        let replaced =
                            matches!(outcome, civ5vp_core::CatalogueOutcome::Updated { .. });
                        (said, warning, replaced)
                    }),
                ModAsk::Revert => core.revert_catalogue_mod(&key, &folders).map(|(now, was)| {
                    (
                        format!(
                            "{name} is back at version {now}. Version {was} is kept: Update \
                             brings the newest again."
                        ),
                        false,
                        true,
                    )
                }),
            };
            let _ = result_sender.send(finished.map(|(said, warning, replaced)| Finished::Mod {
                said,
                warning,
                replaced,
            }));
        });

        self.activity.clear();
        self.cancelled = false;
        self.launch_note = None;
        self.status = Status::Downloading;
        self.running = Some(RunningInstall {
            progress,
            result,
            started: std::time::Instant::now(),
            cancel,
            timed: None,
            stage: None,
        });
    }

    /// Everything a player rarely needs: the Version, the options, the folders, Uninstall,
    /// the installer's storage. Folded until asked for.
    fn more_options(&mut self, ui: &mut egui::Ui) {
        let mut chosen = false;
        let mut open = self.more_open;
        deco::fold(ui, "More options", &mut open, |ui| {
            if self.source_choice == SourceChoice::GitHub {
                ui.add_enabled_ui(self.flavor.includes_community_patch(), |ui| {
                    ui.label(egui::RichText::new("Which version").color(theme::GOLD_BRIGHT));
                    chosen |= crate::motion::morph(ui, "version", |ui| self.version_picker(ui));
                    crate::motion::morph(ui, "save-compatibility", |ui| {
                        self.save_compatibility_banner(ui);
                    });
                });
                ui.add_space(6.0);
                if crate::motion::morph(ui, "patch64-release", |ui| self.patch64_release_picker(ui))
                {
                    chosen = true;
                }
            }
            ui.label(egui::RichText::new("Options").color(theme::GOLD_BRIGHT));
            chosen |= self.game_options(ui);
            chosen |= self.start_option(ui);
            ui.add_space(6.0);
            if self.resolved.is_ok() {
                self.game_folders_panel(ui);
                ui.add_space(6.0);
            }
            let busy = self.busy();
            ui.horizontal(|ui| {
                let in_the_way = self.game_in_the_way();
                if deco::button(
                    ui,
                    self.can_install() && !in_the_way,
                    egui::Button::new("Install again"),
                )
                .tip(if in_the_way {
                    GAME_IN_THE_WAY
                } else {
                    "Installs what is selected above again, as it is."
                })
                .clicked()
                {
                    self.start_install();
                }
                // Uninstall, from a checkout too: there is nothing to hot-reload in it.
                let game_up = self.game_running || self.game_starting();
                if deco::button(
                    ui,
                    !busy && !self.writing() && !game_up,
                    egui::Button::new("Uninstall"),
                )
                    .tip(if game_up {
                        GAME_IN_THE_WAY
                    } else {
                        "Removes everything the installer put in the game."
                    })
                    .clicked()
                {
                    self.start_uninstall();
                }
                if deco::button(
                    ui,
                    !busy && !self.writing() && !game_up && self.resolved.is_ok(),
                    egui::Button::new(CLEAR_CACHE),
                )
                .tip(if game_up {
                    GAME_IN_THE_WAY
                } else if self.launch_list.modpack_deployed() {
                    CLEAR_CACHE_TIP_MODPACK
                } else {
                    CLEAR_CACHE_TIP
                })
                .clicked()
                {
                    self.clear_cache();
                }
            });
            if let Some((note, failed)) = &self.cache_note {
                let colour = if *failed { theme::EMBER } else { theme::LAUREL };
                ui.label(egui::RichText::new(note.as_str()).color(colour));
            }
            ui.add_space(6.0);
            self.menu_entry_row(ui, false);
            ui.add_space(6.0);
            self.storage_section(ui);
        });
        self.more_open = open;
        if chosen {
            // The card above says what the choice costs and what the button does: draw it
            // again now rather than when the mouse next moves.
            ui.ctx().request_discard("the card follows the options");
            if self.resolved.is_ok() {
                self.remember();
            }
        }
    }

    /// The four options, each a file the game owns or a variant of the DLL. Returns whether
    /// one changed.
    fn game_options(&mut self, ui: &mut egui::Ui) -> bool {
        let mut chosen = false;
        // 43 Civs is legal with every Flavor that has the Community Patch, with or without
        // EUI. Without it there is no Built DLL for 43 Civs to change, so it is greyed out -
        // keeping its tick for when a Flavor that has one comes back.
        let mut enabled = self.forty_three_civs == FortyThreeCivs::Enabled;
        let forty_three = ui
            .add_enabled_ui(self.flavor.includes_community_patch(), |ui| {
                deco::checkbox(
                    ui,
                    &mut enabled,
                    "43 Civs - room for 43 civilizations on a map",
                )
                .tip(
                    "Installs a DLL and a setup screen that allow 43 civilizations. It needs \
                     the Community Patch.",
                )
            })
            .inner;
        if forty_three.changed() {
            self.forty_three_civs = if enabled {
                FortyThreeCivs::Enabled
            } else {
                FortyThreeCivs::Disabled
            };
            chosen = true;
        }
        // The Lua engine. LuaJIT is the default and the original engine of the game is for
        // troubleshooting (owner, 2026-12-13): it tells whether a problem comes from LuaJIT,
        // and a player on it desyncs with players on LuaJIT - said in sight under the box,
        // brighter while it is ticked. The hover text also says what LuaJIT does *not* do:
        // ADR-0006 measured the claim, and Vox Populi's AI turn time is native C++ that no
        // Lua engine can speed up.
        let mut original = !self.luajit;
        let engine = deco::checkbox(ui, &mut original, ORIGINAL_LUA).tip(
            "Puts back the Lua engine the game came with, in place of LuaJIT. LuaJIT makes \
                 map generation and the interface faster and computes the same on Windows \
                 and Linux; AI turns run in C++ and are the same with both. LuaJIT is put \
                 back if you untick this. Uninstalling puts the original engine back.",
        );
        if engine.changed() {
            self.luajit = !original;
            chosen = true;
        }
        ui.label(
            egui::RichText::new(ORIGINAL_LUA_FOR_TROUBLESHOOTING)
                .small()
                .color(if original { theme::EMBER } else { theme::PARCHMENT_DIM }),
        );
        // The second file the game owns. Same promise as the engine above - saved, and put
        // back when the box is cleared - and the hover text names the one theme it touches,
        // because "the main menu music" is four different files in this game and silencing
        // the wrong one would look like the option did nothing.
        let theme = deco::checkbox(ui, &mut self.silent_menu, "Silence the main menu music")
            .tip(
                "Silences the Brave New World main menu theme, which is the one that plays \
                 with Vox Populi. The original file is kept, and put back if you untick this \
                 or uninstall.",
            );
        if theme.changed() {
            chosen = true;
        }
        chosen
    }

    /// How Play starts the game directly, or `None` for through Steam: only when the player
    /// chose it, and the Core can say how (ADR-0043). Says in the log why not.
    fn direct_start(&self, folders: &GameFolders) -> Option<civ5vp_core::DirectLaunch> {
        if !self.start_directly {
            crate::log_detail(&format!(
                "launch: through Steam, as '{START_THROUGH_STEAM}' is ticked"
            ));
            return None;
        }
        match civ5vp_core::direct_launch(folders, &self.locations, (self.launcher.steam_running)())
        {
            Ok(plan) => match civ5vp_core::ensure_steam_app_id(folders) {
                Ok(wrote) => {
                    if wrote {
                        crate::log_detail(&format!(
                            "launch: wrote {} beside the game's EXE",
                            civ5vp_core::STEAM_APP_ID_FILE
                        ));
                    }
                    Some(plan)
                }
                Err(error) => {
                    crate::log_detail(&format!("launch: through Steam: {error}"));
                    None
                }
            },
            Err(why) => {
                crate::log_detail(&format!("launch: through Steam: {why}"));
                None
            }
        }
    }

    /// How Play starts the game: through Steam, as Steam's own Play does, unless the player
    /// unticks it (owner, 2026-12-09). Returns whether it changed.
    fn start_option(&mut self, ui: &mut egui::Ui) -> bool {
        let mut through_steam = !self.start_directly;
        let changed = deco::checkbox(ui, &mut through_steam, START_THROUGH_STEAM)
            .tip(START_THROUGH_STEAM_TIP)
            .changed();
        if changed {
            self.start_directly = !through_steam;
        }
        changed
    }

    /// The game's two folders, as detected or chosen, and the three the Core works out from
    /// them. Out on the page when they need choosing; under More options when they do not.
    fn game_folders_panel(&mut self, ui: &mut egui::Ui) {
        let mut edited = false;
        let mut browse = None;
        deco::panel(ui, Some("Game folders"), |ui| {
            // The two folders the installer detects and the player can correct. The three
            // Deployment targets are not editable, because they are not separate choices:
            // the Core derives them from these two.
            let game = folder_field(ui, GAME_FOLDER_CAPTION, &mut self.game_folder);
            let documents = folder_field(ui, DOCUMENTS_CAPTION, &mut self.documents_folder);
            edited |= game.edited | documents.edited;
            if game.browse {
                browse = Some(BrowseField::GameInstallation);
            }
            if documents.browse {
                browse = Some(BrowseField::Documents);
            }
            if game.open {
                crate::reveal::folder(Path::new(self.game_folder.trim()));
            }
            if documents.open {
                crate::reveal::folder(Path::new(self.documents_folder.trim()));
            }
            ui.add_space(6.0);
            if let Ok(folders) = &self.resolved {
                deco::hairline(ui);
                for (label, path) in [
                    ("MODS folder", &folders.mods),
                    ("Text folder", &folders.text),
                    ("DLC folder", &folders.dlc),
                ] {
                    // Shortened on screen, whole everywhere it can be read in full.
                    let full = format!("{label}: {}", path.display());
                    let line = ui
                        .label(
                            egui::RichText::new(format!("{label}: {}", elided_path(path)))
                                .small()
                                .color(theme::PARCHMENT_DIM),
                        )
                        .tip(&full);
                    ui.ctx().accesskit_node_builder(line.id, |node| {
                        node.set_label(full.clone());
                    });
                }
            }
            if let Err(explanation) = &self.resolved {
                let explanation = explanation.clone();
                ui.add_space(4.0);
                deco::notice(ui, theme::EMBER, |ui| {
                    ui.label(&explanation);
                    self.support_buttons(ui, &explanation, None);
                });
            }
        });
        if edited {
            self.folders_changed();
            // What the folders say is drawn above and inside this panel: again, now.
            ui.ctx().request_discard("the page follows the folders");
        }
        if let Some(field) = browse {
            self.open_browser(field);
        }
    }

    /// For mod developers: install from your own Vox Populi checkout, check it, build
    /// a Debug DLL. Folded unless in use.
    fn developer_section(&mut self, ui: &mut egui::Ui) {
        let mut chosen = false;
        let mut browse = false;
        let mut check = false;
        let mut open = self.developer_open;
        deco::fold(ui, "For mod developers", &mut open, |ui| {
            let mut own = self.source_choice == SourceChoice::OwnCheckout;
            if deco::checkbox(
                ui,
                &mut own,
                "Install from a Vox Populi checkout on this computer",
            )
            .tip(
                "Installs a Vox Populi repository folder exactly as it is, uncommitted \
                 changes included, instead of downloading a version. The DLL is built from it.",
            )
            .changed()
            {
                self.source_choice = if own {
                    SourceChoice::OwnCheckout
                } else {
                    SourceChoice::GitHub
                };
                chosen = true;
            }
            crate::motion::reveal(ui, "checkout", own, |ui| {
                ui.add_space(4.0);
                let row = folder_field(ui, CHECKOUT_CAPTION, &mut self.source_folder);
                chosen |= row.edited;
                browse = row.browse;
                if row.open {
                    crate::reveal::folder(Path::new(self.source_folder.trim()));
                }
                self.checkout_ref_line(ui);
                ui.add_space(4.0);
                if self.dev_mode() {
                    let mut debug = self.build_configuration == BuildConfiguration::Debug;
                    if deco::checkbox(ui, &mut debug, "Debug build - for stepping through the DLL")
                        .tip(
                            "Builds the DLL unoptimised, with full debug information, to step \
                             through in a debugger. The game runs slower with it.",
                        )
                        .changed()
                    {
                        self.build_configuration = if debug {
                            BuildConfiguration::Debug
                        } else {
                            BuildConfiguration::Release
                        };
                        chosen = true;
                    }
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let enabled = !self.busy() && !self.source_folder.trim().is_empty();
                    let why = match self.status {
                        Status::Installing => "Wait for the install to finish.",
                        Status::Downloading => "Wait for the download to finish.",
                        Status::Checking => "A check is already running.",
                        _ => "Choose the checkout folder first.",
                    };
                    if deco::button(
                        ui,
                        enabled && self.can_install(),
                        egui::Button::new("Install from the checkout"),
                    )
                    .tip_when_disabled(why)
                    .clicked()
                    {
                        self.start_install();
                    }
                    if deco::button(ui, enabled, egui::Button::new("Check this checkout"))
                        .tip_when_disabled(why)
                        .clicked()
                    {
                        check = true;
                    }
                });
                ui.label(
                    egui::RichText::new(
                        "Check runs the database check of the game, and compares each .modinfo \
                         with its .civ5proj. It changes nothing.",
                    )
                    .small()
                    .color(theme::PARCHMENT_DIM),
                );
                if let Status::Checked(report) = &self.status {
                    ui.add_space(6.0);
                    let colour = if report.is_clean() {
                        theme::LAUREL
                    } else {
                        theme::GOLD_BRIGHT
                    };
                    let shown = ui.label(egui::RichText::new(self.status_line()).color(colour));
                    if std::mem::take(&mut self.reveal_result) {
                        shown.scroll_to_me(Some(egui::Align::TOP));
                    }
                    ui.add_space(4.0);
                    check_report(ui, report);
                }
            });
            ui.add_space(8.0);
            self.game_cache_check(ui);
        });
        self.developer_open = open;
        if chosen {
            ui.ctx().request_discard("the card follows the source");
            if self.resolved.is_ok() {
                self.remember();
            }
        }
        if browse {
            self.open_browser(BrowseField::DevCheckout);
        }
        if check {
            self.start_check();
        }
    }

    /// The Core's word on what is installed against what is chosen, asked again when the
    /// choice changes and every few seconds - a player can remove files by hand.
    fn deployment_state(&mut self) -> civ5vp_core::DeploymentState {
        if let Some(stated) = &self.deployment_stated {
            return stated.clone();
        }
        let configuration = self.configuration();
        let fresh = self
            .deployment
            .as_ref()
            .is_some_and(|(asked, _, when)| *asked == configuration && when.elapsed() < GAME_POLL);
        if !fresh {
            let state = match &self.resolved {
                Ok(folders) => {
                    self.core
                        .deployment_state_with(&configuration, folders, self.patch64_catalog())
                }
                Err(_) => civ5vp_core::DeploymentState::NotInstalled,
            };
            self.deployment = Some((configuration, state, Instant::now()));
        }
        self.deployment.as_ref().map_or(
            civ5vp_core::DeploymentState::NotInstalled,
            |(_, state, _)| state.clone(),
        )
    }

    /// Show a [`egui::ScrollArea`] whose wheel events stop at its own edge.
    ///
    /// egui hands a wheel event to the nearest scroll area under the pointer, but only *consumes*
    /// it when that area can actually move - `scroll_area.rs` clears the delta inside
    /// `if scrolling_up || scrolling_down`. At either end of a nested area nothing is consumed,
    /// the leftover falls through to the page behind, and the whole window lurches. Zeroing the
    /// delta here makes the boundary a wall: which area scrolls is decided by where the pointer
    /// is, not by how much room this one happened to have left.
    ///
    /// Only while the area has something to scroll. An area whose content fits is not a scrolling
    /// space at all, and swallowing the wheel over it would turn it into a dead patch of the page.
    fn keeping_the_wheel_inside<R>(
        ui: &mut egui::Ui,
        area: egui::ScrollArea,
        add_contents: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        let output = deco::gold_bars(ui, |ui, bars| {
            area.show(ui, |ui| {
                bars.inside(ui);
                add_contents(ui)
            })
        });
        let has_room_to_scroll = output.content_size.y > output.inner_rect.height();
        if has_room_to_scroll && ui.rect_contains_pointer(output.inner_rect) {
            ui.input_mut(|input| input.smooth_scroll_delta = egui::Vec2::ZERO);
        }
        output.inner
    }

    /// Note what the game's last start left in its cache, if that is not noted yet. Never
    /// while the game runs: it is writing the files.
    /// On a thread of its own: reading both databases takes a moment. What it found is taken
    /// in by the next poll.
    fn note_game_cache(&mut self) {
        if self.game_running || !self.cache_noting.due(Duration::ZERO) {
            return;
        }
        if let (Ok(folders), Some(ctx)) = (&self.resolved, &self.drawn_on) {
            let core = Arc::clone(&self.core);
            let folders = folders.clone();
            self.cache_noting
                .start(ctx, move || core.note_game_cache(&folders));
        }
    }

    /// In the developers' section (owner, 2026-12-01, a request from the thread): whether the
    /// game built the same two databases at its last start as at the start before. A cache
    /// that comes out differently from the same install is a find; one that does not rules
    /// the cache out.
    fn game_cache_check(&mut self, ui: &mut egui::Ui) {
        use civ5vp_core::{CacheComparison, CacheStarts};
        // An install empties the cache and a start fills it: looked at again every few
        // seconds while this is on screen.
        if !self.game_running
            && self
                .cache_starts
                .is_none_or(|(looked, _)| looked.elapsed() >= GAME_POLL)
            && self.cache_noting.due(GAME_POLL)
        {
            self.note_game_cache();
        }
        let starts = self.cache_starts.map(|(_, starts)| starts);
        let why_not = if self.game_running {
            Some("Close the game first: it is still writing its cache.")
        } else if self.busy() {
            Some("Wait for the install to finish.")
        } else {
            match starts {
                Some(CacheStarts::Two) => None,
                Some(CacheStarts::One) => Some(
                    "The game has started once since the last install. Start it once more, \
                     so there are two starts to compare.",
                ),
                Some(CacheStarts::NoCache) => Some(
                    "The game has not started since the last install emptied its cache. \
                     Start it twice, so there are two starts to compare.",
                ),
                None => Some("Looking at the game cache."),
            }
        };
        let clicked = deco::button(ui, why_not.is_none(), egui::Button::new(COMPARE_GAME_CACHE))
            .tip_when_disabled(why_not.unwrap_or_default())
            .clicked();
        ui.label(
            egui::RichText::new(
                "At every start, the game builds Civ5CoreDatabase.db and \
                 Civ5DebugDatabase.db in its cache folder. This compares the last start with \
                 the one before. With the same install and the same mods, they should match. \
                 It changes nothing.",
            )
            .small()
            .color(theme::PARCHMENT_DIM),
        );
        if clicked && let Ok(folders) = &self.resolved {
            let comparison = self.core.compare_game_cache(folders);
            crate::log_detail(&format!("the game's cache against the start before: {comparison:?}"));
            self.cache_comparison = Some(comparison);
        }
        if let Some(CacheComparison::Compared(files)) = &self.cache_comparison {
            ui.add_space(4.0);
            let mut differs = false;
            for file in files {
                let (line, colour) = cache_verdict_line(file);
                differs |= colour != theme::LAUREL;
                ui.label(egui::RichText::new(line).color(colour));
            }
            if differs {
                ui.label(
                    egui::RichText::new(CACHE_DIFFERENCE_NOTE)
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
            }
        }
    }

    /// The Details: the run's steps, under the bar and part of the card (owner, 2026-12-01),
    /// gliding open and shut.
    ///
    /// Their height is [`MIN_ACTIVITY_LINES`] lines of the style they actually render in - not
    /// a pixel constant - so it keeps its promise at any font scale. They scroll within
    /// themselves, stuck to the newest line.
    fn details(&self, ui: &mut egui::Ui) {
        let line = ui.text_style_height(&egui::TextStyle::Small) + ui.spacing().item_spacing.y;
        let room = line * MIN_ACTIVITY_LINES;
        crate::motion::reveal(ui, "details", self.details_open, |ui| {
            ui.add_space(4.0);
            deco::blocking_rays(ui, |ui| {
                deco::plate_block(ui, |ui| {
                    Self::keeping_the_wheel_inside(
                        ui,
                        egui::ScrollArea::vertical()
                            .max_height(room)
                            // The default minimum (64) would override `room` and make the
                            // plate taller than the height it promises.
                            .min_scrolled_height(room)
                            .stick_to_bottom(true),
                        |ui| {
                            ui.set_min_width(ui.available_width());
                            for line in &self.activity {
                                ui.label(
                                    egui::RichText::new(line)
                                        .small()
                                        .color(theme::PARCHMENT_DIM),
                                );
                            }
                        },
                    );
                });
            });
        });
    }

    /// A `Browse` click: ask the Core where to open, apply any correction it hands back,
    /// and put a folder picker on screen.
    ///
    /// Nothing about *where* is decided here. The ladder - the box, then detection, then the
    /// Documents side derived from the game folder, then home - is [`browse_start`]'s, and it
    /// is unit tested rung by rung behind the Core seam. The shell's whole part is reporting
    /// what the boxes hold and where this machine keeps Steam.
    fn open_browser(&mut self, field: BrowseField) {
        let home = home_directory();
        let start = browse_start(BrowseRequest {
            field,
            game_folder: Path::new(self.game_folder.trim()),
            documents_folder: Path::new(self.documents_folder.trim()),
            dev_checkout: Path::new(self.source_folder.trim()),
            locations: &self.locations,
            home: home.as_deref(),
        });
        // Written now rather than on picking, so cancelling the browser keeps the correction.
        // It can never overwrite a deliberate choice: the Core only reaches the rung that
        // produces one on a path that is not there.
        if let Some(correction) = start.correction {
            self.set_field(field, display_path(&correction));
        }
        self.browsing = Some(Browsing::open(
            field,
            start.directory,
            FileSystemChoice::Native,
        ));
    }

    /// Draw the file browser, if one is open, and take what it picked.
    ///
    /// A picked folder goes through exactly the same path as a typed one - it lands in the
    /// box and the Core is asked what it means - so a wrong pick is refused by the same
    /// inline notice, in the same words, as a wrong path typed in by hand.
    fn update_browser(&mut self, ctx: &egui::Context) {
        let Some(browsing) = &mut self.browsing else {
            return;
        };
        let field = browsing.field();
        let picked = browsing.update(ctx);
        let still_open = browsing.is_open();
        if let Some(picked) = picked {
            if field == BrowseField::SharedModpack {
                self.start_opening_shared(&picked, ctx);
                if !still_open {
                    self.browsing = None;
                }
                return;
            }
            self.set_field(field, display_path(&picked));
            match field {
                BrowseField::GameInstallation | BrowseField::Documents => self.folders_changed(),
                BrowseField::DevCheckout if self.resolved.is_ok() => self.remember(),
                BrowseField::DevCheckout | BrowseField::SharedModpack => {}
            }
        }
        if !still_open {
            self.browsing = None;
        }
    }

    /// The box a [`BrowseField`] names. The one place the shell maps the Core's idea of a
    /// field onto its own state, so a correction and a pick cannot disagree about which box
    /// they meant.
    fn set_field(&mut self, field: BrowseField, value: String) {
        match field {
            BrowseField::GameInstallation => self.game_folder = value,
            BrowseField::Documents => self.documents_folder = value,
            BrowseField::DevCheckout => self.source_folder = value,
            BrowseField::SharedModpack => {}
        }
    }

    fn folders_changed(&mut self) {
        self.resolved =
            resolve(&self.game_folder, &self.documents_folder).map_err(|r| r.user_message());
        self.refresh_extra_mods();
        self.refresh_launch_list();
        self.installed_version_for = None;
        if self.resolved.is_ok() {
            self.remember();
        }
    }

    /// Re-read the Launch list on the extra mods' timer, and look for a running game on its
    /// own, shorter one. The first of each is read here; after that both are read on threads
    /// of their own ([`Background`]) and taken in when they are done.
    fn poll_launch(&mut self, ui: &mut egui::Ui) {
        if let Some(list) = self.launch_listing.take()
            && !self.launch_stated
        {
            self.launch_list = list;
            self.launch_listed = Some(Instant::now());
            self.log_skipped_modinfos();
            self.refresh_catalogue();
        }
        match self.launch_listed {
            None => self.refresh_launch_list(),
            Some(listed)
                if listed.elapsed() >= EXTRA_MODS_POLL
                    && !self.launch_stated
                    && self.launch_listing.due(EXTRA_MODS_POLL) =>
            {
                if let Ok(folders) = &self.resolved {
                    let folders = folders.clone();
                    self.launch_listing
                        .start(ui.ctx(), move || civ5vp_core::LaunchList::of(&folders));
                }
            }
            Some(_) => {}
        }

        if let Some(running) = self.game_probe.take() {
            self.game_seen(running, false);
            self.look_for_a_failed_start();
        }
        match self.game_checked {
            None => {
                let running = (self.launcher.is_running)(self.resolved.as_ref().ok());
                self.game_seen(running, true);
            }
            Some(checked) if checked.elapsed() >= GAME_POLL && self.game_probe.due(GAME_POLL) => {
                let is_running = Arc::clone(&self.launcher.is_running);
                let folders = self.resolved.clone().ok();
                self.game_probe.start(ui.ctx(), move || is_running(folders.as_ref()));
            }
            Some(_) => {}
        }
        self.look_at_proton_run(ui.ctx());
        if let Some(starts) = self.cache_noting.take() {
            self.cache_starts = Some((Instant::now(), starts));
        }
        // Not while something runs: `take_game_changes` waits it out, and the flag cleared
        // here meanwhile dropped the game's Mods-menu changes until the next start - a Play
        // before then wrote the old picks over them (found 2026-12-05).
        if self.game_changes_due
            && self.game_checked.is_some()
            && !self.game_running
            && !self.busy()
        {
            self.game_changes_due = false;
            self.take_game_changes();
            // After the ticks are taken in: that says what it took in under Play, and a
            // failure to put them in order, said there too, must not be written over by it.
            self.order_the_game_ticks();
        }
        // Steam's own message has the focus when it refuses a start.
        if self.launch_started.is_some() || ui.ctx().input(|input| input.focused) {
            ui.ctx().request_repaint_after(GAME_POLL);
        }
    }

    /// The game was looked for: `running` is what was found.
    fn game_seen(&mut self, running: bool, first_look: bool) {
        let was_running = self.game_running;
        self.game_running = running;
        self.game_checked = Some(Instant::now());
        if !self.game_running && (first_look || was_running) {
            // What the game last did: crashed, or changed its own settings.
            self.read_game_reports();
        }
        if first_look && !self.game_running {
            // A game first started from Steam, the installer closed, has its config.ini
            // now and not the 64-bit patch's settings in it: put in at this start, not
            // only at the next Play from here.
            self.settle_patch64_switch();
            // And what its last start left in its cache, if that was while the installer
            // was closed.
            self.note_game_cache();
            self.look_for_ticks_beside_the_pack();
        }
        if self.game_running {
            // It is up: from here on the process list says whether it runs.
            self.launch_started = None;
            self.steam_refusal = None;
        }
        // Closed: what the player ticked there is in its database now.
        if was_running && !self.game_running {
            // "Starting the game" was said of that run; a force-close is said once it is done.
            self.launch_note = self
                .force_closing
                .take()
                .map(|_| ("The game was force-closed.".to_owned(), false));
            self.launched_with = None;
            self.game_changes_due = true;
            // The 64-bit patch may have failed at this start and switched itself off: the
            // pack's code says which DLL runs the game, so it is worked out again.
            self.pack_code_due = true;
            self.refresh_launch_list();
            // The game may have made its first config.ini, or the patch switched itself
            // off: the switch is settled again, and the line under the card re-read.
            self.settle_patch64_switch();
            // What this start left in its cache is noted, for holding the next against.
            self.cache_comparison = None;
            self.note_game_cache();
            // What the player ticked in the Mods menu during it.
            self.look_for_ticks_beside_the_pack();
        }
    }

    /// Take in what the player changed in the game's own Mods menu, so the list here and the
    /// game's agree both ways. The Core keeps the game's own doings - a cleared cache, a mod
    /// scanned again - from unticking anything here: this list is the safe one.
    fn take_game_changes(&mut self) {
        if self.launch_stated || self.busy() {
            return;
        }
        let Ok(folders) = &self.resolved else {
            return;
        };
        let picks = self.launch_picks.clone().unwrap_or_default();
        let Some(adopted) = self
            .core
            .picks_from_the_game(folders, &self.launch_list, &picks)
        else {
            return;
        };
        crate::log_detail(&format!(
            "launch: took the game's Mods menu ticks: {picks:?} became {adopted:?}"
        ));
        self.launch_picks = Some(adopted);
        self.launch_note = Some((
            "The same mods are now ticked under 'Other mods' and in the Mods menu.".to_owned(),
            false,
        ));
        self.remember();
    }

    /// Put the mods ticked in the Mods menu in the order the game loads them, where the database
    /// holds them otherwise - as 2.1.7 and older left it, the Community Patch after Vox Populi -
    /// so that a game started from Steam loads them right too, not only one started with Play.
    /// At start and each time the game closes, beside taking in the ticks; no tick changes.
    fn order_the_game_ticks(&mut self) {
        if self.launch_stated || self.busy() {
            return;
        }
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        // Looked at again now: the running game holds the database and writes it back.
        self.look_for_the_game();
        if self.game_running || self.game_starting() {
            return;
        }
        match self.core.order_the_game_ticks(&folders, &self.launch_list) {
            Ok(ordered) => {
                if ordered {
                    crate::log_detail(
                        "launch: put the mods ticked in the Mods menu in the order the game \
                         loads them",
                    );
                }
                // In order now: an earlier failure no longer tells the player anything true.
                if let Some(said) = self.order_note.take()
                    && self.launch_note.as_ref().is_some_and(|(note, _)| *note == said)
                {
                    self.launch_note = None;
                }
            }
            Err(error) => {
                crate::log_detail(&format!(
                    "launch: could not put the ticked mods in order: {}",
                    error.detail()
                ));
                // Said under Play, which writes the order again: a start from Steam would load
                // them as they are.
                self.order_note = Some(error.message().to_owned());
                self.launch_note = Some((error.message().to_owned(), true));
            }
        }
    }

    fn refresh_launch_list(&mut self) {
        self.launch_listed = Some(Instant::now());
        self.launch_listing.forget();
        if self.launch_stated {
            return;
        }
        self.launch_list = match &self.resolved {
            Ok(folders) => civ5vp_core::LaunchList::of(folders),
            Err(_) => civ5vp_core::LaunchList::default(),
        };
        self.log_skipped_modinfos();
        self.refresh_catalogue();
    }

    /// Say in the log each `.modinfo` in MODS that the list leaves out, and why - once, when
    /// it is first seen: a player whose mod is not listed finds the reason there (owner,
    /// 2026-12-09). The game leaves them out too.
    fn log_skipped_modinfos(&mut self) {
        for skipped in self.launch_list.skipped() {
            if !self.skipped_logged.contains(skipped) {
                crate::log_detail(&format!(
                    "mods list: skipped MODS/{skipped}; the game skips it too"
                ));
                self.skipped_logged.push(skipped.clone());
            }
        }
    }

    /// How each mod of the catalogue stands in the MODS folder as the Launch list has it.
    fn refresh_catalogue(&mut self) {
        self.catalogue = match &self.resolved {
            Ok(folders) => self.core.catalogue_mods(folders, &self.launch_list),
            Err(_) => Vec::new(),
        };
    }

    /// Steam has been asked to start the game and the game is not up yet. Steam takes a start
    /// asked for again in that time as a second copy and says the game is already running
    /// (owner, 2026-11-30), so nothing starts it until it has been seen running and closed -
    /// or, should it never come up, until [`LAUNCH_WAIT`] is over.
    fn game_starting(&self) -> bool {
        self.launch_started
            .is_some_and(|started| started.elapsed() < LAUNCH_WAIT)
    }

    /// A start that came to nothing gives Play back and says why, each time the game was looked
    /// for and not found: Steam refused it, or nothing has shown for [`LAUNCH_WAIT`].
    fn look_for_a_failed_start(&mut self) {
        let Some(started) = self.launch_started else {
            return;
        };
        let refusal = self.steam_refusal.as_ref().and_then(|refused| refused());
        let why = match refusal {
            Some(crate::steam_log::Refusal::AlreadyRunning) => {
                "The game did not start: Steam says Civilization V is already running. Close \
                 Steam's message and any open copy of the game, wait a few seconds, then press \
                 Play again."
            }
            Some(crate::steam_log::Refusal::Other) => {
                "The game did not start: Steam reported an error. Read Steam's message, close \
                 it, then press Play again."
            }
            None if started.elapsed() >= LAUNCH_WAIT => {
                "The game has not started yet. Look at the Steam window: it may be asking \
                 something, or still preparing the game. If nothing happens there, press Play \
                 again."
            }
            None => return,
        };
        crate::log_detail(&format!(
            "launch: no game after {} s, Steam's log says {refusal:?}",
            started.elapsed().as_secs()
        ));
        self.launch_started = None;
        self.steam_refusal = None;
        self.launched_with = None;
        self.launch_note = Some((why.to_owned(), true));
    }

    /// Whether an install must wait for the game to close. The running game holds what an
    /// install replaces: on Windows its loaded DLL cannot be removed, and the Sync stops with
    /// the mods half taken out; anywhere, the install clears the databases it has open. Not
    /// from a developer's own checkout through the Mods menu: redeploying Lua and SQL into a
    /// running game is what that is for (spec, story 32). A modpack waits even then (owner,
    /// 2026-12-06): the running game holds the pack's DLL - on Windows the rebuild stops with
    /// the pack half written, elsewhere the game goes on with the old pack anyway.
    fn game_in_the_way(&self) -> bool {
        self.game_up() && (!self.dev_mode() || self.install_mode == InstallMode::Modpack)
    }

    /// The game is running, or starting: whatever Dev mode allows. Its settings files and Mods
    /// menu are written back when it closes, so what changes them waits for it even in Dev
    /// mode, whose exemption is for redeploying the DLL; the bug-logging switch wrote
    /// config.ini under a running game there, and the game wrote it back (found 2026-12-05).
    fn game_up(&self) -> bool {
        self.game_running || self.game_starting()
    }

    /// Look for the game now, not as of the last poll: before something that must not run
    /// under it.
    fn look_for_the_game(&mut self) {
        self.game_probe.forget();
        self.game_running = (self.launcher.is_running)(self.resolved.as_ref().ok());
        self.game_checked = Some(Instant::now());
    }

    /// Empty the game's cache folder, the game closed (More options).
    fn clear_cache(&mut self) {
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        // Looked at again now: the running game holds the databases in it.
        self.look_for_the_game();
        if self.game_running || self.game_starting() || self.busy() || self.writing() {
            return;
        }
        // The ticks beside a modpack go with the cache, and Play does not write them again:
        // they are the player's own. Read now, to name them after.
        self.look_for_ticks_beside_the_pack();
        let beside = self.ticked_outside_pack.clone();
        self.cache_note = Some(match civ5vp_core::clear_the_game_cache(&folders) {
            Ok(()) => {
                crate::log_detail("cache: cleared by hand");
                let cleared = "The game cache is cleared. The game builds it again at the next \
                               start.";
                match tick_again_beside_pack_says(&beside) {
                    Some(again) => (format!("{cleared} {again}"), false),
                    None => (cleared.to_owned(), false),
                }
            }
            Err(error) => {
                crate::log_detail(&format!("cache: could not clear it: {error}"));
                (format!("Could not clear the game cache: {error}"), true)
            }
        });
        // The Mods menu's ticks went with it.
        self.look_for_ticks_beside_the_pack();
    }

    /// Write the Launch ticks into the game's Mods menu, then ask Steam to start the game.
    fn start_launch(&mut self) {
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        if self.writing() {
            return;
        }
        // Looked at again now, not two seconds ago: ticks written under a running game are
        // lost when it writes its database back.
        self.look_for_the_game();
        if self.game_running || self.game_starting() {
            return;
        }
        self.refresh_launch_list();
        // The 64-bit patch's settings whole again, should the game have made its first
        // config.ini since the install.
        self.settle_patch64_switch();
        let picks = self.picks_the_dll_has();
        match self
            .core
            .write_launch_ticks(&folders, &self.launch_list, &picks)
        {
            Ok(outcome) => {
                log_launch(&outcome);
                // Play unticked everything the pack has, and left what is outside it: read
                // again, from the database as written.
                self.look_for_ticks_beside_the_pack();
                // Directly when the player chose it and the Core can say how (ADR-0043): Steam
                // spends seconds before the game exists. DirectX 11 either way.
                let direct = self.direct_start(&folders);
                let steam_refusal = (self.launcher.watch_steam)();
                if (self.launcher.start)(direct.as_ref()) {
                    self.launch_started = Some(Instant::now());
                    self.steam_refusal = Some(steam_refusal);
                    // What it started with is said on the main button's rules.
                    self.launched_with = Some((
                        outcome.ticks.ticks.len(),
                        self.launch_list.modpack_deployed(),
                        !self.ticked_outside_pack.is_empty(),
                    ));
                    self.launch_note = None;
                } else {
                    self.launch_note = Some((
                        "Could not ask Steam to start the game. Start it from Steam: the mods \
                         are already ticked."
                            .to_owned(),
                        true,
                    ));
                }
            }
            Err(error) => {
                crate::log_detail(error.detail());
                self.launch_note = Some((error.message().to_owned(), true));
            }
        }
    }

    /// The Launch Picks without the mods that change the game's DLL and are not in the installed
    /// one: their Lua and database would run without the code they need (ADR-0048). They stay
    /// picked here, for the next install.
    fn picks_the_dll_has(&self) -> Vec<String> {
        let mut picks = self.launch_picks.clone().unwrap_or_default();
        let installed = self
            .resolved
            .as_ref()
            .ok()
            .and_then(|folders| self.core.installed_configuration(folders))
            .map(|installed| installed.extra_mods)
            .unwrap_or_default();
        let dll_mods = self.extra_mods_scan.dll_mods();
        picks.retain(|id| {
            self.launch_list.top_folder(id).is_none_or(|folder| {
                !dll_mods.contains(&folder) || installed.iter().any(|name| name == folder)
            })
        });
        picks
    }

    /// After a Mods Deployment: tick what it put in the MODS folder, and write the ticks now
    /// too, so the game shows them ticked even when started from Steam rather than from here.
    fn tick_deployed_mods(&mut self, mods_to_tick: &[String]) {
        // Its mods are ticked at every Launch while installed; the player's picks start
        // from none rather than from nothing remembered.
        let _ = mods_to_tick;
        self.launch_picks.get_or_insert_with(Vec::new);
        self.refresh_launch_list();
        let picks = self.picks_the_dll_has();
        let Ok(folders) = self.resolved.clone() else {
            return;
        };
        if (self.launcher.is_running)(Some(&folders)) {
            crate::log_detail("launch: the game is running, so the ticks wait for Launch");
            return;
        }
        match self
            .core
            .write_launch_ticks(&folders, &self.launch_list, &picks)
        {
            Ok(outcome) => log_launch(&outcome),
            Err(error) => crate::log_detail(error.detail()),
        }
    }

    /// Re-list the MODS folder while the list is on screen, so mods added or removed in a
    /// file manager show up without restarting the installer.
    ///
    /// Until 0.1.5 the list was read at startup and when a folder path changed, and nowhere
    /// else. A mod added while the window was open never appeared, and one deleted stayed on
    /// screen *and stayed ticked* - which failed the Modpack build later, on a folder that was
    /// no longer there.
    ///
    /// Slower than the branch line's timer, because listing means reading every `.modinfo` in
    /// the folder rather than one short file. Only while this window is in front: the player
    /// is in a file manager when they change this, and egui repaints on regaining focus, which
    /// re-lists before the eye reaches the list.
    fn poll_extra_mods(&mut self, ui: &mut egui::Ui) {
        if let Some((packs, scan)) = self.extra_mods_listing.take() {
            self.other_packs = packs;
            if !self.extra_mods_stated {
                self.extra_mods_scan = scan;
            }
            self.settle_extra_mods();
            self.extra_mods_listed = Some(Instant::now());
        }
        match self.extra_mods_listed {
            // The first is read here, so the list is there on the first frame.
            None => {
                self.refresh_extra_mods();
                self.extra_mods_listed = Some(Instant::now());
            }
            Some(listed)
                if listed.elapsed() >= EXTRA_MODS_POLL
                    && self.extra_mods_listing.due(EXTRA_MODS_POLL) =>
            {
                if let Ok(folders) = &self.resolved {
                    let core = Arc::clone(&self.core);
                    let folders = folders.clone();
                    let source = self.configuration().source;
                    self.extra_mods_listing.start(ui.ctx(), move || {
                        (
                            civ5vp_core::other_packs(&folders),
                            core.extra_mod_scan(&folders.mods, &source),
                        )
                    });
                }
            }
            Some(_) => {}
        }
        if ui.ctx().input(|input| input.focused) {
            ui.ctx().request_repaint_after(EXTRA_MODS_POLL);
        }
    }

    /// Re-read the player's own MODS-folder mods, then settle the picks against them.
    fn refresh_extra_mods(&mut self) {
        self.extra_mods_listing.forget();
        self.other_packs = match &self.resolved {
            Ok(folders) => civ5vp_core::other_packs(folders),
            Err(_) => Vec::new(),
        };
        if !self.extra_mods_stated {
            self.extra_mods_scan = match &self.resolved {
                Ok(folders) => self
                    .core
                    .extra_mod_scan(&folders.mods, &self.configuration().source),
                Err(_) => civ5vp_core::ExtraModScan::default(),
            };
        }
        self.settle_extra_mods();
    }

    /// Ask the Core which mods the current selection can bake in, and untick any that it
    /// no longer can - gone from MODS, changed, or left with nothing to plug into now that
    /// what it leant on is unticked. The Core lists those as refused, with the reason, so
    /// the player sees why the tick went rather than finding a mod missing from the pack.
    fn settle_extra_mods(&mut self) {
        // One list of ticks: what the pack would bake in is the top-level MODS folder of each
        // of the player's ticked mods that the pack can carry.
        // A pack takes a folder whole: one that holds several of the player's mods goes in
        // only with all of them ticked, never with one the player left out.
        let picks: &[String] = self.launch_picks.as_deref().unwrap_or_default();
        let mut candidates: Vec<String> = picks
            .iter()
            .filter(|id| {
                self.launch_list
                    .folder_mates(id)
                    .iter()
                    .all(|mate| picks.contains(&mate.id))
            })
            .filter_map(|id| self.launch_list.top_folder(id))
            .map(str::to_owned)
            .collect();
        candidates.sort_unstable();
        candidates.dedup();
        self.extra_mods_picked = candidates;
        let configuration = self.configuration();
        // Which release of the 64-bit patch goes in decides whether a DLL mod fits it.
        self.extra_mods = self
            .extra_mods_scan
            .offer_with(&configuration, self.patch64_lookup());
        self.dll_mod_refusals = self
            .extra_mods_scan
            .dll_mod_refusals(&configuration, self.patch64_lookup());
        if self.install_mode == InstallMode::Mods {
            // No pack to carry them: every ticked mod loads through the Mods menu, folder
            // mates or not, and what they share is said all the same.
            let ticked = self.mods_menu_ticked();
            self.extra_mods.notes = self
                .extra_mods_scan
                .mods_menu_notes(&self.configuration(), &ticked);
            self.extra_mods.breaking = self
                .extra_mods_scan
                .breaking(&self.configuration(), &ticked);
        }
        // Once each time it changes: this runs every frame.
        if self.breaking_logged != self.extra_mods.breaking {
            self.breaking_logged.clone_from(&self.extra_mods.breaking);
            for broken in &self.extra_mods.breaking {
                crate::log_detail(&format!("The mod \"{}\": {}", broken.name, broken.note));
            }
        }
        self.extra_mods_picked
            .retain(|name| self.extra_mods.offered.contains(name));
    }

    /// The MODS folders of the player's mods ticked for the Mods menu, sorted.
    fn mods_menu_ticked(&self) -> Vec<String> {
        let picks: &[String] = self.launch_picks.as_deref().unwrap_or_default();
        let mut ticked: Vec<String> = picks
            .iter()
            .filter_map(|id| self.launch_list.top_folder(id))
            .map(str::to_owned)
            .collect();
        ticked.sort_unstable();
        ticked.dedup();
        ticked
    }

    fn remember(&self) {
        let mut configuration = self.configuration();
        // As mods, the ticks are the launch picks' to remember; these are only what an install
        // checks beside itself.
        if configuration.install_mode == InstallMode::Mods {
            configuration.extra_mods.clear();
        }
        // "Latest release" before the lookup has said which one that is. There is no Version
        // to write yet, and writing the placeholder would put a nameless release in the
        // settings file for the next launch to restore. Recording the source as unchosen is
        // what that file already means by "the player has not named one" - the Flavor and the
        // toggles beside it are still remembered, and the next launch opens on the newest
        // release, which is where this pick was pointing anyway.
        if matches!(
            &configuration.source,
            InstallationSource::UpstreamCache {
                version: Version::Release(tag),
            } if tag.is_empty()
        ) {
            configuration.source = InstallationSource::unchosen();
        }
        // The player's preference, not what this Version settles it to: 64-bit chosen on a
        // Version without the patch is still 64-bit for the next one that has it.
        configuration.patch64 = self.patch64.clone();
        let settings = Settings {
            game_installation: Some(PathBuf::from(self.game_folder.trim())),
            documents_folder: Some(PathBuf::from(self.documents_folder.trim())),
            configuration: Some(configuration),
            // Kept separately from the configuration, which only stores the *active*
            // source: a player who names a checkout once must find it pre-filled even
            // after installing from GitHub in between.
            dev_checkout: match self.source_folder.trim() {
                "" => None,
                path => Some(PathBuf::from(path)),
            },
            launch_picks: self.launch_picks.clone(),
            notice_read: self.notices.read,
            build_tools_agreed: self.notices.build_tools_agreed,
            menu_offer_declined: self.notices.menu_offer_declined,
            folded_mod_kinds: self.folded_mod_kinds.clone(),
            mod_groups: self.mod_groups.clone(),
            start_directly: self.start_directly,
            follows_newest_release: self.source_choice == SourceChoice::GitHub
                && match &self.picked_version {
                    PickedVersion::NewestRelease => true,
                    PickedVersion::Release(tag) => self.following_newest.as_ref() == Some(tag),
                    _ => false,
                },
        };
        if let Err(problem) = self.store.save(&settings) {
            // Not being able to remember is not worth interrupting anything over: it goes in
            // the log, and the player finds out next launch.
            crate::log_detail(&problem.log_detail());
        }
    }

    /// Attach what moves a removed mod to the system's trash (ADR-0031). Only the real binary
    /// passes [`crate::trash::move_to_trash`].
    #[must_use]
    pub fn with_trash(
        mut self,
        trash: crate::trash::Trash,
    ) -> Self {
        self.trash = trash;
        self
    }

    /// Attach the installer's own releases: what is asked for a later version, and what
    /// Update uses. Only the real binary passes the real ones; everything else asks nothing
    /// of anyone.
    #[must_use]
    pub fn with_self_update(mut self, releases: Arc<dyn crate::update::SelfUpdate>) -> Self {
        self.self_update = Some(releases);
        self
    }

    /// Attach where the mods catalogue is fetched from (ADR-0036). Only the real binary passes
    /// the repository.
    #[must_use]
    pub fn with_catalogue_feed(mut self, feed: CatalogueFeed) -> Self {
        self.catalogue_feed = Some(feed);
        self
    }

    /// Fetch the mods catalogue at the start and every half hour, off the thread that draws;
    /// a list the Core keeps and uses is shown at once (ADR-0036). Every outcome goes to the
    /// log only: a list that could not be fetched leaves the one there is.
    fn poll_catalogue(&mut self, ui: &egui::Ui) {
        if let Some(fetched) = self.catalogue_fetching.take() {
            match fetched {
                Ok(text) => match self.core.take_fetched_catalogue(&text) {
                    civ5vp_core::CatalogueTaken::Kept {
                        revision,
                        mods,
                        in_use,
                    } => {
                        crate::log_detail(&format!(
                            "catalogue: kept revision {revision}, {mods} mods{}",
                            if in_use { "" } else { " - behind this installer's, not used" }
                        ));
                        if in_use {
                            self.refresh_catalogue();
                            self.mod_updates_asking = Background::default();
                        }
                    }
                    civ5vp_core::CatalogueTaken::Unchanged => {}
                    civ5vp_core::CatalogueTaken::Refused(why) => {
                        crate::log_detail(&format!("catalogue: not kept: {why}"));
                    }
                },
                Err(error) => crate::log_detail(&format!("catalogue: not fetched: {error}")),
            }
        }
        let Some(feed) = &self.catalogue_feed else {
            return;
        };
        if self.busy() || !self.catalogue_fetching.due(CATALOGUE_FETCHED_EVERY) {
            return;
        }
        let feed = Arc::clone(feed);
        self.catalogue_fetching.start(ui.ctx(), move || feed());
        ui.ctx().request_repaint_after(CATALOGUE_FETCHED_EVERY);
    }

    /// How often the installer's releases are asked for a later version: for a test, which
    /// cannot wait half an hour.
    #[must_use]
    pub fn with_installer_asked_every(mut self, every: Duration) -> Self {
        self.installer_asked_every = every;
        self
    }

    /// Ask the installer's releases for a later version, at the start and now and then, off
    /// the thread that draws. Not while a run is on: an update in the making is not asked
    /// about.
    fn poll_installer_update(&mut self, ui: &egui::Ui) {
        if let Some(found) = self.installer_asking.take() {
            self.installer_latest = Some(found);
        }
        let Some(releases) = &self.self_update else {
            return;
        };
        // Not reached, or a release whose file is still being uploaded: asked again soon,
        // so that neither stands for half an hour.
        let every = match self.installer_latest {
            Some(crate::update::Latest::Unknown { .. } | crate::update::Latest::NotReady { .. }) => {
                self.installer_asked_every.min(INSTALLER_ASKED_AGAIN_AFTER)
            }
            _ => self.installer_asked_every,
        };
        if self.busy() || self.installer_updated.is_some() || !self.installer_asking.due(every) {
            return;
        }
        let releases = Arc::clone(releases);
        self.installer_asking.start(ui.ctx(), move || releases.look());
        ui.ctx().request_repaint_after(every);
    }

    /// Above the card, when there is something to say of the installer's own version: a
    /// later one, with the button that brings it; or the one just put in place, with the
    /// button that starts it. Nothing here ever happens without a click (ADR-0030).
    fn newer_installer_line(&mut self, ui: &mut egui::Ui) {
        let Some(releases) = self.self_update.clone() else {
            return;
        };
        if let Some(tag) = self.installer_updated.clone() {
            let mut restart = false;
            ui.horizontal(|ui| {
                deco::page_label(
                    ui,
                    egui::RichText::new(format!(
                        "Updated to {tag}. This window still runs the old version:"
                    ))
                    .color(theme::GOLD_BRIGHT),
                );
                let why_not = self.busy().then_some("Wait for what is running to finish.");
                restart = deco::button(
                    ui,
                    why_not.is_none(),
                    egui::Button::new(RESTART_INSTALLER),
                )
                .tip_when_disabled(why_not.unwrap_or_default())
                .clicked();
            });
            if restart {
                match releases.restart() {
                    Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(detail) => {
                        crate::log_detail(&format!("update: restart: {detail}"));
                        self.status = Status::Failed {
                            message: "The new version could not be started from here. Close \
                                      the installer and open it again."
                                .to_owned(),
                            uninstall_first: false,
                            help: None,
                        };
                    }
                }
            }
            return;
        }
        let Some(crate::update::Latest::Newer { tag }) = self.installer_latest.clone() else {
            return;
        };
        let mut update = false;
        ui.horizontal(|ui| {
            deco::page_label(
                ui,
                egui::RichText::new(format!("A newer installer ({tag}) is available."))
                    .color(theme::GOLD_BRIGHT),
            );
            if releases.can_update() {
                let why_not = self.busy().then_some("Wait for what is running to finish.");
                update = deco::button(ui, why_not.is_none(), egui::Button::new(UPDATE_INSTALLER))
                    .tip(why_not.unwrap_or(UPDATE_INSTALLER_TIP))
                    .clicked();
                ui.hyperlink_to("What is new", releases.page_of(&tag));
            } else {
                // No file is published for this system: where its source is.
                ui.hyperlink_to("Get it from GitHub", releases.page_of(&tag));
            }
        });
        if update {
            self.start_installer_update(&tag);
        }
    }

    /// Download release `tag` of the installer, check it, and put it in this program's
    /// place: on a thread, with the bar and the steps an install has, and Cancel until the
    /// program file is changed. Started by a click on Update and by nothing else.
    fn start_installer_update(&mut self, tag: &str) {
        let Some(releases) = self.self_update.clone() else {
            return;
        };
        if self.busy() {
            return;
        }
        let (progress_sender, progress) = channel();
        let (result_sender, result) = channel();
        let cancel = civ5vp_core::CancelToken::default();
        let token = cancel.clone();
        let tag = tag.to_owned();
        std::thread::spawn(move || {
            let reporter = ProgressReporter::to_channel(progress_sender).cancellable(token);
            let finished = match releases.update(&tag, &reporter) {
                Ok(()) => Ok(Finished::InstallerUpdated { tag }),
                Err(error) if error.cancelled => Err(InstallError::Cancelled),
                Err(error) => {
                    crate::log_detail(&error.log_detail());
                    Err(InstallError::UnsupportedConfiguration {
                        message: error.user_message().to_owned(),
                        detail: error.log_detail(),
                    })
                }
            };
            let _ = result_sender.send(finished);
        });
        self.activity.clear();
        self.cancelled = false;
        self.status = Status::Downloading;
        self.running = Some(RunningInstall {
            progress,
            result,
            started: std::time::Instant::now(),
            cancel: Some(cancel),
            timed: None,
            stage: None,
        });
    }

    /// Attach the Menu Entry: where it goes on this machine and the file the installer is
    /// running from. Only the real binary passes the machine's own places.
    pub fn with_menu_entry(mut self, places: civ5vp_core::MenuPlaces, running: PathBuf) -> Self {
        self.menu = Some(menu::MenuEntry::new(places, running));
        self
    }

    /// Start with the first-run notice read and the build tools agreed to: for a test that
    /// is about something else.
    pub fn with_notices_settled(mut self) -> Self {
        self.notices = about::Notices::settled();
        self
    }

    /// Attach what Launch uses to look for the game and start it. Only the real binary
    /// passes [`GameLauncher::real`].
    pub fn with_game_launcher(mut self, launcher: GameLauncher) -> Self {
        self.launcher = launcher;
        self.game_checked = None;
        self
    }

    /// Which branch the Dev-mode checkout is on, under the folder field.
    ///
    /// The folder path does not say, and a developer with several checkouts - or one that has
    /// been left on a branch they forgot about - has no other way to see it before pressing
    /// Install.
    ///
    /// Re-read on a timer rather than remembered, because the branch changes in the
    /// developer's own git and nothing tells this program about it. `HEAD` is a few dozen
    /// bytes and warm in the page cache, so once a second costs nothing worth counting.
    ///
    /// It names the branch rather than claiming to install it, and the difference is the
    /// point: Dev mode
    /// builds the working tree, so uncommitted changes go in too and the branch name is
    /// context rather than a complete description. The installer never checks anything out
    /// here; switching branches stays the developer's own business, in their own git.
    fn checkout_ref_line(&mut self, ui: &mut egui::Ui) {
        let folder = self.source_folder.trim();
        let folder_changed = self.checkout_ref_for != folder;
        let gone_stale = self
            .checkout_ref_read
            .is_none_or(|read| read.elapsed() >= CHECKOUT_REF_POLL);
        if folder_changed || gone_stale {
            self.checkout_ref = (!folder.is_empty())
                .then(|| civ5vp_core::current_ref(Path::new(folder)))
                .flatten();
            self.checkout_ref_for = folder.to_owned();
            self.checkout_ref_read = Some(Instant::now());
        }
        // Only while this window is in front. Switching branch happens in another program, so
        // the moment that matters is coming back to this one - and egui repaints on regaining
        // focus anyway, which re-reads before the eye lands on the line. Polling on into the
        // background would spend wake-ups on a question nobody is looking at the answer to.
        if ui.ctx().input(|input| input.focused) {
            ui.ctx().request_repaint_after(CHECKOUT_REF_POLL);
        }
        let Some(reference) = &self.checkout_ref else {
            return;
        };
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(reference.describe())
                .small()
                .color(theme::PARCHMENT_DIM),
        );
    }

    /// Say so when installing the chosen Version would leave the player's saves behind.
    ///
    /// Passive: it states the fact and does not block, gate, or ask for a click. Nothing here
    /// can protect those saves - they live in the player's Documents and the installer never
    /// touches them - so the only honest thing to do is say what is true and let them decide.
    ///
    /// Drawn beside the picker rather than on the results screen, so it arrives while it can
    /// still change a mind, not after a twenty-minute build.
    fn save_compatibility_banner(&mut self, ui: &mut egui::Ui) {
        if self.installed_version_for != Some(self.install_mode) {
            self.installed_version = match &self.resolved {
                Ok(folders) => self
                    .core
                    .installed_version_label(folders, self.install_mode),
                Err(_) => None,
            };
            self.installed_version_for = Some(self.install_mode);
        }
        let Some(installed) = &self.installed_version else {
            return;
        };
        let chosen = self.configuration().source.version_label();
        let Some(message) = SaveCompatibility::between(installed, &chosen).message() else {
            return;
        };
        ui.add_space(6.0);
        // Gold, not ember: ember is this page's colour for something being wrong, and nothing
        // here is wrong. Changing version is a normal thing to do that happens to cost saves.
        deco::notice(ui, theme::GOLD, |ui| {
            ui.label(&message);
        });
    }

    /// Look the releases up once, on a thread - one round trip of ref names, nothing
    /// downloaded. Offline it fails into a sentence and a retry button.
    ///
    /// The page's, every frame, not the Version picker's: the Install button waits for the
    /// newest release, and the picker is inside More options, which a player need never open
    /// (the button waited for ever with it folded; owner, 2026-11-30).
    fn poll_versions(&mut self, ui: &egui::Ui) {
        if self.source_choice != SourceChoice::GitHub {
            return;
        }
        if matches!(self.versions, VersionsState::NotAsked) {
            let (sender, receiver) = channel();
            let core = Arc::clone(&self.core);
            std::thread::spawn(move || {
                let looked_up = core
                    .available_versions(&ProgressReporter::silent())
                    .map_err(|error| {
                        crate::log_detail(&error.log_detail());
                        error.user_message()
                    });
                let _ = sender.send(looked_up);
            });
            self.versions = VersionsState::Fetching(receiver);
        }
        if let VersionsState::Fetching(receiver) = &self.versions {
            match receiver.try_recv() {
                Ok(Ok(catalog)) => self.versions = VersionsState::Ready(catalog),
                Ok(Err(message)) => self.versions = VersionsState::Failed(message),
                Err(TryRecvError::Empty) => {
                    // Keep painting until the lookup lands.
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
                Err(TryRecvError::Disconnected) => {
                    self.versions = VersionsState::Failed(
                        "Could not look up the available versions. Check your internet \
                         connection and try again."
                            .to_owned(),
                    );
                }
            }
        }

        // One name for one Version. A pick that names the newest Release *is* the "Latest …"
        // entry - it is what the settings file records for it, because that is the tag it
        // resolved to - and leaving it as a bare tag put the same install on screen under two
        // spellings: "Release-5.4.4" in the closed combo, "Latest Release-5.4.4" in the list
        // that is supposed to say which row is selected. Folded here rather than at launch
        // because which Release is newest is not known until the catalog lands.
        let picks_the_newest = match (&self.versions, &self.picked_version) {
            (VersionsState::Ready(catalog), PickedVersion::Release(tag)) => {
                self.newest_release_here(catalog) == Some(Version::Release(tag.clone()))
                    || self.following_newest.as_ref() == Some(tag)
            }
            _ => false,
        };
        if picks_the_newest {
            self.picked_version = PickedVersion::NewestRelease;
        }
    }

    /// The Version combo and the states around it. Returns whether the pick changed.
    fn version_picker(&mut self, ui: &mut egui::Ui) -> bool {
        // The unofficial lookup: started once the toggle is on and the catalog has named the
        // Releases to span, polled like the catalog's own lookup. Two of them, so the list
        // covers the changes that became the newest Release as well as the ones since -
        // which release a given change first shipped in is exactly what someone opening this
        // toggle is trying to find out.
        let spanned: Vec<String> = match &self.versions {
            VersionsState::Ready(catalog) => catalog
                .releases()
                .iter()
                .take(SPANNED_RELEASES)
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        if self.show_unofficial
            && matches!(self.unofficial, UnofficialState::NotAsked)
            && !spanned.is_empty()
        {
            let (sender, receiver) = channel();
            let core = Arc::clone(&self.core);
            std::thread::spawn(move || {
                let found = core
                    .unofficial_versions(&spanned, &ProgressReporter::silent())
                    .map_err(|error| {
                        crate::log_detail(&error.log_detail());
                        error.user_message()
                    });
                let _ = sender.send(found);
            });
            self.unofficial = UnofficialState::Fetching(receiver);
        }
        if let UnofficialState::Fetching(receiver) = &self.unofficial {
            match receiver.try_recv() {
                Ok(Ok(list)) => self.unofficial = UnofficialState::Ready(list),
                Ok(Err(message)) => self.unofficial = UnofficialState::Failed(message),
                Err(TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
                Err(TryRecvError::Disconnected) => {
                    self.unofficial = UnofficialState::Failed(
                        "Could not look up the changes around the newest releases. Check \
                         your internet connection and try again."
                            .to_owned(),
                    );
                }
            }
        }

        let mut changed = false;
        match &self.versions {
            VersionsState::NotAsked | VersionsState::Fetching(_) => {
                ui.label(
                    egui::RichText::new("Looking up the available versions…")
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
            }
            VersionsState::Failed(message) => {
                let message = message.clone();
                deco::notice(ui, theme::EMBER, |ui| {
                    ui.label(&message);
                    self.support_buttons(ui, &message, None);
                });
                if deco::button(ui, true, egui::Button::new("Try again")).clicked() {
                    self.versions = VersionsState::NotAsked;
                }
            }
            VersionsState::Ready(catalog) => {
                let newest = self.newest_release_here(catalog);
                let selected_label = match &self.picked_version {
                    PickedVersion::NewestRelease => match &newest {
                        Some(Version::Release(tag)) if catalog.offline() => {
                            format!("Latest downloaded, {tag}")
                        }
                        Some(Version::Release(tag)) => format!("Latest {tag}"),
                        _ => "Latest release".to_owned(),
                    },
                    PickedVersion::Release(tag) => tag.clone(),
                    PickedVersion::Unofficial { label, .. } => label.clone(),
                    PickedVersion::Custom => "Custom branch, tag, or commit".to_owned(),
                };
                // Cloned out so the combo's closure can mutate the pick freely.
                let unofficial: Vec<civ5vp_core::UnofficialVersion> =
                    match (&self.show_unofficial, &self.unofficial) {
                        (true, UnofficialState::Ready(list)) => list.clone(),
                        _ => Vec::new(),
                    };
                let releases: Vec<String> = catalog.releases().to_vec();
                // Built from an id rather than `from_label`, so that the response is the
                // box alone: `from_label`'s covers the caption beside it too, and a plate
                // painted to that rectangle would run out across the panel. The caption is
                // drawn and tied on below, exactly as `from_label` would have.
                //
                // The blanking is undone at the top of the dropdown's own closure: the rows
                // in the list are ordinary widgets and need their real colours back to show
                // which one the pointer is on.
                let dropdown = ui.visuals().clone();
                ui.horizontal(|ui| {
                    let plate = deco::plate(ui);
                    let combo = ui
                        .scope(|ui| {
                            deco::blank_frames(ui);
                            egui::ComboBox::from_id_salt("version")
                                .selected_text(selected_label)
                                .show_ui(ui, |ui| {
                                    *ui.visuals_mut() = dropdown;
                                    if let Some(Version::Release(tag)) = &newest {
                                        changed |= ui
                                            .selectable_value(
                                                &mut self.picked_version,
                                                PickedVersion::NewestRelease,
                                                format!("Latest {tag}"),
                                            )
                                            .changed();
                                    }
                                    // Unofficial versions, newest first - the top entry is
                                    // what "latest development version" used to mean. The whole commit
                                    // message never fits a dropdown row, so the row truncates and the
                                    // full message is the hover text.
                                    for build in unofficial.iter().rev() {
                                        changed |= ui
                                            .selectable_value(
                                                &mut self.picked_version,
                                                PickedVersion::Unofficial {
                                                    label: build.label.clone(),
                                                    commit: build.commit.clone(),
                                                },
                                                format!(
                                                    "{} - {}",
                                                    build.label,
                                                    truncated(&build.summary, 44)
                                                ),
                                            )
                                            .tip(format!(
                                                "{}\n{}",
                                                build.summary,
                                                &build.commit[..build.commit.len().min(12)]
                                            ))
                                            .changed();
                                    }
                                    // The newest release is already the "Latest Release-…" entry.
                                    let newest_tag = match &newest {
                                        Some(Version::Release(tag)) => Some(tag.as_str()),
                                        _ => None,
                                    };
                                    for tag in releases
                                        .iter()
                                        .filter(|tag| Some(tag.as_str()) != newest_tag)
                                    {
                                        changed |= ui
                                            .selectable_value(
                                                &mut self.picked_version,
                                                PickedVersion::Release(tag.clone()),
                                                tag,
                                            )
                                            .changed();
                                    }
                                    changed |= ui
                                        .selectable_value(
                                            &mut self.picked_version,
                                            PickedVersion::Custom,
                                            "Custom branch, tag, or commit",
                                        )
                                        .changed();
                                })
                        })
                        .inner;
                    plate.settle(ui, &combo.response);
                    let caption = ui.label("Version");
                    combo.response.labelled_by(caption.id);
                });
                if self.picked_version == PickedVersion::Custom {
                    ui.horizontal(|ui| {
                        ui.label("Ref:");
                        changed |=
                            deco::text_field(ui, egui::TextEdit::singleline(&mut self.custom_ref))
                                .changed();
                    });
                }
                // Only where it can change anything. A Release ships the DLL it was built
                // with, and a typed ref might name one; every other pick compiles regardless,
                // and a box that does nothing is worse than no box.
                if matches!(
                    self.picked_version,
                    PickedVersion::NewestRelease
                        | PickedVersion::Release(_)
                        | PickedVersion::Custom
                ) {
                    // With the 64-bit patch the box compiles the patch's 64-bit DLL, with other
                    // tools and under Microsoft's licence terms for some of them (ADR-0023), so
                    // it says so rather than describing the 32-bit build.
                    let hover = if self.patch64.is_sixty_four_bit() {
                        "A release of the 64-bit patch comes with its 64-bit DLL. Tick this to \
                         compile that DLL here from source instead, with the same compiler \
                         (LLVM 19.1.7) and, where the release publishes it, the same \
                         optimisation profile. The 32-bit fallback DLL still comes from the \
                         release. The first build downloads about 1.6 GB of build tools \
                         (0.8 GB on Windows), including Microsoft C++ runtime and Windows SDK \
                         files under Microsoft licence terms. The compiled DLL plays the same \
                         game. If compiling fails, the release DLL is installed, and the result \
                         says why."
                    } else {
                        "A release comes with its DLL already built, so nothing needs \
                         compiling. Tick this to build it here instead. The first build \
                         downloads the build tools, which takes a while."
                    };
                    changed |= deco::checkbox(ui, &mut self.compile_dll, "Compile the DLL myself")
                        .tip(hover)
                        .changed();
                }
                deco::checkbox(
                    ui,
                    &mut self.show_unofficial,
                    "Unofficial versions - every change since the release before last",
                )
                .tip(
                    "Also lists every change merged since the release before last. 5.4.3.07 \
                     is the seventh change after Release-5.4.3. These are newer than the \
                     release, and less tested.",
                );
                if self.show_unofficial
                    && let UnofficialState::Ready(list) = &self.unofficial
                    && list.is_empty()
                {
                    // Master sitting exactly at the newest Release is normal right after
                    // one ships - say so, or an empty-looking toggle reads as broken.
                    ui.label(
                        egui::RichText::new("There are no unofficial versions to list yet.")
                            .small()
                            .color(theme::PARCHMENT_DIM),
                    );
                }
                if self.show_unofficial
                    && let UnofficialState::Failed(message) = &self.unofficial
                {
                    let message = message.clone();
                    deco::notice(ui, theme::EMBER, |ui| {
                        ui.label(&message);
                    });
                    if deco::button(ui, true, egui::Button::new("Try again")).clicked() {
                        self.unofficial = UnofficialState::NotAsked;
                    }
                }
            }
        }
        // Offline: what was downloaded before, which installs without GitHub - said, with a
        // way to look again once it is back.
        if matches!(&self.versions, VersionsState::Ready(catalog) if catalog.offline()) {
            ui.label(
                egui::RichText::new(OFFLINE_VERSIONS)
                    .small()
                    .color(theme::PARCHMENT_DIM),
            );
            if deco::button(ui, true, egui::Button::new("Try again")).clicked() {
                self.versions = VersionsState::NotAsked;
            }
        }
        changed
    }

    /// The concrete Version the picker means right now.
    ///
    /// `NewestRelease` needs the catalog; [`Self::can_install`] keeps the Install button
    /// disabled until it is there, so the fallback below is never what actually installs.
    fn effective_version(&self) -> Version {
        match &self.picked_version {
            PickedVersion::Release(tag) => Version::Release(tag.clone()),
            PickedVersion::Unofficial { label, commit } => Version::UnofficialBuild {
                label: label.clone(),
                commit: commit.clone(),
            },
            PickedVersion::Custom => Version::ArbitraryRef(self.custom_ref.trim().to_owned()),
            // A Release with no name, until the catalog says which one. `can_install`
            // keeps it off the install path; if it ever got there the source provider would
            // refuse it by name, which is the right failure. It must not fall back to
            // `master` - "latest release" quietly installing the development version is the
            // one wrong answer available here.
            PickedVersion::NewestRelease => match &self.versions {
                VersionsState::Ready(catalog) => self
                    .newest_release_here(catalog)
                    .unwrap_or_else(|| Version::Release(String::new())),
                _ => Version::Release(String::new()),
            },
        }
    }

    /// Whether the Install button means what the screen says it means.
    fn can_install(&self) -> bool {
        // Nor while a Multiplayer job writes the MODS folder or reads the pack: a build then
        // read half-copied mods, and a Share zipped a pack being replaced (found 2026-12-05).
        if self.busy() || self.writing() {
            return false;
        }
        // "Latest release" must not quietly install something else while the lookup is
        // still out (or failed) - wait until the catalog says which release that is. Unless
        // nothing is taken from a release at all: a pack of the player's own mods alone
        // needs no Version, so it need not wait for one.
        let waits_for_the_release = self.flavor.includes_community_patch()
            && self.source_choice == SourceChoice::GitHub
            && self.picked_version == PickedVersion::NewestRelease
            && !matches!(&self.versions, VersionsState::Ready(_));
        // Nor before it is known whether there is a 64-bit patch for it: the install would
        // otherwise not know whether to put one in.
        let waits_for_the_patch = self.configuration().patch64.is_sixty_four_bit()
            && matches!(self.patch64_lookup(), civ5vp_core::Patch64Lookup::Pending);
        !(waits_for_the_release || waits_for_the_patch)
    }

    /// The storage panel: where the App Data Store is, how large it is, and
    /// the one button that clears it. Everything it shows and does comes from
    /// [`AppDataStore`]; the game is never involved.
    fn storage_section(&mut self, ui: &mut egui::Ui) {
        let location = display_path(self.store.root());
        let mut open = self.storage_open;
        let shown = deco::fold(ui, "Storage", &mut open, |ui| {
            if self.store_size.is_none() {
                self.store_size = Some(self.store.size_on_disk());
            }
            ui.label(
                egui::RichText::new(format!(
                    "The installer keeps its downloads, build files and settings in \
                         {location}. They take up {} now.",
                    human_size(self.store_size.unwrap_or(0)),
                ))
                .small(),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let busy = self.busy();
                if deco::button(ui, !busy, egui::Button::new("Clear stored data"))
                    .tip(
                        "Deletes the downloads, build tools and caches kept here. The next \
                         install downloads them again.",
                    )
                    .clicked()
                {
                    match self.store.clear() {
                        Ok(()) => {
                            // The settings are not what the button clears: written back at
                            // once, the player's Mod Groups with them - not left to the next
                            // change, which may never come.
                            self.remember();
                            self.store_size = None;
                            self.store_note = Some(
                                "Cleared. The next install downloads and sets up everything \
                                 again. The saved copy of the original Lua engine was kept: \
                                 it is the only copy."
                                    .to_owned(),
                            );
                        }
                        Err(problem) => {
                            crate::log_detail(&problem.log_detail());
                            self.status = Status::Failed {
                                message: problem.user_message(),
                                uninstall_first: false,
                                help: None,
                            };
                        }
                    }
                }
                if deco::button(ui, true, egui::Button::new("Recalculate size")).clicked() {
                    self.store_size = None;
                }
            });
            if let Some(note) = &self.store_note {
                ui.label(egui::RichText::new(note).small().color(theme::LAUREL));
            }
            ui.label(
                egui::RichText::new(
                    "Clearing never touches the game or its mods, only this folder.",
                )
                .small()
                .color(theme::PARCHMENT_DIM),
            );
        });
        // While the panel is closed the size is left unknown, so a 5 GB walk does not run
        // just to draw a collapsed header - and a stale number never lingers either.
        self.storage_open = open;
        if shown.is_none() {
            self.store_size = None;
        }
    }

    /// The copy/open row every failure surface carries. `headline` is what the notice says;
    /// "Copy details" puts it on the clipboard plus the tail of the log file - enough for a
    /// useful report, small enough to paste anywhere.
    ///
    /// With `uninstall` set, the row opens with Uninstall, the fix the notice asks for - greyed
    /// out while the game is up (`Some(true)`). Returns whether it was clicked.
    fn support_buttons(&self, ui: &mut egui::Ui, headline: &str, uninstall: Option<bool>) -> bool {
        let mut clicked = false;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if let Some(game_up) = uninstall {
                clicked = deco::button(ui, !game_up, egui::Button::new("Uninstall"))
                    .tip(if game_up {
                        GAME_IN_THE_WAY
                    } else {
                        "Removes everything the installer put in the game."
                    })
                    .clicked();
            }
            if deco::button(ui, true, egui::Button::new("Copy details"))
                .tip("Copies this message and the end of the log, to paste into a bug report.")
                .clicked()
            {
                ui.ctx().copy_text(self.log_text_for_report(headline));
            }
            if deco::button(ui, true, egui::Button::new("Open log"))
                .tip("Opens the log of everything the installer did.")
                .clicked()
            {
                self.open_log();
            }
            if let Some(path) = crate::log_file() {
                ui.label(
                    egui::RichText::new(display_path(path))
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
            }
        });
        clicked
    }

    fn log_text_for_report(&self, headline: &str) -> String {
        let mut report = headline.to_owned();
        if let Some(path) = crate::log_file()
            && let Ok(contents) = std::fs::read_to_string(path)
        {
            let lines: Vec<&str> = contents.lines().collect();
            let tail = lines.len().saturating_sub(120);
            report.push_str("\n\n--- log tail ---\n");
            for line in &lines[tail..] {
                report.push_str(line);
                report.push('\n');
            }
        }
        report
    }

    fn open_log(&self) {
        if let Some(path) = crate::log_file() {
            crate::open_path(path);
        }
    }

    /// Dev mode is "building from your own checkout": a Local Repo has been named, in the
    /// field or remembered from last time. What Dev mode *permits* is the Core's ruling;
    /// this only decides which widgets are worth drawing.
    fn dev_mode(&self) -> bool {
        self.source_choice == SourceChoice::OwnCheckout
    }

    /// What an install takes: the choices as the Core settles them.
    fn configuration(&self) -> InstallConfiguration {
        let mut configuration = self.settled_choices();
        // "Latest" is the release a ticked mod is made for, where it brings programs for one.
        if let Some(taken) = self.patch64_for_a_mod() {
            configuration.patch64 = taken.choice;
        }
        configuration
    }

    /// The release of the 64-bit patch taken instead of the latest for a ticked mod.
    fn patch64_for_a_mod(&self) -> Option<civ5vp_core::Patch64ForMod> {
        self.extra_mods_scan
            .patch64_for_a_mod(&self.settled_choices(), self.patch64_lookup())
    }

    fn settled_choices(&self) -> InstallConfiguration {
        let source = match self.source_choice {
            SourceChoice::OwnCheckout => InstallationSource::LocalRepo {
                path: PathBuf::from(self.source_folder.trim()),
            },
            SourceChoice::GitHub => InstallationSource::UpstreamCache {
                version: self.effective_version(),
            },
        };
        let mut configuration = self.choices_from(source);
        // Installed with the 64-bit patch where there is one for it; 32-bit where not, which
        // the card says - the Core's ruling, the player's preference kept as made.
        configuration.patch64 = self
            .core
            .settled_patch64(&configuration, self.patch64_lookup());
        configuration
    }

    /// The page's choices with `source`, the 64-bit patch as the player prefers it - before
    /// the Core settles whether the patch goes in.
    fn choices_from(&self, source: InstallationSource) -> InstallConfiguration {
        InstallConfiguration {
            source,
            flavor: self.flavor.clone(),
            forty_three_civs: self.forty_three_civs,
            install_mode: self.install_mode,
            // Baked in only by a pack. As mods, the player's own are ticked at Play instead,
            // and the install only checks them beside what it puts in.
            extra_mods: if self.install_mode == InstallMode::Modpack {
                self.extra_mods_picked.clone()
            } else {
                self.mods_menu_ticked()
            },
            // The checkbox, translated. Untouched it asks for the engine the game shipped
            // with - what a Replaced File costs is the Core's business, but whether one is
            // wanted at all is the player's, and silence means no.
            luajit: if self.luajit {
                LuaJitEngine::LuaJit
            } else {
                LuaJitEngine::Stock
            },
            menu_theme: if self.silent_menu {
                MenuTheme::Silent
            } else {
                MenuTheme::Stock
            },
            // Sent as chosen, even when Dev mode is off and the checkbox is not drawn:
            // which Build Configurations are legal with which sources is the Core's ruling,
            // and it refuses an illegal pair with a sentence.
            build_configuration: self.build_configuration,
            // Likewise: whether a Version has a Shipped DLL worth taking is settled by the
            // Core once the sources are in hand, so the box only ever says "compile anyway".
            dll_source: if self.compile_dll {
                DllSource::AlwaysCompile
            } else {
                DllSource::ShippedWhenCurrent
            },
            patch64: self.patch64.clone(),
        }
    }

    /// The Release "Latest release" stands for: the newest, or with the 64-bit patch chosen,
    /// the newest the patch has a release for - the Core's ruling.
    fn newest_release_here(&self, catalog: &civ5vp_core::VersionCatalog) -> Option<Version> {
        let choices = self.choices_from(InstallationSource::UpstreamCache {
            version: Version::Release(String::new()),
        });
        self.core
            .newest_release_for(&choices, catalog.releases(), self.patch64_lookup())
            .map(Version::Release)
    }

    /// The line under the version list about a newer Release and the 64-bit patch, when there
    /// is one to say.
    fn patch64_release_news(&mut self) -> Option<String> {
        let VersionsState::Ready(catalog) = &self.versions else {
            return None;
        };
        if self.source_choice != SourceChoice::GitHub || catalog.offline() {
            return None;
        }
        let picked = match &self.picked_version {
            PickedVersion::NewestRelease => None,
            PickedVersion::Release(tag) => Some(tag.as_str()),
            _ => return None,
        };
        let picked = picked.map(str::to_owned);
        let releases = catalog.releases().to_vec();
        let in_game = self.installed_patch64_label().filter(|label| !label.is_empty());
        let choices = self.choices_from(InstallationSource::UpstreamCache {
            version: Version::Release(String::new()),
        });
        self.core.patch64_release_news(
            &choices,
            picked.as_deref(),
            in_game.as_deref(),
            &releases,
            self.patch64_lookup(),
        )
    }

    fn start_install(&mut self) {
        if self.writing() {
            return;
        }
        self.look_for_the_game();
        if self.game_in_the_way() {
            return;
        }
        // Build tools nobody agreed to yet are asked about first; yes comes back here.
        if self.build_tools_need_agreeing() {
            self.notices.asking_about_build_tools = true;
            return;
        }
        // The folders are judged before anything is fetched, built, or written, and the
        // judgement is the Core's.
        let folders = match &self.resolved {
            Ok(folders) => folders.clone(),
            Err(explanation) => {
                self.status = Status::Failed {
                    message: explanation.clone(),
                    uninstall_first: false,
                    help: None,
                };
                return;
            }
        };

        let configuration = self.configuration();
        let plan = match self.core.plan(&configuration, &folders) {
            Ok(plan) => plan,
            Err(error) => {
                crate::log_detail(&error.log_detail());
                self.status = Status::Failed {
                    message: error.user_message(),
                    uninstall_first: false,
                    help: None,
                };
                return;
            }
        };

        // Said as a player would: what is now in the game, not its folders - those the
        // Activity log lists, as the install reports them.
        let headline = match (configuration.install_mode, &configuration.flavor) {
            (InstallMode::Modpack, _) => "Done: the modpack is built.",
            (_, Flavor::VoxPopuli { .. }) => "Done: Vox Populi is installed.",
            (_, Flavor::CommunityPatch) => "Done: the Community Patch is installed.",
            (_, Flavor::OwnModsOnly) => "Done: the modpack is built.",
        };
        let (progress_sender, progress) = channel();
        let (result_sender, result) = channel();
        let core = Arc::clone(&self.core);
        let cancel = civ5vp_core::CancelToken::new();
        let token = cancel.clone();
        // The patch's releases as the page has them: the install puts in what it offered.
        let patch64_releases = self.patch64_catalog().cloned();
        std::thread::spawn(move || {
            let reporter = ProgressReporter::to_channel(progress_sender).cancellable(token);
            let finished = core.execute_with(&plan, patch64_releases, &reporter).map(|outcome| {
                let names: Vec<_> = outcome
                    .deployed
                    .iter()
                    .map(|folder| folder.label())
                    .collect();
                crate::log_detail(&format!("Installed {}.", names.join(", ")));
                Finished::Run {
                    summary: headline.to_owned(),
                    mods_to_tick: outcome.mods_to_tick(),
                    validation: outcome.validation,
                    causes: outcome.validation_causes,
                    overwritten: outcome.overwritten,
                    failed_files: outcome.failed_files,
                }
            });
            let _ = result_sender.send(finished);
        });

        // How long the same install took last time: the frames of the main button turn by the
        // share of it gone, from rest.
        let last_time = Some(self.core.expected_install_time(&configuration));
        if let Some(ctx) = &self.drawn_on {
            deco::turn_frames_by_install(ctx, 0.0);
        }
        self.activity.clear();
        self.cancelled = false;
        self.status = Status::Installing;
        self.running = Some(RunningInstall {
            progress,
            result,
            started: std::time::Instant::now(),
            cancel: Some(cancel),
            timed: Some((configuration, last_time)),
            stage: None,
        });
    }

    /// Whether a worker is running: nothing else may start meanwhile.
    /// Something is writing the game, the MODS folder, the program or a file it keeps: an
    /// install or Uninstall, a Check, a download, the installer's own update, or one of the
    /// Multiplayer jobs.
    fn writing(&self) -> bool {
        self.running.is_some()
            || !self.opening_shared.due(Duration::ZERO)
            || !self.sharing.due(Duration::ZERO)
            || !self.mod_part_setting.due(Duration::ZERO)
    }

    /// The window's close waits for what is writing. The process ended with the window, and
    /// its worker with it: mid-Sync, mid-Uninstall, or with this program's file half replaced,
    /// leaving the half-written game Cancel is refused to never leave (found 2026-12-05). A run
    /// that can still be cancelled is cancelled; one that cannot is waited for; then the
    /// window closes by itself.
    fn hold_the_window_open(&mut self, ctx: &egui::Context) {
        let writing = self.writing();
        if writing && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !self.closing {
                self.closing = true;
                let cancelled = self
                    .running
                    .as_ref()
                    .and_then(|run| run.cancel.as_ref())
                    .is_some_and(civ5vp_core::CancelToken::cancel);
                if cancelled {
                    self.activity
                        .push("Cancelling: stopping at the next safe point.".to_owned());
                }
            }
        }
        if self.closing {
            if writing {
                ctx.request_repaint_after(Duration::from_millis(200));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn busy(&self) -> bool {
        matches!(
            self.status,
            Status::Installing | Status::Checking | Status::Downloading
        )
    }

    /// Check the Local Repo (ticket 24): the same worker shape as an install, and nothing is
    /// written into the checkout or the game.
    fn start_check(&mut self) {
        let folders = match &self.resolved {
            Ok(folders) => folders.clone(),
            Err(explanation) => {
                self.status = Status::Failed {
                    message: explanation.clone(),
                    uninstall_first: false,
                    help: None,
                };
                return;
            }
        };
        let plan = match self.core.plan(&self.configuration(), &folders) {
            Ok(plan) => plan,
            Err(error) => {
                crate::log_detail(&error.log_detail());
                self.status = Status::Failed {
                    message: error.user_message(),
                    uninstall_first: false,
                    help: None,
                };
                return;
            }
        };
        let (progress_sender, progress) = channel();
        let (result_sender, result) = channel();
        let core = Arc::clone(&self.core);
        std::thread::spawn(move || {
            let reporter = ProgressReporter::to_channel(progress_sender);
            let finished = core.check_local_repo(&plan, &reporter).map(Finished::Check);
            let _ = result_sender.send(finished);
        });

        self.activity.clear();
        self.cancelled = false;
        self.status = Status::Checking;
        self.running = Some(RunningInstall {
            progress,
            result,
            started: std::time::Instant::now(),
            cancel: None,
            timed: None,
            stage: None,
        });
    }

    /// Back to an unmodded game in one click. Same worker shape as an
    /// install; what gets removed is the Core's ruling.
    fn start_uninstall(&mut self) {
        if self.writing() {
            return;
        }
        self.look_for_the_game();
        if self.game_running || self.game_starting() {
            return;
        }
        let folders = match &self.resolved {
            Ok(folders) => folders.clone(),
            Err(explanation) => {
                self.status = Status::Failed {
                    message: explanation.clone(),
                    uninstall_first: false,
                    help: None,
                };
                return;
            }
        };

        let (progress_sender, progress) = channel();
        let (result_sender, result) = channel();
        let core = Arc::clone(&self.core);
        std::thread::spawn(move || {
            let reporter = ProgressReporter::to_channel(progress_sender);
            let finished = core.uninstall(&folders, &reporter).map(|outcome| {
                let summary = if outcome.removed.is_empty() && outcome.removed_files.is_empty() {
                    "Nothing was installed, so the game is already unmodded."
                        .to_owned()
                } else {
                    let names: Vec<_> = outcome
                        .removed
                        .iter()
                        .map(|folder| folder.label())
                        .collect();
                    format!(
                        "Removed {}. The game is back to how it was.",
                        names.join(", ")
                    )
                };
                Finished::Run {
                    summary,
                    validation: Vec::new(),
                    causes: Vec::new(),
                    overwritten: Vec::new(),
                    failed_files: Vec::new(),
                    mods_to_tick: Vec::new(),
                }
            });
            let _ = result_sender.send(finished);
        });

        // Nothing installed after it: the frames turn back to rest.
        if let Some(ctx) = &self.drawn_on {
            deco::turn_frames_by_install(ctx, 0.0);
        }
        self.activity.clear();
        self.cancelled = false;
        self.status = Status::Installing;
        self.running = Some(RunningInstall {
            progress,
            result,
            started: std::time::Instant::now(),
            cancel: None,
            timed: None,
            stage: None,
        });
    }

    /// Drain whatever the worker thread has produced since the last frame.
    /// Read the game's pictures for the skin whenever the game folder settles on a new game,
    /// and drop them when it no longer names one. Read on a thread of their own - a 9 MB
    /// archive member from a spinning disk is not a frame's work - and handed to the skin when
    /// they arrive, if the folder still names the game they were read from.
    fn keep_art(&mut self, ctx: &egui::Context) {
        if let Some(loading) = &self.art.loading
            && let Ok((root, art)) = loading.try_recv()
        {
            self.art.loading = None;
            if self.art.read_for.as_ref() == Some(&root) {
                deco::install_art(ctx, art);
            }
        }
        if !self.art.wanted {
            return;
        }
        let root = self
            .resolved
            .as_ref()
            .ok()
            .map(|folders| folders.game_root.clone());
        if root == self.art.read_for {
            return;
        }
        self.art.read_for.clone_from(&root);
        deco::remove_art(ctx);
        let Some(root) = root else {
            return;
        };
        let (send, receive) = channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let art = crate::game_art::GameArt::read(&root);
            let _ = send.send((root, art));
            repaint.request_repaint();
        });
        self.art.loading = Some(receive);
    }

    fn poll(&mut self) {
        let Some(mut run) = self.running.take() else {
            return;
        };

        let mut lines = Vec::new();
        while let Ok(event) = run.progress.try_recv() {
            run.stage = Some(event.stage);
            lines.push(activity_line(&event));
        }
        // The frames of the main button, turned by how far the install has come.
        if let (Some((_, last)), Some(ctx)) = (&run.timed, &self.drawn_on) {
            let expected = last.unwrap_or_default();
            let share = civ5vp_core::install_share(expected, run.started.elapsed());
            deco::turn_frames_by_install(ctx, share);
        }

        let result = run.result.try_recv();
        if !matches!(result, Err(TryRecvError::Empty)) {
            // Whatever it came to, a run has changed what is on the disk: the folders the
            // page remembers looking at are looked at again.
            if let Some(ctx) = &self.drawn_on {
                forget_folders(ctx);
            }
            self.patch64_installed = None;
        }
        let finished = match result {
            Ok(Ok(Finished::Check(report))) => {
                self.status = Status::Checked(report);
                self.reveal_result = true;
                true
            }
            Ok(Ok(Finished::Run {
                summary,
                validation,
                causes,
                overwritten,
                failed_files,
                mods_to_tick,
            })) => {
                self.status = Status::Installed {
                    summary,
                    validation,
                    causes,
                    overwritten,
                    failed_files,
                };
                if !mods_to_tick.is_empty() {
                    self.tick_deployed_mods(&mods_to_tick);
                }
                // The run cleared the cache, and with it the Mods menu's ticks.
                self.look_for_ticks_beside_the_pack();
                // A finished Deployment is the moment the first-run warning can stop
                // being true - ask again rather than guess.
                self.first_run_note = self.core.first_run_expectation();
                self.patch64_first_run_note = self.core.patch64_first_run_expectation();
                // An install has just changed what is deployed, so the cached label is stale.
                self.installed_version_for = None;
                // The configuration that worked is the one worth starting from next time.
                self.remember();
                // An install, done: its length is the measure of the next of the same, and
                // the frames are in line, and stay so (owner, 2026-12-02).
                if let Some((configuration, _)) = &run.timed {
                    self.core
                        .record_install_time(configuration, run.started.elapsed());
                    if let Some(ctx) = &self.drawn_on {
                        deco::turn_frames_by_install(ctx, 1.0);
                    }
                }
                true
            }
            Ok(Ok(Finished::InstallerUpdated { tag })) => {
                self.status = Status::Ready;
                self.installer_updated = Some(tag);
                true
            }
            Ok(Ok(Finished::Mod {
                mut said,
                warning,
                replaced,
            })) => {
                self.status = Status::Ready;
                if replaced && self.install_mode == InstallMode::Modpack {
                    said.push_str(
                        " The modpack keeps the old version until it is built again.",
                    );
                }
                self.launch_note = Some((said, warning));
                // What was known of its authors' versions is of the mod before: asked again.
                self.mod_updates.clear();
                self.mod_updates_asking = Background::default();
                // What is in the MODS folder has changed: the list and the catalogue follow.
                self.refresh_launch_list();
                self.refresh_extra_mods();
                true
            }
            // Not a failure: the player asked, and the game was not touched.
            Ok(Err(InstallError::Cancelled)) => {
                crate::log_detail(&InstallError::Cancelled.log_detail());
                self.status = Status::Ready;
                self.cancelled = true;
                true
            }
            Ok(Err(error)) => {
                crate::log_detail(&error.log_detail());
                self.status = Status::Failed {
                    message: error.user_message(),
                    uninstall_first: error.asks_for_uninstall(),
                    help: error.help(),
                };
                true
            }
            Err(TryRecvError::Empty) => false,
            // The worker died without sending a result, so there is no Core error to quote -
            // this is the one message the shell has to author itself.
            Err(TryRecvError::Disconnected) => {
                self.status = Status::Failed {
                    message: "This stopped unexpectedly - check the log for what happened."
                        .to_owned(),
                    uninstall_first: false,
                    help: None,
                };
                true
            }
        };

        if finished {
            // An install that failed or was cancelled leaves the frames to turn back to rest.
            if run.timed.is_some()
                && !matches!(self.status, Status::Installed { .. })
                && let Some(ctx) = &self.drawn_on
            {
                deco::turn_frames_by_install(ctx, 0.0);
            }
            // What the game holds may have just changed: the state asked before it - kept up
            // to `GAME_POLL` - would show the button as it was before the run for a moment
            // (owner, 2026-12-01). Asked again on the next draw.
            self.deployment = None;
            self.installed_now = None;
            // The pack may be another now: its code is worked out again.
            self.pack_code_due = true;
            // Only an install that finished is the shared pack built: a cancelled or failed
            // one, a Check, an Uninstall or a mod download is not, and the button went back to
            // Play over a pack that is not the shared one (found 2026-12-05).
            if run.timed.is_some()
                && matches!(self.status, Status::Installed { .. })
                && let Some((_, built)) = &mut self.shared_expected
            {
                *built = true;
            }
            // The worker reports its result last, but events it sent just before that may
            // still be sitting in the channel. Without this the tail of Sync - the lines
            // saying what was actually installed - would be dropped.
            while let Ok(event) = run.progress.try_recv() {
                lines.push(activity_line(&event));
            }
            // A failed run that signs off with "Finished" is how a user comes to believe the
            // mod is installed when it is not - the red notice above says otherwise, but the
            // last line of the log is what gets read and reported.
            let elapsed = elapsed_label(run.started.elapsed());
            lines.push(match &self.status {
                Status::Ready if self.cancelled => {
                    format!("Cancelled after {elapsed}. The game is unchanged.")
                }
                Status::Failed { .. } => format!("Stopped after {elapsed} without finishing."),
                _ => format!("Finished in {elapsed}."),
            });
        }

        self.activity.extend(lines);
        if !finished {
            self.running = Some(run);
        }
    }
}

/// What a Launch's write did, for the log file.
fn log_launch(outcome: &civ5vp_core::LaunchOutcome) {
    let ticks: Vec<String> = outcome
        .ticks
        .ticks
        .iter()
        .map(|tick| format!("{} v{}", tick.id, tick.version))
        .collect();
    crate::log_detail(&format!("launch: ticked {}", ticks.join(", ")));
    if !outcome.unticked.is_empty() {
        crate::log_detail(&format!(
            "launch: unticked beside the modpack, which holds them: {}",
            outcome.unticked.join(", ")
        ));
    }
    // Ticks a write left, as the game has them: with a modpack, the mods outside it.
    if outcome.ticks.ticks.is_empty() && !outcome.written.ticked.is_empty() {
        let left: Vec<String> = outcome
            .written
            .ticked
            .iter()
            .map(|tick| format!("{} v{}", tick.id, tick.version))
            .collect();
        crate::log_detail(&format!(
            "launch: left ticked in the Mods menu, as the game has them: {}",
            left.join(", ")
        ));
    }
    for dropped in &outcome.ticks.dropped {
        crate::log_detail(&format!("launch: left unticked - {dropped}"));
    }
    for tick in &outcome.written.registered {
        crate::log_detail(&format!(
            "launch: {} v{} was not registered in the game's mods database yet; added its row",
            tick.id, tick.version
        ));
    }
}

/// A line of small print under a mod's row, lined up with its name.
/// Under a mod the player asked to remove: what would go, and the two answers - or why it
/// cannot. `Some(true)` to move it to the trash, `Some(false)` to keep it.
fn removal_question(
    ui: &mut egui::Ui,
    name: &str,
    removal: &Result<civ5vp_core::ModToRemove, String>,
) -> Option<bool> {
    let removal = match removal {
        Ok(removal) => removal,
        Err(why) => {
            note_under_mod(ui, why);
            return None;
        }
    };
    let others: Vec<&str> = removal
        .mods
        .iter()
        .map(|(_, other)| other.as_str())
        .filter(|other| *other != name)
        .collect();
    let mut question = format!(
        "Move its folder, \"{}\", to the trash?",
        removal.folder
    );
    if !others.is_empty() {
        question.push_str(&format!(" {} goes with it: it is in the same folder.", others.join(", ")));
    }
    note_under_mod(ui, &question);
    let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
    let mut answer = None;
    ui.horizontal(|ui| {
        ui.add_space(indent);
        // Keeping it is what nothing changes: on the left (the default choice goes leftmost).
        if deco::button(ui, true, egui::Button::new(egui::RichText::new(KEEP_MOD).small()))
            .clicked()
        {
            answer = Some(false);
        }
        if deco::button(
            ui,
            true,
            egui::Button::new(egui::RichText::new(MOVE_MOD_TO_TRASH).small()),
        )
        .clicked()
        {
            answer = Some(true);
        }
    });
    answer
}

fn note_under_mod(ui: &mut egui::Ui, clause: &str) {
    let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: indent as i8,
            ..egui::Margin::ZERO
        })
        .show(ui, |ui| {
            let _ = ui
                .label(
                    egui::RichText::new(sentence_case(clause))
                        .small()
                        .color(theme::PARCHMENT_DIM),
                )
                .blocks_rays(ui);
        });
}

/// One line of the run for the activity log - and for the log file too, if it asks to be kept.
fn activity_line(event: &ProgressEvent) -> String {
    let line = format!("{}: {}", event.stage.label(), event.message);
    if event.heads_up {
        crate::log_detail(&line);
    }
    line
}

/// What one folder row reported this frame.
#[derive(Default)]
struct FolderRow {
    /// The text in the box changed.
    edited: bool,
    /// `Browse` was clicked.
    browse: bool,
    /// `Open` was clicked - show this folder in the machine's own file manager.
    open: bool,
}

/// The three captions the folder rows carry, and the source of truth for how wide their
/// column is. A row whose caption is not in this list would be measured against a column
/// sized without it, and would line up with nothing - so add here as well as at the call
/// site.
const GAME_FOLDER_CAPTION: &str = "Civilization V game folder";
const DOCUMENTS_CAPTION: &str = "Civilization 5 Documents folder";
const CHECKOUT_CAPTION: &str = "Vox Populi repository folder";
const FOLDER_CAPTIONS: [&str; 3] = [GAME_FOLDER_CAPTION, DOCUMENTS_CAPTION, CHECKOUT_CAPTION];

/// How wide the caption column has to be: the widest of the three, measured in the font the
/// window is actually using.
///
/// Measured rather than written down. A constant that clears the longest caption by six
/// points today stops clearing it the moment the font, its size, or the user's scaling
/// changes - and what it fails into is a caption sitting on top of the path box.
fn caption_column(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    FOLDER_CAPTIONS
        .iter()
        .map(|caption| {
            ui.painter()
                .layout_no_wrap((*caption).to_owned(), font.clone(), theme::PARCHMENT)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        .ceil()
}

/// The fixed width the button is given. The path box takes what is left, and a box sized from
/// the space around it, inside a container sized from the box, is a feedback loop that
/// settles at a different width on every row.
const BROWSE_BUTTON_WIDTH: f32 = 48.0;

/// `Open` is the shorter word, and is given the width that word needs rather than `Browse`'s:
/// two buttons of equal width read as a pair of equal offers, and these are not - one corrects
/// the box, the other is a convenience.
const OPEN_BUTTON_WIDTH: f32 = 40.0;

/// The button's own padding, tighter than the page's: it is a small control beside a box, not
/// one of the page's own buttons, and at the page's padding it stands taller than the box it
/// belongs to.
const BROWSE_BUTTON_PADDING: egui::Vec2 = egui::vec2(3.0, 1.0);

/// How tall the button is: a little under the path box beside it, so the box stays the thing
/// the row is about.
const BROWSE_BUTTON_HEIGHT: f32 = 24.0;

/// The narrowest the path box is allowed to get before the row simply overflows. A window
/// squeezed below this has bigger problems than a clipped path.
const MIN_PATH_WIDTH: f32 = 160.0;

/// One row of the folder panel: a caption, the box it names, and the button that opens a
/// file browser for it.
///
/// The caption and the box are tied together for AccessKit, so a screen reader announces the
/// box by its caption - which is also how the shell tests find it, meaning they reach the
/// field the same way a user does. The button reads only `Browse` on screen, because three
/// of them stacked read as a column rather than as three separate offers; its *accessible*
/// name says which folder it is for, so a screen reader - and the tests - can tell the three
/// apart without the window having to.
fn folder_field(ui: &mut egui::Ui, caption: &str, value: &mut String) -> FolderRow {
    let mut row = FolderRow::default();
    let caption_width = caption_column(ui);
    // Measured out here, from the panel, rather than inside the row: a horizontal layout
    // reports the width it *could* grow to, and a row sized from that grows the panel it is
    // in, one row at a time, until nothing lines up with anything.
    let gap = ui.spacing().item_spacing.x;
    // The row fills the panel's content width exactly: caption, gap, box, gap, button. Going
    // over it is not a small mistake - the panel grows to fit the row, which widens the
    // content area, which widens the row again, and every panel on the page ends up drawn
    // out under the page's scroll bar.
    let width = (ui.available_width()
        - caption_width
        - BROWSE_BUTTON_WIDTH
        - OPEN_BUTTON_WIDTH
        - 3.0 * gap)
        .max(MIN_PATH_WIDTH);
    let height = ui.spacing().interact_size.y;
    ui.horizontal(|ui| {
        let label = ui
            .allocate_ui_with_layout(
                egui::vec2(caption_width, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    // Without this the caption column shrink-wraps its text, and the three
                    // rows - whose captions are three different lengths - line up with
                    // nothing at all.
                    ui.set_min_width(caption_width);
                    ui.label(caption)
                },
            )
            .inner;
        let field = deco::text_field(ui, egui::TextEdit::singleline(value).desired_width(width))
            .labelled_by(label.id);
        ui.spacing_mut().button_padding = BROWSE_BUTTON_PADDING;
        let browse = deco::button(
            ui,
            true,
            egui::Button::new(egui::RichText::new(CHOOSE_LABEL).small())
                .min_size(egui::vec2(BROWSE_BUTTON_WIDTH, BROWSE_BUTTON_HEIGHT)),
        );
        let spoken = format!("{CHOOSE_LABEL} the {caption}");
        ui.ctx().accesskit_node_builder(browse.id, |node| {
            node.set_label(spoken.clone());
        });
        // Live off the box rather than off the last resolved folders: a player who has just
        // pasted a path expects the button to work, and one who has half-typed one expects it
        // not to. `is_dir` answers both, and an empty box is simply not a folder.
        let openable = dir_there(ui.ctx(), Path::new(value.trim()));
        let open = deco::button(
            ui,
            openable,
            egui::Button::new(egui::RichText::new(OPEN_LABEL).small())
                .min_size(egui::vec2(OPEN_BUTTON_WIDTH, BROWSE_BUTTON_HEIGHT)),
        );
        let spoken_open = format!("{OPEN_LABEL} the {caption}");
        ui.ctx().accesskit_node_builder(open.id, |node| {
            node.set_label(spoken_open.clone());
        });
        row = FolderRow {
            edited: field.changed(),
            browse: browse.clicked(),
            open: open.clicked(),
        };
    });
    row
}

/// The option under More options for how Play starts the game.
pub const START_THROUGH_STEAM: &str = "Start the game through Steam";

const START_THROUGH_STEAM_TIP: &str = "Play asks Steam to start the game, as Steam's own Play \
     button does: Steam's overlay works (Shift+Tab, F12 screenshots, the game's 'Invite \
     friends'). Untick it to start the game directly: several seconds faster, without the \
     overlay. It needs Steam open: with Steam closed, Play goes through Steam anyway. The \
     game runs in DirectX 11 and Steam counts the time played either way.";

/// What the second button says on screen. Like `Browse`, its accessible name adds the folder,
/// because three `Open`s stacked read as a column rather than as three separate offers.
const OPEN_LABEL: &str = "Open";
/// The two ways the selection reaches the game, as the card names them.
/// The card's section of everything that goes into the game: Vox Populi first, then your mods.
pub const MODS_HEADING: &str = "Mods";
/// The editions' words on their cards, in [`flavor_choices`]' order: short enough for four in
/// a row. A screen reader hears the whole name, the choice's label.
const FLAVOR_SHOWN: [&str; 4] =
    ["Vox Populi + EUI", "Vox Populi", "Community Patch", "Only other mods"];
/// Over the player's mods besides Vox Populi, under its block.
pub const OTHER_MODS_HEADING: &str = "Other mods";
pub const MODS_MENU_CHOICE: &str = "Through the Mods menu";
/// The small button under a running game, its warning, and the button that does it.
pub const FORCE_CLOSE: &str = "Force-close the game";
/// The save is the risk, not the cache (kill tests on a test copy, 2026-12-05): the game writes
/// a save over the file in place, and one killed mid-write was left empty - an autosave being
/// written, or a quicksave over the last. A kill mid-way through the cache's databases left a
/// journal SQLite rolls back, and the next start built them again and played on.
pub const FORCE_CLOSE_WARNING: &str = "Force-close the game?\nIt ends at once, without saving: \
                                       everything since your last save is lost, and a save \
                                       being written at that moment is lost too.";
pub const FORCE_CLOSE_CONFIRM: &str = "Force-close";
/// How long after a force-close the game may take to be seen closed - Wine and Steam end after
/// it - before the button is offered again.
const FORCE_CLOSE_GIVES_UP: Duration = Duration::from_secs(20);
/// More options' button that empties the game's cache folder, and what it says of itself.
pub const CLEAR_CACHE: &str = "Clear the game cache";
const CLEAR_CACHE_TIP: &str = "Empties the cache folder of the game, which the game builds again \
                               at the next start. That start takes a little longer. It often \
                               helps when the game acts strangely after a crash or a change of \
                               mods. Saves and settings are not touched. The ticks in the Mods \
                               menu are cleared: press 'Play' to tick them again.";
/// [`CLEAR_CACHE_TIP`] with a modpack in the game, where Play ticks nothing.
const CLEAR_CACHE_TIP_MODPACK: &str = "Empties the cache folder of the game, which the game \
                                       builds again at the next start. That start takes a \
                                       little longer. It often helps when the game acts \
                                       strangely after a crash or a change of mods. Saves and \
                                       settings are not touched. The modpack loads as before, \
                                       but the mods ticked in the Mods menu beside it are \
                                       unticked: they are named here afterwards, to tick \
                                       them there again.";

/// Under "Other mods": where the list comes from and what a tick does, in either mode.
pub const OWN_MODS_IN_A_MODPACK: &str = "These are in the MODS folder. The ticked ones are built \
                                         into the modpack, and the rest are left out.";
pub const OWN_MODS_IN_THE_MODS_MENU: &str = "These are in the MODS folder. Press 'Play' to \
                                             tick the ones ticked here in the Mods menu too.";
pub const MODPACK_CHOICE: &str = "As a modpack";
/// `names` in one line - past three, the first two and how many more - its first letter
/// capitalised, and whether it names more than one. `None` for none.
fn named_in_a_line(names: &[String]) -> Option<(String, bool)> {
    let named = match names {
        [] => return None,
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, second, third] => format!("{first}, {second} and {third}"),
        [first, second, rest @ ..] => format!("{first}, {second} and {} more mods", rest.len()),
    };
    let mut letters = named.chars();
    let capitalised = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    Some((capitalised, names.len() > 1))
}

/// Under a ticked mod the notice under the main button is about.
pub const BREAKS_VOX_POPULI: &str =
    "it breaks the Vox Populi chosen here: the red notice at the top says how";

/// The warning for the mod `name`, whose copy of one of Vox Populi's files does not fit:
/// `note` says which and how ([`civ5vp_core::ExtraModScan::breaking`]).
pub fn breaking_mod_says(name: &str, note: &str) -> String {
    format!(
        "\"{name}\" breaks Vox Populi: {note} Untick it before you play, until its author updates \
         it."
    )
}

/// The warning for `names` ticked in the Mods menu beside a modpack that has them
/// ([`civ5vp_core::Core::ticked_beside_the_modpack`]). `None` for none.
pub fn ticked_beside_pack_says(names: &[String]) -> Option<String> {
    let (named, more) = named_in_a_line(names)?;
    let (are, them, load) = if more {
        ("are", "them", "they load")
    } else {
        ("is", "it", "it loads")
    };
    Some(format!(
        "{named} {are} ticked in the Mods menu, and the modpack has {them} already. Through \
         'Mods', {load} twice and new games break. Press 'Play' here to start the game, which \
         unticks {them}, then press 'Single Player' in the game."
    ))
}

/// Said under [`IN_THE_GAME_MODPACK`] for the mods ticked in the Mods menu beside a modpack
/// that does not hold them - by name, and past three the first two and how many more: Play
/// leaves them ticked, and through 'Single Player' they do not load. `None` for none.
pub fn ticked_outside_pack_says(names: &[String]) -> Option<String> {
    let (named, more) = named_in_a_line(names)?;
    let (are, load) = if more { ("are", "they load") } else { ("is", "it loads") };
    Some(format!(
        "{named} {are} ticked in the Mods menu, outside the modpack: {load} only if you press \
         'Mods', then 'Next', instead. 'Play' here unticks there what the modpack holds, so \
         nothing loads twice."
    ))
}

/// Said after the cache is cleared by hand, for the mods that were ticked in the Mods menu
/// beside a modpack: their ticks went with the cache, and only the player makes them. `None`
/// for none.
pub fn tick_again_beside_pack_says(names: &[String]) -> Option<String> {
    let (named, more) = named_in_a_line(names)?;
    let (were, ticks, them) = if more {
        ("were", "ticks", "them")
    } else {
        ("was", "tick", "it")
    };
    Some(format!(
        "{named} {were} ticked in the Mods menu beside the modpack, and the {ticks} went with the \
         cache. To play {them} again, press 'Mods' in the game, tick {them} there, then press \
         'Next'."
    ))
}

/// Under the two, always: what to do in the game, so nothing is ticked twice.
pub const IN_THE_GAME_MODPACK: &str = "In the game, press 'Single Player', not 'Mods': the \
                                       modpack loads by itself. The same mods ticked in the Mods \
                                       menu as well load twice, and new games break.";
pub const IN_THE_GAME_MODS: &str = "In the game, press 'Mods', then 'Next': pressing 'Play' here \
                                    ticks the mods there. This is for single player only; \
                                    multiplayer needs a modpack.";
/// Under the quieter Update button.
pub const AFTER_AN_UPDATE: &str = "A game in progress may not load after the update.";
/// The smaller button, when this installer brings a newer LuaJIT than the one in the game.
pub const UPDATE_LUAJIT: &str = "Update LuaJIT";
/// Said after what is installed, when this installer brings a newer LuaJIT than the game has.
pub const NEWER_LUAJIT: &str = "this installer brings a newer LuaJIT.";
/// After what is installed, when an older launcher built the modpack.
pub const OLDER_MODPACK: &str = "an older launcher built it, and this one builds it closer to how \
    the game loads the mods: press 'Rebuild the modpack' above.";
/// Under the big button when mods baked into the modpack have changed in MODS since the
/// build: which, and that the pack still holds them as they were.
pub fn mods_changed_line(mods: &[String]) -> String {
    let names = match mods {
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
        [] => String::new(),
    };
    let (has, held) = if mods.len() == 1 {
        ("has", "it as it was")
    } else {
        ("have", "them as they were")
    };
    format!(
        "{names} {has} changed in the MODS folder since the modpack was built, which still holds \
         {held}: press 'Rebuild the modpack' above."
    )
}
/// Under a ticked mod that changes the game's DLL and brings that DLL ready-made (ADR-0048).
pub const READY_DLL_MOD_NOTE: &str = "It changes the game's DLL and brings it ready-made: \
                                      installing puts it in, with nothing to build";
/// Under a ticked mod that changes the game's DLL, when it has to be built (ADR-0048).
pub const DLL_MOD_NOTE: &str = "It changes the game's DLL: installing builds a new one with it, \
                                which takes about 10 minutes";
/// The smaller button under Play for [`OLDER_MODPACK`].
pub const REBUILD_THE_MODPACK: &str = "Rebuild the modpack";
const REBUILD_THE_MODPACK_TIP: &str = "Builds the modpack again from what is selected, as this \
    launcher builds it. A game in progress may not load with the new pack: finish it first, or \
    press 'Play' to go on with what is installed. Players who play it together in multiplayer \
    rebuild it together: its code can change.";
const UPDATE_LUAJIT_TIP: &str = "Puts this installer's LuaJIT in the game, with what is \
                                 selected installed again as it is.";
/// The box that puts the original Lua engine of the game back in place of LuaJIT.
pub const ORIGINAL_LUA: &str = "Use the original Lua engine";
/// Under [`ORIGINAL_LUA`], always in sight.
pub const ORIGINAL_LUA_FOR_TROUBLESHOOTING: &str = "For troubleshooting: it shows whether a \
    problem comes from LuaJIT. In multiplayer, a player on the original engine desyncs with \
    players on LuaJIT.";
const ONLY_A_MODPACK: &str = "Only a modpack can hold other mods without Vox Populi.";
const OPEN_THE_MODPACK: &str = "Open the modpack folder";
pub const CANCEL: &str = "Cancel";
pub const CANCELLING: &str = "Cancelling…";
/// Beside a mod of several database files: unfolds its parts (ADR-0029). Followed by how many
/// there are, and how many of them are on when not all.
pub const MOD_PARTS: &str = "Parts";
const MOD_PARTS_TIP: &str = "These are the database files of this mod. A file that nothing else \
                             in the mod uses can be left out.";
const MOD_PARTS_NOTE: &str = "Untick the parts you do not want. A part can be left out when \
                              nothing else in the mod uses what it adds; no file is deleted. \
                              A greyed part is needed by the rest of the mod: point at it to \
                              see by what. Choose before you start a game: a saved game needs \
                              the parts it was made with, and in multiplayer everyone needs \
                              the same ones.";
/// The fold under the card: the mods of the catalogue not downloaded yet (ADR-0028).
pub const MODS_TO_DOWNLOAD: &str = "Mods to download";
/// The fold that makes bug reports (ADR-0037).
pub const REPORT_A_BUG: &str = "Report a bug";

/// Which DLL runs the game in a pack, after its code: " · 64-bit" or " · 32-bit".
fn bits_words(sixty_four: Option<bool>) -> &'static str {
    match sixty_four {
        Some(true) => " · 64-bit",
        Some(false) => " · 32-bit",
        None => "",
    }
}

/// The Lua engine after the code: " · LuaJIT 1a2b3c4d", with its build, or " · original Lua".
/// Nothing when it is not known.
fn lua_words(lua: Option<&civ5vp_core::GameLua>) -> String {
    match lua {
        Some(civ5vp_core::GameLua::LuaJit { build }) => format!(" · LuaJIT {build}"),
        Some(civ5vp_core::GameLua::Stock) => " · original Lua".to_owned(),
        None => String::new(),
    }
}

/// Under the code when the game has the original Lua engine: multiplayer is played with LuaJIT,
/// and what to do.
const STOCK_LUA_IN_MULTIPLAYER: &str = "Your game has the original Lua engine. It makes \
    different maps than LuaJIT from the same settings, so players on different engines desync. \
    For multiplayer, untick 'Use the original Lua engine' under 'More options' and press the \
    main button.";

/// What to say when the Lua engines of the recipe and the game differ; nothing when they do not
/// or one is not known.
fn lua_difference_words(
    theirs: Option<&civ5vp_core::GameLua>,
    ours: Option<&civ5vp_core::GameLua>,
) -> Option<String> {
    use civ5vp_core::GameLua;
    let (Some(theirs), Some(ours)) = (theirs, ours) else {
        return None;
    };
    match (theirs, ours) {
        _ if theirs == ours => None,
        // Said above, under the code, with what to do.
        (_, GameLua::Stock) => None,
        (GameLua::LuaJit { build: theirs }, GameLua::LuaJit { build: ours }) => Some(format!(
            "Your LuaJIT is build {ours}, the recipe has build {theirs}, and two builds can \
             compute differently. Everyone needs the same launcher version: update the \
             launcher if it offers an update, then press 'Update LuaJIT' if it shows."
        )),
        (GameLua::Stock, GameLua::LuaJit { .. }) => Some(
            "The recipe comes from a game with the original Lua engine. Ask the sender to \
             untick 'Use the original Lua engine' under 'More options' and press the main \
             button: everyone plays with LuaJIT."
                .to_owned(),
        ),
    }
}

/// The game's language after the code: " · game in English". Nothing when it is not known.
fn language_words(language: Option<&str>) -> String {
    language.map_or_else(String::new, |language| {
        format!(" · game in {}", civ5vp_core::language_name(language))
    })
}

/// Which DLC two games do not share, in player words: "Yours lacks Korea. Yours also has
/// Babylon."
fn dlc_difference_words(dlc: &civ5vp_core::DlcDifference) -> String {
    let names = |folders: &[String]| {
        folders
            .iter()
            .map(|folder| civ5vp_core::dlc_name(folder))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut words = Vec::new();
    if !dlc.missing.is_empty() {
        words.push(format!("Yours lacks {}.", names(&dlc.missing)));
    }
    if !dlc.extra.is_empty() {
        words.push(format!("Yours also has {}.", names(&dlc.extra)));
    }
    words.join(" ")
}

/// The fold that shares modpacks for multiplayer (ADR-0038).
pub const MULTIPLAYER: &str = "Multiplayer";
/// Not the modpack: how it is built, and the player's own mods - a friend's launcher builds the
/// same from it (owner, 2026-12-07: "this is not truly a modpack ... it's a recipe").
pub const SHARE_MODPACK: &str = "Share this modpack's recipe";
pub const OPEN_SHARED_MODPACK: &str = "Open a modpack recipe";
pub const MAKE_BUG_REPORT: &str = "Make a bug report";
/// The links beside it, to where each kind of bug goes.
pub const LAUNCHER_ISSUES: &str = "Launcher issues";
pub const VOX_POPULI_ISSUES: &str = "Vox Populi bug reports";
pub const BUG_LOGGING: &str = "Logging for bug reports";
pub const DOWNLOAD_MOD: &str = "Download";
/// The search box over the mods to download: its name, and what it says while empty.
pub const SEARCH_MODS: &str = "Search the mods to download";
const SEARCH_MODS_HINT: &str = "Search by name, author, type or civ";
pub const CLEAR_SEARCH: &str = "Clear";
/// In About, where a later version could not be asked for.
pub const ASK_AGAIN: &str = "Ask again";
/// Beside each of the player's mods: asks whether to move its folder to the trash.
pub const REMOVE_MOD: &str = "Remove";
const REMOVE_MOD_TIP: &str = if cfg!(windows) {
    "Shows its folder in Explorer, so you can delete it there."
} else {
    "Moves its folder to the trash. It asks first."
};
/// The two answers to that question.
pub const KEEP_MOD: &str = "Keep it";
pub const MOVE_MOD_TO_TRASH: &str = "Move to the trash";
/// Beside the news of a later version of the installer: downloads it and puts it in this
/// one's place.
pub const UPDATE_INSTALLER: &str = "Update the installer";
/// After that: starts the version now in place.
pub const RESTART_INSTALLER: &str = "Restart the installer";
const UPDATE_INSTALLER_TIP: &str = "Downloads the new version from GitHub, checks it, and \
                                    replaces this one with it. Nothing else changes, and the \
                                    old version is not kept.";
/// How often the installer's releases are asked for a later version.
const INSTALLER_ASKED_EVERY: Duration = Duration::from_secs(30 * 60);
/// And how soon again when the answer was "could not ask" or "its file is not there yet".
const INSTALLER_ASKED_AGAIN_AFTER: Duration = Duration::from_secs(2 * 60);
/// Beside a mod the installer downloaded, when its author has another version.
pub const UPDATE_MOD: &str = "Update";
/// Under the version picker while GitHub cannot be reached.
pub const OFFLINE_VERSIONS: &str = "GitHub cannot be reached, so only the releases downloaded \
                                    before are offered. They install without it.";
/// Beside "Update" and "Check for update": the page where the mod's authors say what each
/// version changed.
pub const MOD_CHANGES: &str = "What is new";
const MOD_CHANGES_TIP: &str = "Opens the page where the authors of this mod say what each \
                               version changed, in your browser.";
/// Beside one kept where nothing says whether there is another version: it is downloaded to
/// see.
pub const CHECK_MOD: &str = "Check for update";
const CHECK_MOD_TIP: &str = "The site of this mod does not show whether a newer version is \
                             out, so this downloads it to compare. If it differs, it replaces \
                             this one, which is kept. You are then told whether saved games \
                             still load, and Revert brings this one back.";
/// How often the authors of the downloaded mods are asked for another version.
const MOD_UPDATES_EVERY: Duration = Duration::from_secs(30 * 60);

/// The kinds of mod as the Vox Populi mods forum tags them, in the order the list shows them
/// (owner, 2026-12-02), and then Fun, the launcher's own, for the silly ones (owner,
/// 2026-12-06: Nuclear Gandhi, the elephant of the Circus). A tag not among them comes after
/// them; a mod with none, last.
const MOD_KINDS: [&str; 7] = civ5vp_core::MOD_HEADINGS;

/// The search box over the mods to download, the width of the section: the Civilopedia's search
/// field, a well with its rim. Escape empties it; so does the button beside it once something is
/// typed.
fn search_box(ui: &mut egui::Ui, query: &mut String) {
    ui.horizontal(|ui| {
        let clear_room = if query.is_empty() { 0.0 } else { 64.0 };
        let field = deco::text_field(
            ui,
            egui::TextEdit::singleline(query)
                .hint_text(SEARCH_MODS_HINT)
                .desired_width((ui.available_width() - clear_room).max(120.0)),
        );
        ui.ctx().accesskit_node_builder(field.id, |node| {
            node.set_label(SEARCH_MODS);
        });
        if field.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            query.clear();
        }
        if !query.is_empty() && deco::button(ui, true, egui::Button::new(CLEAR_SEARCH)).clicked() {
            query.clear();
        }
    });
}

/// One mod to download: its button, its name, its authors, its other kinds - or, `kind`, all of
/// them, where it is not under its heading. Whether its button was pressed.
fn catalogue_row(
    ui: &mut egui::Ui,
    listed: &civ5vp_core::CatalogueMod,
    why_not: Option<&str>,
    kind: bool,
) -> bool {
    ui.horizontal_wrapped(|ui| {
        let download = deco::button(ui, why_not.is_none(), egui::Button::new(DOWNLOAD_MOD))
            .tip_when_disabled(why_not.unwrap_or_default().to_owned());
        // Each button is the mod's, for a screen reader as for the eye.
        let spoken = format!("{DOWNLOAD_MOD} {}", listed.name);
        ui.ctx().accesskit_node_builder(download.id, |node| {
            node.set_label(spoken.clone());
        });
        ui.label(listed.name.as_str());
        ui.label(
            egui::RichText::new(format!("by {}", listed.by))
                .small()
                .color(theme::PARCHMENT_DIM),
        );
        let kinds = if kind {
            &listed.tags[..]
        } else {
            listed.tags.get(1..).unwrap_or_default()
        };
        if !kinds.is_empty() {
            ui.label(
                egui::RichText::new(kinds.join(", "))
                    .small()
                    .color(theme::PARCHMENT_DIM),
            );
        }
        download.clicked()
    })
    .inner
}

/// The mods under the heading of their first tag: the known kinds in their order, then any
/// other tag as it first comes, then "Other". Within a heading, as the list has them.
fn by_heading(
    mods: &[civ5vp_core::CatalogueMod],
) -> Vec<(String, Vec<&civ5vp_core::CatalogueMod>)> {
    let heading = |listed: &civ5vp_core::CatalogueMod| {
        listed
            .tags
            .first()
            .cloned()
            .unwrap_or_else(|| "Other".to_owned())
    };
    let mut order: Vec<String> = MOD_KINDS.iter().map(|kind| (*kind).to_owned()).collect();
    for listed in mods {
        let found = heading(listed);
        if found != "Other" && !order.iter().any(|kind| kind.eq_ignore_ascii_case(&found)) {
            order.push(found);
        }
    }
    order.push("Other".to_owned());
    order
        .into_iter()
        .map(|kind| {
            let group: Vec<_> = mods
                .iter()
                .filter(|listed| heading(listed).eq_ignore_ascii_case(&kind))
                .collect();
            (kind, group)
        })
        .filter(|(_, group)| !group.is_empty())
        .collect()
}

/// How often the mods catalogue is fetched again (ADR-0036).
const CATALOGUE_FETCHED_EVERY: Duration = Duration::from_secs(30 * 60);

/// Where the mods catalogue comes from: the repository's text, or why not.
pub type CatalogueFeed = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;
/// Followed by the version it goes back to.
pub const REVERT_MOD: &str = "Revert to version";
const UPDATE_MOD_TIP: &str = "A newer version is out. This downloads it and replaces this one, \
                              which is kept. A new version can stop saved games from loading: \
                              after the download you are told whether it does, and Revert \
                              brings this one back.";
const UPDATE_MOD_KEPT_TIP: &str = "A newer version is out, and it is the one kept from before: \
                                   this puts it back, without a download, and keeps this one. \
                                   After it you are told whether saved games still load.";
const REVERT_MOD_TIP: &str = "Brings back the version the last update replaced. The current one \
                              is kept, so this can be undone too.";
/// In the developers' section: the game's cache, its last start against the start before.
pub const COMPARE_GAME_CACHE: &str = "Compare the game cache with the start before";
const CACHE_DIFFERENCE_NOTE: &str = "A difference is expected if the two starts loaded different \
                                     mods. If they loaded the same mods, the game built its \
                                     cache differently from the same files.";
/// Under the bar: what opens the run's steps.
pub const DETAILS: &str = "Details";
const DETAILS_TIP: &str = "Shows every step as it happens.";
pub const CANCELLED_NOTE: &str = "Cancelled. The game is unchanged.";
const CANCEL_TIP: &str = "Stops the install. The game has not been changed yet, and downloads \
                          are kept for next time.";
const CANCELLING_TIP: &str = "Stopping at the next safe point. The game is unchanged.";
/// Why the main button waits while a Multiplayer job runs.
const STILL_WORKING: &str = "Wait a moment: the launcher is still working on the modpack.";

/// Under the running line once the window was asked to close.
pub const CLOSING_WHEN_DONE: &str = "The launcher closes as soon as this is done: it is never \
                                     stopped halfway.";

const CANCEL_TOO_LATE_TIP: &str = "The files are going into the game now. That takes a few \
                                   seconds and is never stopped halfway.";
/// Beside the mod list's heading: the folder the list is read from.
pub const OPEN_THE_MODS_FOLDER: &str = "Open the MODS folder";
/// Under the button when installing through the Mods menu would take a built pack out.
const REMOVES_THE_MODPACK: &str =
    "This takes the modpack out of the game. Zip it first if you want to keep it.";

/// What the button says on screen. The accessible name adds the folder - see [`folder_field`].
///
/// `Choose` rather than `Browse`, because it sits beside `Open` and the two were reading as
/// the same offer: both are small buttons next to a path that make a window full of folders
/// appear. `Browse` names the activity; `Choose` names the outcome, which is the half that
/// differs - this one replaces the path in the box, `Open` only shows what is already at it.
const CHOOSE_LABEL: &str = "Choose";

/// Ask the Core what a pair of typed-in folders means, logging the detail either way.
///
/// The rejection is handed back rather than turned into a sentence here, because the two
/// callers show different ones: a launch may have something more specific to say about this
/// machine than an edited field does.
fn resolve(game_folder: &str, documents_folder: &str) -> Result<GameFolders, FolderRejected> {
    resolve_game_folders(
        Path::new(game_folder.trim()),
        Path::new(documents_folder.trim()),
    )
    .inspect_err(|rejected| crate::log_detail(&rejected.log_detail()))
}

/// A duration as a player reads one: "47 s", "12 min 30 s", "1 h 08 min".
fn elapsed_label(elapsed: std::time::Duration) -> String {
    let seconds = elapsed.as_secs();
    match (seconds / 3600, (seconds % 3600) / 60, seconds % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m:02} min"),
    }
}

/// Bytes as a player reads them. One decimal place, the unit that keeps the number small.
fn human_size(bytes: u64) -> String {
    const UNITS: [(&str, u64); 3] = [("GB", 1 << 30), ("MB", 1 << 20), ("KB", 1 << 10)];
    for (unit, size) in UNITS {
        if bytes >= size {
            return format!("{:.1} {unit}", bytes as f64 / size as f64);
        }
    }
    format!("{bytes} bytes")
}

/// A clause the Core words to follow a colon, shown as a line of its own.
fn sentence_case(clause: &str) -> String {
    let mut letters = clause.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A path with its middle taken out: the first few components, an ellipsis, the last few.
///
/// What a player checks in a derived path is the two ends - that it is under the right home
/// or drive, and that it lands on the right folder. Everything between is nine levels of
/// Proton prefix that is the same on every machine that has one.
fn elided_path(path: &Path) -> String {
    /// Components kept at each end. Three at the front covers a root and two names -
    /// `/home/sunny`, or `C:\Users\sunny` - and three at the back covers
    /// `My Games/Sid Meier's Civilization 5/MODS`.
    const KEPT: usize = 3;

    let components: Vec<_> = path.components().collect();
    // Nothing to gain unless at least two components would come out.
    if components.len() <= KEPT * 2 + 1 {
        return display_path(path);
    }
    let mut short = PathBuf::new();
    short.extend(&components[..KEPT]);
    short.push("…");
    short.extend(&components[components.len() - KEPT..]);
    display_path(&short)
}

impl eframe::App for InstallerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

/// The line the installed-with-problems preview shows: the one upstream's developer met.
const PREVIEW_FINDING: &str = "Invalid Reference on Buildings.Description - \
     \"TXT_KEY_BUILDING_MASTER_SHIPWRIGHT\" does not exist in Language_en_US";

/// The most findings listed in the notice; the log has every one.
const FINDINGS_SHOWN: usize = 12;

/// What the game's own database check would find, where the result is: under the status line,
/// in red, before anything else on the page - a typo found only in the activity log was found
/// too late once already (ADR-0017). First what brought them, which a player can act on, then
/// every finding the notice has room for, in the game's words.
fn validation_notice(ui: &mut egui::Ui, validation: &[String], causes: &[String]) {
    deco::notice(ui, theme::NEGATIVE, |ui| {
        let count = validation.len();
        ui.label(
            egui::RichText::new(format!(
                "The database check finds {count} problem{} from this install. The game \
                 still loads, but what is listed will be missing or broken:",
                if count == 1 { "" } else { "s" },
            ))
            .color(theme::NEGATIVE),
        );
        ui.add_space(4.0);
        for cause in causes {
            ui.label(egui::RichText::new(cause.as_str()).color(theme::PARCHMENT));
        }
        if !causes.is_empty() {
            ui.add_space(4.0);
        }
        for finding in validation.iter().take(FINDINGS_SHOWN) {
            ui.label(
                egui::RichText::new(finding.as_str())
                    .small()
                    .color(theme::NEGATIVE),
            );
        }
        if count > FINDINGS_SHOWN {
            ui.label(
                egui::RichText::new(format!(
                    "...and {} more. The installer log lists them all.",
                    count - FINDINGS_SHOWN
                ))
                .small()
                .color(theme::NEGATIVE),
            );
        }
    });
}

/// Database files of the mods that failed (ADR-0046): part or all of what they add is missing,
/// in the game as here, so red as the findings of the check are, and every one, since each
/// names its mod and how much of it is loaded. Full size, as the sentences above those findings
/// are: some say what to do.
fn failed_files_notice(ui: &mut egui::Ui, failed_files: &[String]) {
    deco::notice(ui, theme::NEGATIVE, |ui| {
        ui.label(
            egui::RichText::new(
                "Some database files of the mods fail when the game loads them, so part or all \
                 of what they add is missing:",
            )
            .color(theme::NEGATIVE),
        );
        ui.add_space(4.0);
        for line in failed_files {
            ui.label(egui::RichText::new(line.as_str()).color(theme::PARCHMENT));
        }
    });
}

/// Two of the player's mods changing the same values: not a problem of the install, so gold
/// rather than red, and every pair, since each is a choice the player may want to make.
fn overwritten_notice(ui: &mut egui::Ui, overwritten: &[String]) {
    deco::notice(ui, theme::GOLD, |ui| {
        ui.label(
            egui::RichText::new(
                "Some mods change the same things, and only one value of each can apply:",
            )
            .color(theme::GOLD_BRIGHT),
        );
        ui.add_space(4.0);
        for line in overwritten {
            ui.label(
                egui::RichText::new(line.as_str())
                    .small()
                    .color(theme::PARCHMENT),
            );
        }
    });
}

/// Most entries named per `.modinfo` difference; the log has every one.
const ENTRIES_SHOWN: usize = 6;

/// What Check found (ticket 24), under its status line. Each finding of the game's check is in
/// red like an install's, with where it is written and the names a letter or two from it - the
/// typo's other half, usually. Then the `.modinfo` files that are not what ModBuddy would build.
#[derive(Clone, Default)]
struct Looked(std::collections::BTreeMap<PathBuf, (Instant, bool)>);

fn folders_looked_at() -> egui::Id {
    egui::Id::new("civ5vp-folders-looked-at")
}

/// What [`dir_there`] remembers is out of date: an install, an uninstall or a cancelled run
/// has just changed what is on the disk.
fn forget_folders(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove_temp::<Looked>(folders_looked_at()));
}

/// Whether `path` is a folder, as last looked at: asked of the disk again after a quarter of
/// a second, not at every frame. What the page shows of a folder - a button to open it, a
/// line about it - is drawn sixty times a second, and on Windows each asking costs.
fn dir_there(ctx: &egui::Context, path: &Path) -> bool {
    const FRESH: Duration = Duration::from_millis(250);
    ctx.data_mut(|data| {
        let looked = data.get_temp_mut_or_default::<Looked>(folders_looked_at());
        if let Some((when, there)) = looked.0.get(path)
            && when.elapsed() < FRESH
        {
            return *there;
        }
        // A handful of folders: one that grows is boxes being typed in.
        if looked.0.len() > 64 {
            looked.0.clear();
        }
        let there = path.is_dir();
        looked.0.insert(path.to_path_buf(), (Instant::now(), there));
        there
    })
}

/// Which mod a reading of parts is of: its folder, its version, and how many of its parts
/// are on and how many it has. Any of them changed, and the parts are read again.
type PartsOf = (String, u32, usize, usize);

fn parts_of(listed: &civ5vp_core::LaunchMod) -> Option<PartsOf> {
    listed
        .parts
        .map(|(on, all)| (listed.folder.clone(), listed.version, on, all))
}

/// A part left out or put back, worked out off the thread that draws: the mod's ID, its
/// parts as they are now and what they are of, and the others the change carried with it -
/// or why it was refused.
struct PartSet {
    id: String,
    read: (PartsOf, civ5vp_core::ModParts),
    outcome: Result<Vec<String>, String>,
    /// Whether the part was put back, and not left out.
    on: bool,
}

/// What a click on a mod of the catalogue asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModAsk {
    /// The newest version from its author: a first download, or an update.
    Download,
    /// The version the last update replaced, back.
    Revert,
}

/// What stands under the pointer on a part of a mod: why it stays, or what goes with it.
fn part_tip(part: &civ5vp_core::ModPart, why_not: Option<&str>) -> String {
    let names = |files: &[String]| -> String {
        files
            .iter()
            .map(|file| {
                civ5vp_core::ModPart {
                    file: file.clone(),
                    ..part.clone()
                }
                .label()
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    if let Some(fixed) = &part.fixed {
        return fixed.clone();
    }
    let mut said = match (part.used_by.is_empty(), part.uses.is_empty()) {
        (true, true) => "Nothing else in this mod uses what it adds.".to_owned(),
        (false, true) => {
            format!("Unticking it unticks what uses it too: {}.", names(&part.used_by))
        }
        (true, false) => format!("Ticking it ticks what it uses too: {}.", names(&part.uses)),
        (false, false) => format!(
            "Unticking it unticks what uses it too: {}. Ticking it ticks what it uses too: {}.",
            names(&part.used_by),
            names(&part.uses)
        ),
    };
    if let Some(why_not) = why_not {
        said = format!("{why_not} {said}");
    }
    said
}

/// What a download of a mod of the catalogue did, as the card says it, and whether that is a
/// warning - an update that stops the player's saves from loading.
fn mod_outcome_said(outcome: &civ5vp_core::CatalogueOutcome) -> (String, bool) {
    use civ5vp_core::{CatalogueOutcome, SaveVerdict};
    match outcome {
        CatalogueOutcome::Downloaded { name, version } => (
            format!(
                "{name}, version {version}, is now in the MODS folder. Tick it to play with it."
            ),
            false,
        ),
        CatalogueOutcome::AlreadyNewest { name, version } => (
            format!("{name} is already the newest version: {version}."),
            false,
        ),
        CatalogueOutcome::Updated {
            name,
            from,
            to,
            saves: SaveVerdict::Unaffected,
        } => (
            format!(
                "{name} is updated from version {from} to {to}. Saved games still load."
            ),
            false,
        ),
        CatalogueOutcome::Updated {
            name,
            from,
            to,
            saves: SaveVerdict::Breaks,
        } => (
            format!(
                "{name} is updated from version {from} to {to}. Saved games made with version \
                 {from} will not load with it. To play them, press \"{REVERT_MOD} {from}\" \
                 beside the mod."
            ),
            true,
        ),
        CatalogueOutcome::Updated {
            name,
            from,
            to,
            saves: SaveVerdict::MayBreak,
        } => (
            format!(
                "{name} has changed but is still version {to}. Saved games may not load as \
                 before. \"{REVERT_MOD} {from}\" beside the mod brings the old files back."
            ),
            true,
        ),
    }
}

/// One database of the game's cache against the start before: the line, and its colour.
fn cache_verdict_line(file: &civ5vp_core::DatabaseComparison) -> (String, egui::Color32) {
    use civ5vp_core::DatabaseVerdict;
    /// How many differing tables are named before the rest are counted.
    const NAMED: usize = 8;
    let name = &file.file;
    match &file.verdict {
        DatabaseVerdict::Same => (
            format!("{name} is the same as at the start before, byte for byte."),
            theme::LAUREL,
        ),
        DatabaseVerdict::SameData => (
            format!(
                "{name} holds the same data as at the start before. Only the file layout \
                 differs, which changes nothing for the game."
            ),
            theme::LAUREL,
        ),
        DatabaseVerdict::Different { tables } if tables.is_empty() => (
            format!("{name} is not the same as at the start before."),
            theme::EMBER,
        ),
        DatabaseVerdict::Different { tables } => {
            let named = tables.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
            let more = match tables.len().saturating_sub(NAMED) {
                0 => String::new(),
                more => format!(" and {more} more (all of them are in the log)"),
            };
            (
                format!(
                    "{name} is not the same as at the start before. {} table{} differ{}: \
                     {named}{more}.",
                    tables.len(),
                    if tables.len() == 1 { "" } else { "s" },
                    if tables.len() == 1 { "s" } else { "" },
                ),
                theme::EMBER,
            )
        }
        DatabaseVerdict::Unreadable(why) => (
            format!("{name} cannot be read as a database. {why}"),
            theme::EMBER,
        ),
    }
}

fn check_report(ui: &mut egui::Ui, report: &civ5vp_core::RepoCheck) {
    use civ5vp_core::DataCheck;
    let spot = |spot: &civ5vp_core::SourceSpot| format!("{}:{}", spot.file, spot.line);
    if !report.failed_files.is_empty() {
        failed_files_notice(ui, &report.failed_files);
        ui.add_space(4.0);
    }
    match &report.data {
        DataCheck::Checked(findings) if !findings.is_empty() => {
            deco::notice(ui, theme::NEGATIVE, |ui| {
                let count = findings.len();
                ui.label(
                    egui::RichText::new(format!(
                        "The database check finds {count} problem{}. The game still loads, but \
                         what is listed will be missing or broken:",
                        if count == 1 { "" } else { "s" },
                    ))
                    .color(theme::NEGATIVE),
                );
                for finding in findings.iter().take(FINDINGS_SHOWN) {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(finding.line.as_str())
                            .small()
                            .color(theme::NEGATIVE),
                    );
                    for at in &finding.written_at {
                        ui.label(
                            egui::RichText::new(format!("    asked for at {}", spot(at)))
                                .small()
                                .color(theme::PARCHMENT_DIM),
                        );
                    }
                    for near in &finding.near_misses {
                        let places: Vec<String> = near.at.iter().map(spot).collect();
                        ui.label(
                            egui::RichText::new(format!(
                                "    a near name, {}, is at {}",
                                near.name,
                                places.join(", ")
                            ))
                            .small()
                            .color(theme::GOLD_BRIGHT),
                        );
                    }
                }
                if count > FINDINGS_SHOWN {
                    ui.label(
                        egui::RichText::new(format!(
                            "...and {} more. The installer log lists them all.",
                            count - FINDINGS_SHOWN
                        ))
                        .small()
                        .color(theme::NEGATIVE),
                    );
                }
            });
        }
        DataCheck::Checked(_) => {
            deco::page_label(
                ui,
                egui::RichText::new("The database check finds nothing the mods broke.")
                    .small()
                    .color(theme::LAUREL),
            );
        }
        DataCheck::Skipped(why) => {
            deco::notice(ui, theme::EMBER, |ui| {
                ui.label(egui::RichText::new(why.as_str()).small());
            });
        }
    }

    let listed = |entries: &[String]| {
        let mut text = entries
            .iter()
            .take(ENTRIES_SHOWN)
            .cloned()
            .collect::<Vec<_>>()
            .join(", the ");
        if entries.len() > ENTRIES_SHOWN {
            text.push_str(&format!(" and {} more", entries.len() - ENTRIES_SHOWN));
        }
        text
    };
    let drifted: Vec<&civ5vp_core::ModinfoDrift> = report
        .modinfos
        .iter()
        .filter(|drift| !drift.missing.is_empty() || !drift.only_in_modinfo.is_empty())
        .collect();
    if !drifted.is_empty() {
        ui.add_space(4.0);
        deco::notice(ui, theme::GOLD, |ui| {
            ui.label(
                egui::RichText::new("This is not what ModBuddy would build from the .civ5proj:")
                    .color(theme::GOLD_BRIGHT),
            );
            for drift in drifted {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(drift.folder.as_str()).color(theme::PARCHMENT_BRIGHT));
                if !drift.missing.is_empty() {
                    ui.label(
                        egui::RichText::new(format!(
                            "The .civ5proj lists {} the .modinfo lacks (an install adds them): \
                             the {}.",
                            drift.missing.len(),
                            listed(&drift.missing)
                        ))
                        .small(),
                    );
                }
                if !drift.only_in_modinfo.is_empty() {
                    ui.label(
                        egui::RichText::new(format!(
                            "The .modinfo lists {} the .civ5proj lacks, which a ModBuddy \
                             rebuild deletes: the {}.",
                            drift.only_in_modinfo.len(),
                            listed(&drift.only_in_modinfo)
                        ))
                        .small(),
                    );
                }
            }
        });
    }
    let stale: usize = report.modinfos.iter().map(|drift| drift.stale_md5s).sum();
    if stale > 0 {
        ui.add_space(4.0);
        deco::page_label(
            ui,
            egui::RichText::new(format!(
                "{stale} md5{} in the .modinfo files no longer match their files. The game \
                 never reads them; a Release rewrites them.",
                if stale == 1 { "" } else { "s" }
            ))
            .small()
            .color(theme::PARCHMENT_DIM),
        );
    }
}

/// The preview's Check: upstream `d88c1c80f`, where it really points.
fn preview_check() -> civ5vp_core::RepoCheck {
    use civ5vp_core::{DataCheck, DataFinding, ModinfoDrift, NearMiss, RepoCheck, SourceSpot};
    let at = |file: &str, line| SourceSpot {
        file: file.to_owned(),
        line,
    };
    RepoCheck {
        data: DataCheck::Checked(vec![DataFinding {
            line: PREVIEW_FINDING.to_owned(),
            written_at: vec![
                at(
                    "(2) Vox Populi/Database Changes/City/Buildings/NewBuildings.xml",
                    191,
                ),
                at(
                    "(2) Vox Populi/Database Changes/City/Buildings/NewBuildings.xml",
                    1577,
                ),
            ],
            near_misses: vec![NearMiss {
                name: "TXT_KEY_BUILDING_MASTER_SHIPWRIGHTE".to_owned(),
                at: vec![at(
                    "(2) Vox Populi/Database Changes/Text/en_US/City/NewBuildingText.xml",
                    343,
                )],
            }],
        }]),
        failed_files: Vec::new(),
        modinfos: vec![ModinfoDrift {
            folder: "(1) Community Patch".to_owned(),
            missing: vec![
                "file Gamecore/GamecoreInit.lua".to_owned(),
                "file Gamecore/GamecorePostProcess.lua".to_owned(),
                "file Assets/Yields/YieldAtlas_128_Culture.dds".to_owned(),
                "file Assets/Yields/YieldAtlas_128_Faith.dds".to_owned(),
            ],
            only_in_modinfo: Vec::new(),
            stale_md5s: 493,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mods to download under their first tag: the forum's kinds in its order, a tag of
    /// another kind after them, a mod with no tag last.
    #[test]
    fn mods_to_download_are_headed_by_their_first_tag() {
        let listed = |key: &str, tags: &[&str]| civ5vp_core::CatalogueMod {
            key: key.to_owned(),
            name: key.to_owned(),
            by: String::new(),
            id: String::new(),
            download: String::new(),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            keywords: Vec::new(),
            changes: String::new(),
        };
        let mods = [
            listed("bare", &[]),
            listed("feature", &["New Feature"]),
            listed("odd", &["Sound"]),
            listed("ui", &["UI", "Visual"]),
            listed("visual", &["visual"]),
        ];
        let headed: Vec<(String, Vec<&str>)> = by_heading(&mods)
            .into_iter()
            .map(|(heading, group)| {
                (heading, group.iter().map(|listed| listed.key.as_str()).collect())
            })
            .collect();
        assert_eq!(
            headed,
            [
                ("UI".to_owned(), vec!["ui"]),
                ("Visual".to_owned(), vec!["visual"]),
                ("New Feature".to_owned(), vec!["feature"]),
                ("Sound".to_owned(), vec!["odd"]),
                ("Other".to_owned(), vec!["bare"]),
            ]
        );
    }

    /// `elided_path` rebuilds the path through `PathBuf`, which renders with the platform's
    /// own separator - `\` on Windows, `/` everywhere else. Both are correct, and nothing a
    /// player reads depends on which. Comparing against one written spelling therefore means
    /// normalising the separator rather than asserting which platform the test runs on.
    fn with_forward_slashes(path: String) -> String {
        path.replace('\\', "/")
    }

    /// The two ends survive and the middle goes: exactly the two things a player checks in a
    /// derived path - that it is under the right home, and that it lands on the right folder.
    #[test]
    fn a_long_path_keeps_its_two_ends() {
        let path = Path::new(
            "/home/sunny/chest/SteamLibrary/steamapps/compatdata/8930/pfx/drive_c/users\
             /steamuser/Documents/My Games/Sid Meier's Civilization 5/MODS",
        );
        assert_eq!(
            with_forward_slashes(elided_path(path)),
            "/home/sunny/…/My Games/Sid Meier's Civilization 5/MODS",
        );
    }

    /// A path short enough to read is left exactly as it is - shortening it would cost a
    /// component and save nothing.
    #[test]
    fn a_short_path_is_left_alone() {
        let path = Path::new("/home/sunny/Games/Civ/MODS");
        assert_eq!(
            with_forward_slashes(elided_path(path)),
            "/home/sunny/Games/Civ/MODS"
        );
    }

    /// The boundary. Seven components - the root counts as one - is the longest that is left
    /// whole, because taking a single component out would only replace it with an ellipsis.
    #[test]
    fn nothing_is_taken_out_unless_two_components_go() {
        assert_eq!(
            with_forward_slashes(elided_path(Path::new("/a/b/c/d/e/f"))),
            "/a/b/c/d/e/f"
        );
        assert_eq!(
            with_forward_slashes(elided_path(Path::new("/a/b/c/d/e/f/g"))),
            "/a/b/…/e/f/g"
        );
    }
}
