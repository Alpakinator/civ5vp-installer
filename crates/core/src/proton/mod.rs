//! Proton Setup (ADR-0024): what Civilization V needs from Proton on Linux, set up by one
//! button and undone by another.
//!
//! Civilization V is a 32-bit program. Under Proton's default the Linux side of Wine - its
//! libraries and the graphics driver - shares the game's 4 GB of address space, and a late Vox
//! Populi game runs out of it. `PROTON_USE_WOW64=1` moves that side into 64-bit memory, but the
//! game then crashes at startup: its memory reaches the very top of the 4 GB, and a pointer
//! there wraps around. The shim `msimg32.dll`, beside the game's EXE, reserves the top 64 KB so
//! nothing is placed there, and hands the one function the game takes from the real
//! `msimg32.dll` (`AlphaBlend`) to Wine's own; `WINEDLLOVERRIDES="msimg32=n,b"` makes Wine load
//! it. The 64-bit patch moves the game's own data out of the 32-bit EXE, but the EXE, its
//! graphics and the shim's reason stay.
//!
//! What it writes is two things outside the Claimed Folders: the game's launch options in the
//! player's Steam `localconfig.vdf`, only while Steam is closed, and the shim in the Game
//! Installation. Undo takes both back out: the launch options as they were when they still read
//! what the setup wrote, otherwise with only the setup's own words removed; the shim only when
//! it is still the installer's.

mod localconfig;
mod options;
mod run;

use std::path::{Path, PathBuf};

use crate::detect::{self, SearchLocations};
use crate::{AppDataStore, GameFolders};

pub(crate) use options::EditRefused;
pub use run::{GameProcess, ProtonRun, last_proton_run, note_proton_run, proton_run};

/// The shim's file name, beside `CivilizationV_DX11.exe`.
pub const SHIM_FILE_NAME: &str = "msimg32.dll";

/// The shim: `assets/linux/msimg32.dll`, built from `msimg32.c` beside it (ADR-0024).
const SHIM: &[u8] = include_bytes!("../../../../assets/linux/msimg32.dll");

/// What the game must start with.
const ADDITIONS: options::Additions<'static> = options::Additions {
    variables: &[("PROTON_USE_WOW64", "1")],
    overrides: &[("msimg32", "n,b")],
};

/// The first Proton that reads `PROTON_USE_WOW64`: Valve's `proton` launch script has the
/// variable from its `proton_10.0` branch on, and not in `proton_9.0` or `experimental_9.0`
/// (read 2026-11-30). An older Proton ignores the launch option and the game keeps its squeeze.
pub const WOW64_SINCE_PROTON: u32 = 10;

/// The Proton recommended to players, with Proton Experimental: the ones the installer is
/// tested with (owner, 2026-12-09: "I would like to encourage people to use 11 or
/// experimental").
pub const RECOMMENDED_PROTON: u32 = 11;

/// How to pick a Proton in Steam, as its Properties window says it (2026-12-09).
pub const PICK_PROTON_IN_STEAM: &str = "In Steam, right-click the game, choose 'Properties', \
     then 'Compatibility', and pick 'Proton 11.0' or 'Proton Experimental' under 'Select \
     compatibility tool'. If it is not in the list, switch on 'Show all compatibility tools'.";

/// What Steam runs the game with, from its `config/config.vdf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamTool {
    /// The file could not be read.
    Unread,
    /// No compatibility tool: Steam runs Civilization V's own version for Linux.
    None,
    /// The tool's name as Steam keeps it: `proton_11`, `proton_experimental`, `GE-Proton10-25`.
    Named(String),
}

/// The Proton the game runs under, for what the page recommends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtonChoice {
    /// [`RECOMMENDED_PROTON`] or newer, or Proton Experimental.
    Recommended,
    /// New enough for the setup, older than [`RECOMMENDED_PROTON`].
    Older,
    /// Older than [`WOW64_SINCE_PROTON`]: it ignores the setup.
    TooOld,
    /// No Proton: Civilization V's version for Linux, which cannot load Vox Populi's DLL - a
    /// Windows DLL.
    LinuxVersion,
    /// A tool the installer does not know, or nothing to tell by.
    Unknown,
}

impl ProtonChoice {
    /// Of a Proton by its major version.
    fn of_major(major: u32) -> Self {
        if major >= RECOMMENDED_PROTON {
            Self::Recommended
        } else if major >= WOW64_SINCE_PROTON {
            Self::Older
        } else {
            Self::TooOld
        }
    }

