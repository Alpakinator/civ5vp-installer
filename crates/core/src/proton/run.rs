//! Whether the setup took effect, read off the running game (ADR-0024). A setup in place says
//! only what Steam was told: a Proton that ignores `PROTON_USE_WOW64`, a game started without
//! Steam's launch options, or Wine not loading the shim leaves the game as squeezed as before,
//! with the page saying "set up" (the owner, 2026-12-03: no false sense of security).
//!
//! So the game's own process is looked at while it runs, through what Linux shows of it:
//!
//! - the program it runs: under WoW64 Wine's 64-bit loader (`x86_64-unix/wine-preloader`, a
//!   64-bit ELF), under Proton's default the 32-bit one (`i386-unix/wine-preloader`);
//! - its memory map: with the shim, the top 64 KB of the 4 GB is reserved
//!   (`ffff0000-100000000 ---p`); without it nothing is there, and the game's memory can reach
//!   the top and wrap;
//! - which `msimg32.dll` it loaded - the game folder's, or Wine's own - and whether the two
//!   variables reached it, which says why when it did not work.
//!
//! Seen on proton-cachyos 11.0 on the owner's machine, 2026-12-03, with and without each part.
//! The shell reads `/proc`; what it means is worked out here.

use std::path::Path;

use super::{ProtonSetup, ProtonSetupError, SHIM_FILE_NAME, ShimState};
use crate::AppDataStore;

/// The record of the game's last run looked at, in the App Data Store.
const RUN_FILE_NAME: &str = "proton-run.txt";

/// What the reserved stretch at the top of the 4 GB is, as the shim reserves it.
const TOP_START: u64 = 0xFFFF_0000;
const TOP_END: u64 = 0x1_0000_0000;

/// What the shell read of the game's process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameProcess {
    /// The start of the program the process runs (`/proc/<pid>/exe`): its ELF header.
    pub program_header: Vec<u8>,
    /// `/proc/<pid>/maps`.
    pub maps: String,
    /// `/proc/<pid>/environ`: `NAME=value` entries, each ended by a NUL.
    pub environment: Vec<u8>,
    /// The game closed before it had settled, this many seconds after it started: the maps are
    /// its last before it closed. Under WoW64 without the shim that is under a second.
    pub closed_after: Option<u64>,
}

/// What one run of the game showed, and under which setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtonRun {
    /// When it was looked at, in seconds since 1970.
    pub seen_at: u64,
    /// Wine ran as 64-bit, outside the game's 4 GB: WoW64 was in effect.
    pub wine_outside: bool,
    /// The top 64 KB of the 4 GB was reserved: the shim did its work.
    pub top_kept_free: bool,
    /// The `msimg32.dll` beside the game's EXE was loaded, not Wine's own.
    pub shim_loaded: bool,
    /// `PROTON_USE_WOW64=1` was in the game's environment.
    pub wow64_asked: bool,
    /// `WINEDLLOVERRIDES` asked for a native `msimg32`.
    pub override_asked: bool,
    /// The game closed this many seconds after it started, before it had settled.
    pub closed_after: Option<u64>,
    /// The launch options and the shim at the time: a run under other ones says nothing about
    /// the setup as it is now.
    pub launch_options: String,
    pub shim: ShimState,
}

impl ProtonRun {
    /// Both halves took effect: Wine outside the 4 GB, and the top of it kept free.
    pub fn works(&self) -> bool {
        self.wine_outside && self.top_kept_free
    }

    /// Whether this run was made under `setup` as it is now.
    pub fn applies_to(&self, setup: &ProtonSetup) -> bool {
        self.launch_options == setup.launch_options && self.shim == setup.shim
    }
}

/// What `process` shows, under `setup`; `game_root` is the folder of the game's EXE.
pub fn proton_run(process: &GameProcess, setup: &ProtonSetup, game_root: &Path) -> ProtonRun {
    let environment = variables(&process.environment);
    let value = |name: &str| {
        environment
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    };
    ProtonRun {
        seen_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
        wine_outside: process.program_header.starts_with(b"\x7fELF")
            && process.program_header.get(4) == Some(&2),
        top_kept_free: mappings(&process.maps)
            .any(|(start, end, _)| start < TOP_END && end > TOP_START),
        shim_loaded: shim_loaded(&process.maps, game_root),
        wow64_asked: value("PROTON_USE_WOW64") == Some("1"),
        override_asked: value("WINEDLLOVERRIDES").is_some_and(asks_for_native_msimg32),
        closed_after: process.closed_after,
        launch_options: setup.launch_options.clone(),
        shim: setup.shim,
    }
}

