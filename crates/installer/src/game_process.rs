//! Whether Civilization V is running, for Launch (ticket 25).
//!
//! The running game holds `Civ5ModsDatabase.db` and writes it back, so ticks written under it
//! are lost, and Steam would not start a second copy anyway. Found by process name: on Windows
//! the executable's, `CivilizationV.exe`, `CivilizationV_DX11.exe` or `CivilizationV_Tablet.exe`;
//! under Proton the kernel's 15-character name for the same executable, `CivilizationV_D`.
//! Never by command line alone: a shell whose command mentions the game's path would match.
//!
//! On Linux, Steam has the game running for longer than the game's own process lives: it
//! starts a `reaper SteamLaunch AppId=8930 -- ...` first, which brings up Proton and only then
//! the game (5 s later on the owner's machine, 2026-11-30), and which outlives the game until
//! Wine has shut down. A Play in between makes Steam say the game is already running, so that
//! process counts as the game too: found by its name, then told from other games' by its
//! arguments.
//!
//! Not the one before it: on every start Steam first runs the game's install scripts, in a
//! launcher of the same name and the same app, marked `Install=1` - the small Steam window -
//! which ends about three seconds later, before the game's own launcher begins. Counted as the
//! game, its end was the game closing, and the main button turned back and on again (owner,
//! 2026-12-01; Steam's `console_log.txt`).

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Whether a process of the game is running now.
pub fn game_is_running() -> bool {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Never),
    );
    system
        .processes()
        .values()
        .any(|process| is_the_game(&process.name().to_string_lossy()))
        || steam_has_the_game_up(&mut system)
}

/// Whether Steam's launcher for the game is among the processes `system` has read.
fn steam_has_the_game_up(system: &mut System) -> bool {
    let launchers: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, process)| process.name() == STEAMS_LAUNCHER)
        .map(|(pid, _)| *pid)
        .collect();
    if launchers.is_empty() {
        return false;
    }
    // Only theirs: the arguments of every process are not worth reading every two seconds.
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&launchers),
        false,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    launchers
        .iter()
        .filter_map(|pid| system.process(*pid))
        .any(|process| launches_the_game(process.cmd()))
}

/// How long the game runs before it is looked at for the Proton check: Wine has loaded the
/// EXE's DLLs, the shim among them, long before (ADR-0024).
const SETTLED_AFTER_SECONDS: u64 = 10;

/// How long a look waits for the game's EXE to come up: Steam's start and Proton's take well
/// under a minute on the owner's machine, and the look only begins once the game is running
/// (its Steam launcher up). Finding it means scanning the whole process table, so a look that
/// never finds it - a launch that failed before the EXE - must not scan on forever.
const LOOK_FOR: std::time::Duration = std::time::Duration::from_secs(90);

/// How often the process table is scanned for the game's EXE. The scan is the look's one costly
/// step, so it is kept to a few times a second - enough to catch a game that crashes at
/// startup, which lives a second or two (a player's Proton log and the owner's machine both,
/// 2026-12-05), not the tenth of a second a cheaper read would allow.
const FIND_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// How often the found game's memory map is read, until it has settled or closed: one small
/// file, so often enough to see within a moment when a crashing game closes.
const READ_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// What Linux shows of the game's process, for the Proton check (ADR-0024): read from when it
/// comes up until it has run [`SETTLED_AFTER_SECONDS`], or until it closes, whichever is first,
/// and the last reading kept - with how long the game had run when it closed before that.
/// Waits for the game up to [`LOOK_FOR`]; `None` when none came up or it could not be read.
/// Never on Windows, where there is no Proton.
pub fn read_game_process() -> Option<civ5vp_core::GameProcess> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let deadline = std::time::Instant::now() + LOOK_FOR;
    let mut system = System::new();
    let (pid, age) = loop {
        if std::time::Instant::now() >= deadline {
            return None;
        }
        if let Some(found) = find_the_game(&mut system) {
            break found;
        }
        std::thread::sleep(FIND_EVERY);
    };
    let seen = std::time::Instant::now();
    let proc = std::path::Path::new("/proc").join(pid.to_string());
    let mut program_header = vec![0; 8];
    std::io::Read::read_exact(
        &mut std::fs::File::open(proc.join("exe")).ok()?,
        &mut program_header,
    )
    .ok()?;
    let environment = std::fs::read(proc.join("environ")).ok()?;
    let mut last_maps = None;
    loop {
        let ran = age + seen.elapsed().as_secs();
        // A process that has ended shows no maps (empty while it is a zombie, none after).
        let maps = std::fs::read_to_string(proc.join("maps"))
            .ok()
            .filter(|maps| !maps.is_empty());
        let Some(maps) = maps else {
            return last_maps.map(|maps| civ5vp_core::GameProcess {
                program_header,
                maps,
                environment,
                closed_after: Some(ran),
            });
        };
        if ran >= SETTLED_AFTER_SECONDS {
            return Some(civ5vp_core::GameProcess {
                program_header,
                maps,
                environment,
                closed_after: None,
            });
        }
        last_maps = Some(maps);
        std::thread::sleep(READ_EVERY);
    }
}

/// The game's process, if it runs, and how many seconds it has run. Its EXE, not the 64-bit
/// patch's server beside it, which is 64-bit whatever Proton does. The arguments are read
/// afresh, and only of the processes named like the game: Wine names the process and rewrites
/// its arguments as it starts, and arguments read a moment before would be kept for good.
fn find_the_game(system: &mut System) -> Option<(sysinfo::Pid, u64)> {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing(),
    );
    let named: Vec<_> = system
        .processes()
        .iter()
        .filter(|(_, process)| is_the_game(&process.name().to_string_lossy()))
        .map(|(pid, _)| *pid)
        .collect();
    if named.is_empty() {
        return None;
    }
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&named),
        false,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    named.iter().find_map(|pid| {
        let process = system.process(*pid)?;
        process
            .cmd()
            .first()
            .is_some_and(|program| runs_a_game_exe(program))
            .then(|| (*pid, process.run_time()))
    })
}