    /// Of a compatibility tool by its name in Steam. Valve's are `proton_<version>`, the
    /// version's digits run together before 7 (`proton_63` for 6.3, `proton_513` for 5.13);
    /// others name the version after "Proton" (`GE-Proton10-25`, `Proton-6.21-GE-2`). Hotfix,
    /// whose version changes under it, is not told apart.
    fn of_tool(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower == "proton_experimental" {
            return Self::Recommended;
        }
        if let Some(digits) = lower.strip_prefix("proton_")
            && !digits.is_empty()
            && digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            let major = if digits.len() >= 2 && digits.as_bytes()[0] >= b'3' {
                // `proton_63`, `proton_411`: 3.x to 6.x.
                u32::from(digits.as_bytes()[0] - b'0')
            } else {
                digits.parse().unwrap_or(0)
            };
            return Self::of_major(major);
        }
        let Some(after) = lower.find("proton").map(|at| &lower[at + "proton".len()..]) else {
            return Self::Unknown;
        };
        after
            .split(|character: char| !character.is_ascii_digit())
            .find(|digits| !digits.is_empty())
            .and_then(|digits| digits.parse().ok())
            .map_or(Self::Unknown, Self::of_major)
    }
}

/// The record Undo reads: the launch options before, and the ones written.
const RECORD_FILE_NAME: &str = "proton-setup.txt";

/// Where the game's Proton Setup stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtonSetup {
    /// The `localconfig.vdf` holding the game's launch options.
    pub launch_config: PathBuf,
    /// The game's launch options now; empty for none.
    pub launch_options: String,
    /// What Set up would write instead, or why it cannot.
    pub launch_options_after: Result<String, String>,
    /// The launch options already hold everything the setup puts there.
    pub launch_options_set: bool,
    pub shim: ShimState,
    /// The Proton the game last ran under, as the `version` file beside its prefix says
    /// ("11.0-100", "GE-Proton9-20"); none before the game's first run.
    pub proton_version: Option<String>,
    /// What Steam runs the game with now, as picked in its Properties.
    pub steam_tool: SteamTool,
}

/// Why a game started under WoW64 crashes at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupCrash {
    /// `WINEDLLOVERRIDES="msimg32=n,b"` is not in the launch options.
    NoOverride,
    /// No `msimg32.dll` is beside the game's EXE.
    NoShim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShimState {
    Missing,
    /// The installer's shim.
    Ours,
    /// Some other `msimg32.dll`: kept, and not counted as set up.
    Other,
}

impl ProtonSetup {
    /// Everything is in place.
    pub fn is_set_up(&self) -> bool {
        self.launch_options_set && self.shim == ShimState::Ours
    }

    /// Something of the setup is in place.
    pub fn is_partly_set_up(&self) -> bool {
        self.launch_options_set || self.shim == ShimState::Ours
    }

    /// What the game, as its launch options start it now, lacks to get past its first second:
    /// WoW64 is asked for, and Wine does not load a `msimg32.dll` beside the game - the
    /// override is not there, or no DLL is. Under WoW64 without it the game page-faults half a
    /// second in, under Proton 11.0-3 and Experimental alike. A player's own launch options
    /// were left like that, by hand, and the page said only "Not set up" (found 2026-12-05).
    /// Another DLL in the shim's place counts as one: it may be the guide's own.
    pub fn crash_at_startup(&self) -> Option<StartupCrash> {
        let has = |variables, overrides| {
            options::has(&self.launch_options, &options::Additions { variables, overrides })
        };
        if !has(ADDITIONS.variables, &[]) {
            return None;
        }
        if !has(&[], ADDITIONS.overrides) {
            Some(StartupCrash::NoOverride)
        } else if self.shim == ShimState::Missing {
            Some(StartupCrash::NoShim)
        } else {
            None
        }
    }

    /// The Proton the game runs under is older than [`WOW64_SINCE_PROTON`]: the setup would
    /// change nothing for the game.
    pub fn proton_too_old(&self) -> bool {
        self.proton_choice() == ProtonChoice::TooOld
    }