/// Each mapping in a `/proc/<pid>/maps` text: its start, its end, and the file mapped, if any.
fn mappings(maps: &str) -> impl Iterator<Item = (u64, u64, &str)> {
    maps.lines().filter_map(|line| {
        let (range, rest) = line.split_once(' ')?;
        let (start, end) = range.split_once('-')?;
        let start = u64::from_str_radix(start, 16).ok()?;
        let end = u64::from_str_radix(end, 16).ok()?;
        // Permissions, offset, device and inode come before the path, which may hold spaces.
        let path = rest.split_once('/').map_or("", |(_, path)| path);
        Some((start, end, path))
    })
}

/// Whether the `msimg32.dll` mapped is the one beside the game's EXE. Its folder is matched by
/// name, not by the whole path: Steam's runtime container, or Flatpak's, can show the library
/// under another path than the installer's.
fn shim_loaded(maps: &str, game_root: &Path) -> bool {
    let Some(folder) = game_root.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    mappings(maps).any(|(_, _, path)| {
        let mut parts = path.rsplit('/');
        parts.next().is_some_and(|file| file.eq_ignore_ascii_case(SHIM_FILE_NAME))
            && parts.next().is_some_and(|parent| parent == folder)
    })
}

fn variables(environment: &[u8]) -> Vec<(&str, &str)> {
    environment
        .split(|byte| *byte == 0)
        .filter_map(|entry| std::str::from_utf8(entry).ok()?.split_once('='))
        .collect()
}

/// Whether an override list (`a,b=n,b;c=d`) asks for a native `msimg32` first.
fn asks_for_native_msimg32(overrides: &str) -> bool {
    overrides.split(';').any(|entry| {
        let (names, how) = entry.split_once('=').unwrap_or((entry, ""));
        names
            .split(',')
            .any(|name| name.trim().eq_ignore_ascii_case("msimg32"))
            && how.trim_start().starts_with('n')
    })
}

/// Keep `run` as the game's last run looked at.
pub fn note_proton_run(run: &ProtonRun, store: &AppDataStore) -> Result<(), ProtonSetupError> {
    let flag = |on: bool| if on { "1" } else { "0" };
    let shim = match run.shim {
        ShimState::Missing => "missing",
        ShimState::Ours => "ours",
        ShimState::Other => "other",
    };
    let closed = run
        .closed_after
        .map_or_else(String::new, |seconds| format!("closed_after {seconds}\n"));
    let text = format!(
        "seen_at {}\nwine_outside {}\ntop_kept_free {}\nshim_loaded {}\nwow64_asked {}\n\
         override_asked {}\n{closed}shim {shim}\nlaunch_options {}\n",
        run.seen_at,
        flag(run.wine_outside),
        flag(run.top_kept_free),
        flag(run.shim_loaded),
        flag(run.wow64_asked),
        flag(run.override_asked),
        run.launch_options,
    );
    super::write(&store.root().join(RUN_FILE_NAME), text.as_bytes())
}

/// The game's last run looked at, if one was.
pub fn last_proton_run(store: &AppDataStore) -> Option<ProtonRun> {
    let text = std::fs::read_to_string(store.root().join(RUN_FILE_NAME)).ok()?;
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
    };
    let flag = |name: &str| field(name).map(|value| value == "1");
    Some(ProtonRun {
        seen_at: field("seen_at")?.parse().ok()?,
        wine_outside: flag("wine_outside")?,
        top_kept_free: flag("top_kept_free")?,
        shim_loaded: flag("shim_loaded")?,
        wow64_asked: flag("wow64_asked")?,
        override_asked: flag("override_asked")?,
        // Not there in a record from before it was kept, nor for a game that settled.
        closed_after: field("closed_after").and_then(|seconds| seconds.parse().ok()),
        shim: match field("shim")? {
            "missing" => ShimState::Missing,
            "ours" => ShimState::Ours,
            "other" => ShimState::Other,
            _ => return None,
        },
        launch_options: field("launch_options")
            .or_else(|| text.lines().any(|line| line == "launch_options").then_some(""))?
            .to_owned(),
    })
}
