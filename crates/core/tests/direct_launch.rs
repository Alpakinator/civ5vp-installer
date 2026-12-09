//! Play starts the game directly (ADR-0043): Steam's own command for the game on Linux,
//! and `steam://` whenever something is not as expected.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(unix)]
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    DirectLaunch, GameFolders, STEAM_APP_ID_FILE, SearchLocations, direct_launch,
    ensure_steam_app_id,
};

struct Machine {
    _dir: tempfile::TempDir,
    steam: PathBuf,
    folders: GameFolders,
}

impl Machine {
    fn locations(&self) -> SearchLocations {
        SearchLocations {
            steam_roots: vec![self.steam.clone()],
            documents_roots: Vec::new(),
        }
    }

    fn launch(&self) -> Result<DirectLaunch, String> {
        direct_launch(&self.folders, &self.locations(), true)
    }

    #[cfg(unix)]
    fn proton(&self) -> PathBuf {
        self.steam.join("steamapps/common/Proton 11.0")
    }

    #[cfg(unix)]
    fn prefix_home(&self) -> PathBuf {
        self.steam.join("steamapps/compatdata/8930")
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A Steam client whose library holds the game, Proton 11 (the tool Steam has picked, and the
/// one that last ran the game), the runtime Proton names, and Steam's reaper and wrapper.
fn machine(options: &str, tool: &str) -> Machine {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    let game = steam.join("steamapps/common/Sid Meier's Civilization V");
    let prefix_home = steam.join("steamapps/compatdata/8930");
    let documents = prefix_home
        .join("pfx/drive_c/users/steamuser/Documents/My Games/Sid Meier's Civilization 5");
    let proton = steam.join("steamapps/common/Proton 11.0");
    fs::create_dir_all(game.join("Assets/DLC")).unwrap();
    fs::create_dir_all(documents.join("MODS")).unwrap();
    write(&game.join("CivilizationV_DX11.exe"), "MZ");
    write(
        &steam.join("config/loginusers.vdf"),
        "\"users\"\n{\n\t\"76561198099230165\"\n\t{\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n",
    );
    write(
        &steam.join("userdata/138964437/config/localconfig.vdf"),
        &format!(
            "\"UserLocalConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\
             \t\t\t{{\n\t\t\t\t\"apps\"\n\t\t\t\t{{\n\t\t\t\t\t\"8930\"\n\t\t\t\t\t{{\n\
             \t\t\t\t\t\t\"LaunchOptions\"\t\t\"{options}\"\n\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        ),
    );
    write(
        &steam.join("config/config.vdf"),
        &format!(
            "\"InstallConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\
             \t\t\t{{\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{{\n\t\t\t\t\t\"8930\"\n\t\t\t\t\t{{\n\
             \t\t\t\t\t\t\"name\"\t\t\"{tool}\"\n\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        ),
    );
    write(&prefix_home.join("version"), "11.0-100\n");
    write(
        &prefix_home.join("config_info"),
        &format!(
            "11.0-100\n{p}/files/share/fonts/\n{p}/files/lib/\n{s}\n",
            p = proton.display(),
            s = steam.display()
        ),
    );
    write(&proton.join("proton"), "#!/usr/bin/env python3\n");
    write(
        &proton.join("toolmanifest.vdf"),
        "\"manifest\"\n{\n  \"version\" \"2\"\n  \"commandline\" \"/proton %verb%\"\n  \
         \"require_tool_appid\" \"4183110\"\n}\n",
    );
    write(
        &steam.join("steamapps/appmanifest_4183110.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"4183110\"\n\t\"installdir\"\t\t\"SteamLinuxRuntime_4\"\n}\n",
    );
    write(
        &steam.join("steamapps/common/SteamLinuxRuntime_4/_v2-entry-point"),
        "#!/bin/sh\n",
    );
    write(&steam.join("steamrt64/reaper"), "");
    write(&steam.join("steamrt64/steam-launch-wrapper"), "");
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: game.join("Assets/DLC"),
        text: documents.join("Text"),
        game_root: game,
    };
    Machine {
        _dir: dir,
        steam,
        folders,
    }
}

#[cfg(unix)]
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

#[cfg(unix)]
fn variable<'a>(launch: &'a DirectLaunch, name: &str) -> Option<&'a OsString> {
    launch
        .environment
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

// Proton's command: on Windows the game's EXE is the plan.
#[cfg(unix)]
#[test]
fn on_linux_play_runs_steams_own_command_for_the_game() {
    let machine = machine(
        "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\\\"msimg32=n,b\\\" %command% -novideo",
        "proton_11",
    );
    let launch = machine.launch().unwrap();

    let steam = &machine.steam;
    let command = [
        quoted(&steam.join("steamrt64/steam-launch-wrapper")),
        "'--'".to_owned(),
        quoted(&steam.join("steamrt64/reaper")),
        "'SteamLaunch' 'AppId=8930' '--'".to_owned(),
        quoted(&steam.join("steamapps/common/SteamLinuxRuntime_4/_v2-entry-point")),
        "'--verb=waitforexitandrun' '--'".to_owned(),
        quoted(&machine.proton().join("proton")),
        "'waitforexitandrun'".to_owned(),
        quoted(&machine.folders.game_root.join("CivilizationV_DX11.exe")),
    ]
    .join(" ");
    assert_eq!(launch.program, PathBuf::from("/bin/sh"));
    assert_eq!(
        launch.arguments,
        vec![
            OsString::from("-c"),
            OsString::from(format!(
                "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\"msimg32=n,b\" {command} -novideo"
            )),
        ]
    );
    assert_eq!(launch.directory, machine.folders.game_root);
    assert_eq!(variable(&launch, "SteamAppId"), Some(&OsString::from("8930")));
    assert_eq!(
        variable(&launch, "STEAM_COMPAT_DATA_PATH"),
        Some(&machine.prefix_home().into_os_string())
    );
    assert_eq!(
        variable(&launch, "STEAM_COMPAT_CLIENT_INSTALL_PATH"),
        Some(&steam.clone().into_os_string())
    );
    let tools = format!(
        "{}:{}",
        machine.proton().display(),
        steam.join("steamapps/common/SteamLinuxRuntime_4").display()
    );
    assert_eq!(
        variable(&launch, "STEAM_COMPAT_TOOL_PATHS"),
        Some(&OsString::from(tools))
    );
    assert_eq!(
        variable(&launch, "STEAM_COMPAT_LIBRARY_PATHS"),
        Some(&steam.join("steamapps").into_os_string())
    );
}

// Proton's command: on Windows the game's EXE is the plan.
#[cfg(unix)]
#[test]
fn without_launch_options_the_command_stands_alone() {
    let machine = machine("", "proton_11");
    let launch = machine.launch().unwrap();
    let line = launch.arguments[1].to_string_lossy().into_owned();
    assert!(line.starts_with(&quoted(&machine.steam.join("steamrt64/steam-launch-wrapper"))));
    assert!(line.ends_with(&quoted(
        &machine.folders.game_root.join("CivilizationV_DX11.exe")
    )));
}

// Proton's command: on Windows the game's EXE is the plan.
#[cfg(unix)]
#[test]
fn a_proton_picked_since_the_last_run_goes_through_steam_once() {
    let machine = machine("", "proton_experimental");
    let why = machine.launch().unwrap_err();
    assert!(why.contains("proton_experimental"), "{why}");
}

#[test]
fn without_steam_running_play_asks_steam() {
    let machine = machine("", "proton_11");
    assert!(direct_launch(&machine.folders, &machine.locations(), false).is_err());
}

// Proton's command: on Windows the game's EXE is the plan.
#[cfg(unix)]
#[test]
fn a_tool_not_started_as_proton_is_goes_through_steam() {
    let machine = machine("", "proton_11");
    write(
        &machine.proton().join("toolmanifest.vdf"),
        "\"manifest\"\n{\n  \"commandline\" \"/run-something %verb%\"\n}\n",
    );
    assert!(machine.launch().is_err());
}

// Proton's command: on Windows the game's EXE is the plan.
#[cfg(unix)]
#[test]
fn without_the_runtime_play_asks_steam() {
    let machine = machine("", "proton_11");
    fs::remove_file(machine.steam.join("steamapps/appmanifest_4183110.acf")).unwrap();
    assert!(machine.launch().is_err());
}

#[test]
fn steam_app_id_is_written_once_and_kept() {
    let machine = machine("", "proton_11");
    let path = machine.folders.game_root.join(STEAM_APP_ID_FILE);
    assert!(ensure_steam_app_id(&machine.folders).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "8930\n");
    assert!(!ensure_steam_app_id(&machine.folders).unwrap());
    fs::write(&path, "730").unwrap();
    assert!(ensure_steam_app_id(&machine.folders).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "8930\n");
}

/// On Windows the plan is the game's DirectX 11 EXE from its folder, with the game's Steam ID:
/// no wrapper, no launch options (checked on Windows 11 the same day, 2026-12-09).
#[cfg(windows)]
#[test]
fn on_windows_play_runs_the_games_exe() {
    let machine = machine("-something", "proton_11");
    let launch = machine.launch().unwrap();
    assert_eq!(launch.program, machine.folders.game_root.join("CivilizationV_DX11.exe"));
    assert!(launch.arguments.is_empty());
    assert_eq!(launch.directory, machine.folders.game_root);
    for name in ["SteamAppId", "SteamGameId"] {
        assert!(
            launch
                .environment
                .iter()
                .any(|(key, value)| key == name && value == "8930"),
            "{name}"
        );
    }
}
