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