    /// The Proton the game runs under, for what the page recommends: the tool picked in Steam,
    /// which counts from the next start, else the one the game last ran under. That one is
    /// the first number in the prefix's `version` file, which holds for Valve's ("9.0-203",
    /// Proton 10's "10.1000-105"; 11, Experimental and Hotfix all write "11.0-100") and for
    /// GE's older spelling ("GE-Proton9-20"); a file that names none says nothing.
    pub fn proton_choice(&self) -> ProtonChoice {
        match &self.steam_tool {
            SteamTool::Named(name) => ProtonChoice::of_tool(name),
            SteamTool::None => ProtonChoice::LinuxVersion,
            SteamTool::Unread => self
                .proton_version
                .as_deref()
                .and_then(|version| {
                    version
                        .split(|character: char| !character.is_ascii_digit())
                        .find(|digits| !digits.is_empty())?
                        .parse::<u32>()
                        .ok()
                })
                .map_or(ProtonChoice::Unknown, ProtonChoice::of_major),
        }
    }

    /// The Proton the game runs under, in a player's words: "Proton 11", "Proton
    /// Experimental", "GE-Proton10-25", or the version it last ran under.
    pub fn proton_name(&self) -> Option<String> {
        match &self.steam_tool {
            SteamTool::Named(name) => Some(match name.to_ascii_lowercase().as_str() {
                "proton_experimental" => "Proton Experimental".to_owned(),
                "proton_hotfix" => "Proton Hotfix".to_owned(),
                lower => match lower.strip_prefix("proton_") {
                    Some(version) if version.bytes().all(|byte| byte.is_ascii_digit()) => {
                        format!("Proton {version}")
                    }
                    _ => name.clone(),
                },
            }),
            SteamTool::None => None,
            SteamTool::Unread => self
                .proton_version
                .as_deref()
                .map(|version| format!("Proton {version}")),
        }
    }
}

/// Why Proton Setup cannot be read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtonSetupError {
    /// The game is not run through Proton: its Documents Folder is not inside a Proton prefix.
    NotProton,
    /// The settings of the Steam account were not found: no Steam client with a `userdata`
    /// folder, no account in it to choose, or its `localconfig.vdf` unreadable. Why, as a
    /// sentence the page shows: a player's screenshot of the bare message said nothing of
    /// which (2026-12-21).
    NoSteam(String),
    /// Steam is running and would write its own copy of the launch options over the new ones.
    SteamRunning,
    /// The launch options cannot be edited safely.
    LaunchOptions(String),
    /// Steam's launch options are no longer the ones the page read: Steam wrote its own copy
    /// as it closed, or the player edited them. Writing anyway would lose that.
    Changed,
    Io(String),
}

impl ProtonSetupError {
    pub fn user_message(&self) -> String {
        match self {
            Self::NotProton => {
                "Steam does not run this game through Proton, so there is nothing here to set up."
                    .into()
            }
            Self::NoSteam(why) => format!(
                "The installer could not find the Steam settings for this account, so it \
                 cannot change the launch options of the game. {why}"
            ),
            Self::SteamRunning => {
                "Press 'Close Steam' first. Otherwise, when it closes, it writes its old copy \
                 of the launch options back over the new ones."
                    .into()
            }
            Self::LaunchOptions(why) => format!(
                "The installer cannot safely edit the launch options: {why}. Put \
                 PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\"msimg32=n,b\" in front of the game \
                 command yourself, in Steam: right-click the game, choose 'Properties', then \
                 'Launch Options'."
            ),
            Self::Changed => "The launch options in Steam changed a moment ago. Check them \
                              again below, then press 'Set up Proton' or 'Undo' once more."
                .into(),
            Self::Io(detail) => format!("Could not write the setup: {detail}"),
        }
    }
}

impl std::fmt::Display for EditRefused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnclosedQuote => formatter.write_str("a quote is never closed"),
            Self::SetElsewhere(name) => write!(formatter, "{name} is set elsewhere in the line"),
            Self::Script(what) => write!(
                formatter,
                "the line is written as a shell script - it has `{what}` in it"
            ),
        }
    }
}

