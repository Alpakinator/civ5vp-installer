//! Whether Civilization V is running, for Launch (ticket 25).
//!
//! The running game holds `Civ5ModsDatabase.db` and writes it back, so ticks written under it
//! are lost, and Steam would not start a second copy anyway. Found by process name: on Windows
//! the executable's, `CivilizationV.exe`, `CivilizationV_DX11.exe` or `CivilizationV_Tablet.exe`;
//! under Proton the kernel's 15-character name for the same executable, `CivilizationV_D`.
//! Never by command line: a shell whose command mentions the game's path would match.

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
    use super::{is_steam, is_the_game};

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