/// Whether a process's program, as Wine names it (`C:\...\CivilizationV_DX11.exe`), is one
/// of the game's EXEs.
fn runs_a_game_exe(program: &std::ffi::OsStr) -> bool {
    let program = program.to_string_lossy();
    let file = program.rsplit(['\\', '/']).next().unwrap_or_default();
    ["CivilizationV.exe", "CivilizationV_DX11.exe", "CivilizationV_Tablet.exe"]
        .iter()
        .any(|exe| file.eq_ignore_ascii_case(exe))
}

/// The process Steam on Linux wraps a game's whole run in.
const STEAMS_LAUNCHER: &str = "reaper";

/// Whether these are the arguments of Steam's launcher for Civilization V:
/// `reaper SteamLaunch AppId=8930 -- <the game's command>`, and not of its install scripts,
/// `reaper SteamLaunch AppId=8930 Install=1 -- ...`. Only what stands before the `--` is
/// Steam's; after it comes the command, whose words are anyone's.
fn launches_the_game(arguments: &[std::ffi::OsString]) -> bool {
    let game = format!("AppId={}", crate::reveal::CIVILIZATION_V_APP_ID);
    let steams: Vec<&std::ffi::OsString> = arguments
        .iter()
        .skip(1)
        .take_while(|argument| argument.as_os_str() != "--")
        .collect();
    steams
        .first()
        .is_some_and(|verb| verb.as_os_str() == "SteamLaunch")
        && steams.iter().any(|argument| argument.as_os_str() == game.as_str())
        && !steams
            .iter()
            .any(|argument| argument.to_string_lossy().starts_with("Install="))
}

/// Whether the Steam client is running (ADR-0024): it holds the game's launch options in
/// memory and writes them back when it closes, over anything written meanwhile. Its process is
/// `steam` on Linux and `steam.exe` on Windows; Proton's `steam.exe` inside the game's prefix
/// runs only beside the game, which Proton Setup waits for anyway.
pub fn steam_is_running() -> bool {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Never),
    );
    system
        .processes()
        .values()
        .any(|process| is_steam(&process.name().to_string_lossy()))
}

fn is_steam(name: &str) -> bool {
    name.eq_ignore_ascii_case("steam") || name.eq_ignore_ascii_case("steam.exe")
}

fn is_the_game(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("civilizationv")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::{is_steam, is_the_game, launches_the_game};

    fn arguments(line: &str) -> Vec<std::ffi::OsString> {
        line.split(' ').map(std::ffi::OsString::from).collect()
    }

    #[test]
    fn steams_launcher_for_the_game_is_told_from_another_games() {
        assert!(launches_the_game(&arguments(
            "/home/someone/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=8930 -- \
             /lib/SteamLinuxRuntime_4/_v2-entry-point --verb=waitforexitandrun -- proton run"
        )));
        for other in [
            "/home/someone/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=289070 -- proton",
            // Another game's command that happens to say it.
            "/steamrt64/reaper SteamLaunch AppId=4000 -- some-tool AppId=8930",
            // The game's install scripts, which Steam runs and ends before the game.
            "/home/someone/.local/share/Steam/steamrt64/reaper SteamLaunch AppId=8930 Install=1 \
             -- /lib/SteamLinuxRuntime_4/_v2-entry-point --verb=run -- proton run \
             iscriptevaluator.exe evaluatorscript_8930.vdf",
            "reaper",
            "reaper AppId=8930",
        ] {
            assert!(!launches_the_game(&arguments(other)), "{other}");
        }
    }

    /// The game running under Proton, as Steam or `~/VMs/proton-tests/run-civ5.sh` starts it:
    /// its process found and read. Prints what was seen.
    #[test]
    #[ignore = "needs Civilization V running under Proton"]
    fn the_running_game_is_read() {
        let process = super::read_game_process().expect("the game's process");
        let header = &process.program_header;
        println!("ELF class {:?}, closed after {:?} s", header.get(4), process.closed_after);
        for line in process.maps.lines().filter(|line| {
            line.to_ascii_lowercase().contains("msimg32") || line.starts_with("ffff0000")
        }) {
            println!("{line}");
        }
        for entry in process.environment.split(|byte| *byte == 0) {
            let entry = String::from_utf8_lossy(entry);
            if entry.starts_with("PROTON_USE_WOW64=") || entry.starts_with("WINEDLLOVERRIDES=") {
                println!("{}", entry.chars().take(80).collect::<String>());
            }
        }
        assert!(header.starts_with(b"\x7fELF"));
    }

    #[test]
    fn the_steam_client_is_recognised_and_its_helpers_are_not() {
        assert!(is_steam("steam"));
        for name in ["steamwebhelper", "steam-runtime-launch-client", "steam.sh", "steamerrorreporter"] {
            assert!(!is_steam(name), "{name}");
        }
    }

    #[test]
    fn the_games_executables_are_recognised_and_the_installer_is_not() {
        for name in [
            "CivilizationV.exe",
            "CivilizationV_DX11.exe",
            "CivilizationV_Tablet.exe",
            "CivilizationV_D",
        ] {
            assert!(is_the_game(name), "{name}");
        }
        for name in ["civ5vp-installer", "steam", "Civ5Launcher", "wineserver"] {
            assert!(!is_the_game(name), "{name}");
        }
    }
}