/// The Proton Setup of the game in `folders`, found through the Steam clients `locations`
/// names.
pub fn proton_setup(
    folders: &GameFolders,
    locations: &SearchLocations,
) -> Result<ProtonSetup, ProtonSetupError> {
    let Some(prefix_home) = steams_prefix_home(&folders.mods)
        .filter(|_| crate::launch::wine_spelling(&folders.mods).is_some())
    else {
        return Err(ProtonSetupError::NotProton);
    };
    let steam = detect::steam_client_for(&folders.game_root, &locations.steam_roots)
        .ok_or_else(|| {
            let tried: Vec<String> = locations
                .steam_roots
                .iter()
                .map(|root| root.display().to_string())
                .collect();
            ProtonSetupError::NoSteam(format!(
                "No Steam folder with a userdata folder in it was found. Looked in: {}.",
                tried.join(", ")
            ))
        })?;
    let launch_config =
        localconfig::of_the_current_account(&steam).map_err(ProtonSetupError::NoSteam)?;
    let text = std::fs::read_to_string(&launch_config).map_err(|error| {
        ProtonSetupError::NoSteam(format!("Could not read {}: {error}.", launch_config.display()))
    })?;
    let launch_options = localconfig::launch_options(&text, detect::STEAM_APP_ID);
    Ok(ProtonSetup {
        launch_options_after: options::with(&launch_options, &ADDITIONS)
            .map_err(|refused| refused.to_string()),
        launch_options_set: options::has(&launch_options, &ADDITIONS),
        launch_options,
        launch_config,
        shim: shim_state(&folders.game_root),
        proton_version: std::fs::read_to_string(prefix_home.join("version"))
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|version| !version.is_empty()),
        steam_tool: std::fs::read_to_string(steam.join("config").join("config.vdf")).map_or(
            SteamTool::Unread,
            |text| {
                localconfig::compat_tool(&text, detect::STEAM_APP_ID)
                    .map_or(SteamTool::None, SteamTool::Named)
            },
        ),
    })
}

/// The folder Steam keeps for the game's prefix, when `path` is inside that prefix:
/// `steamapps/compatdata/<app id>`, which holds `pfx` and Proton's `version` file. Another launcher's Wine prefix - Heroic's for the Epic
/// copy, Lutris's - has a `drive_c` too, but Steam's launch options are not what starts that
/// game: setting them would say "Set up." over a game that never sees them.
pub(crate) fn steams_prefix_home(path: &Path) -> Option<PathBuf> {
    let parts: Vec<&std::ffi::OsStr> = path.components().map(|part| part.as_os_str()).collect();
    let app = detect::STEAM_APP_ID.to_string();
    let at = parts.windows(3).position(|three| {
        three[0].eq_ignore_ascii_case("compatdata")
            && three[1] == app.as_str()
            && three[2].eq_ignore_ascii_case("pfx")
    })?;
    Some(parts.iter().take(at + 2).collect())
}

/// Another `msimg32.dll` the setup replaced, kept in the App Data Store for Undo.
const REPLACED_SHIM_FILE_NAME: &str = "proton-msimg32-before.dll";

/// Where the setup keeps what Undo puts back: among the App Data Store's backups, which "Clear
/// stored data" keeps. At the store's top it was cleared with everything else, and Undo then
/// removed the shim with nothing to put back - the player's own `msimg32.dll` gone (found
/// 2026-12-05).
fn kept(store: &AppDataStore, name: &str) -> PathBuf {
    store.root().join(AppDataStore::KEPT_ON_CLEAR).join(name)
}

/// What the setup kept, read where it keeps it now or, for a setup made before, at the
/// store's top.
fn read_kept(store: &AppDataStore, name: &str) -> Option<(Vec<PathBuf>, Vec<u8>)> {
    let places = [kept(store, name), store.root().join(name)];
    let bytes = places.iter().find_map(|place| std::fs::read(place).ok())?;
    Some((places.into(), bytes))
}

/// Forget what the setup kept, wherever it is.
fn remove_kept(places: &[PathBuf]) -> Result<(), ProtonSetupError> {
    for place in places {
        match std::fs::remove_file(place) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(ProtonSetupError::Io(format!("remove {}: {error}", place.display())));
            }
            _ => {}
        }
    }
    Ok(())
}

fn shim_state(game_root: &Path) -> ShimState {
    match std::fs::read(game_root.join(SHIM_FILE_NAME)) {
        Ok(bytes) if bytes == SHIM => ShimState::Ours,
        Ok(_) => ShimState::Other,
        Err(_) => ShimState::Missing,
    }
}

/// Set up Proton for the game: the shim beside the EXE, the launch options in Steam. Refused
/// while Steam runs. Writes nothing when the launch options cannot be edited.
pub fn set_up_proton(
    setup: &ProtonSetup,
    folders: &GameFolders,
    store: &AppDataStore,
    steam_running: bool,
) -> Result<(), ProtonSetupError> {
    let after = match &setup.launch_options_after {
        Ok(after) => after.clone(),
        Err(why) => return Err(ProtonSetupError::LaunchOptions(why.clone())),
    };
    if after != setup.launch_options && steam_running {
        return Err(ProtonSetupError::SteamRunning);
    }
    let shim = folders.game_root.join(SHIM_FILE_NAME);
    if setup.shim == ShimState::Other {
        // Someone else's: kept, so that Undo can put it back.
        let theirs = std::fs::read(&shim)
            .map_err(|error| ProtonSetupError::Io(format!("{}: {error}", shim.display())))?;
        write(&kept(store, REPLACED_SHIM_FILE_NAME), &theirs)?;
    }
    if setup.shim != ShimState::Ours {
        write(&shim, SHIM)?;
    }
    if after != setup.launch_options {
        write_launch_options(&setup.launch_config, &setup.launch_options, &after)?;
        let record = format!("{}\n{after}\n", setup.launch_options);
        write(&kept(store, RECORD_FILE_NAME), record.as_bytes())?;
    }
    Ok(())
}

/// Take the setup back out. Refused while Steam runs.
pub fn undo_proton_setup(
    setup: &ProtonSetup,
    folders: &GameFolders,
    store: &AppDataStore,
    steam_running: bool,
) -> Result<(), ProtonSetupError> {
    let record = read_kept(store, RECORD_FILE_NAME);
    let recorded = record
        .as_ref()
        .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned());
    let before = match recorded.as_deref().and_then(|text| text.split_once('\n')) {
        Some((before, written)) if written.trim_end_matches('\n') == setup.launch_options => {
            before.to_string()
        }
        _ => options::without(&setup.launch_options, &ADDITIONS)
            .map_err(|refused| ProtonSetupError::LaunchOptions(refused.to_string()))?,
    };
    if before != setup.launch_options {
        if steam_running {
            return Err(ProtonSetupError::SteamRunning);
        }
        write_launch_options(&setup.launch_config, &setup.launch_options, &before)?;
    }
    if setup.shim == ShimState::Ours {
        let shim = folders.game_root.join(SHIM_FILE_NAME);
        match read_kept(store, REPLACED_SHIM_FILE_NAME) {
            // The one the setup replaced comes back.
            Some((places, theirs)) => {
                write(&shim, &theirs)?;
                remove_kept(&places)?;
            }
            None => std::fs::remove_file(&shim).map_err(|error| {
                ProtonSetupError::Io(format!("remove {SHIM_FILE_NAME}: {error}"))
            })?,
        }
    }
    if let Some((places, _)) = &record {
        remove_kept(places)?;
    }
    Ok(())
}

/// Write `options` as the game's launch options, over `read` - the ones the page worked them
/// out from, read up to a couple of seconds before. When the file holds others by now - Steam
/// writes its own copy as it closes, so a player's edit made just before Close Steam can land
/// after that reading - writing anyway lost them, and Undo's record kept the stale ones (found
/// 2026-12-05).
fn write_launch_options(
    launch_config: &Path,
    read: &str,
    options: &str,
) -> Result<(), ProtonSetupError> {
    let text = std::fs::read_to_string(launch_config)
        .map_err(|error| ProtonSetupError::Io(format!("read {}: {error}", launch_config.display())))?;
    if localconfig::launch_options(&text, detect::STEAM_APP_ID) != read {
        return Err(ProtonSetupError::Changed);
    }
    let edited = localconfig::with_launch_options(&text, detect::STEAM_APP_ID, options)
        .ok_or_else(|| {
            ProtonSetupError::NoSteam(format!(
                "{} has no UserLocalConfigStore/Software/Valve/Steam block to put them in.",
                launch_config.display()
            ))
        })?;
    write(launch_config, edited.as_bytes())
}

/// Written beside and renamed over, so a failure never leaves half a file.
fn write(path: &Path, bytes: &[u8]) -> Result<(), ProtonSetupError> {
    let fail = |error: std::io::Error| ProtonSetupError::Io(format!("{}: {error}", path.display()));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    std::fs::write(&partial, bytes).map_err(fail)?;
    std::fs::rename(&partial, path).map_err(fail)
}
