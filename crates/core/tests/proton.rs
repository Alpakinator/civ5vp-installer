//! Proton Setup (ADR-0024): the shim beside the game's EXE and the game's launch options in
//! Steam, set up and taken back out.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    AppDataStore, GameFolders, ProtonSetupError, SHIM_FILE_NAME, SearchLocations, ShimState,
    proton_setup, set_up_proton, undo_proton_setup,
};

const SETUP: &str = "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\"msimg32=n,b\"";

struct Machine {
    _dir: tempfile::TempDir,
    steam: PathBuf,
    folders: GameFolders,
    store: AppDataStore,
}

impl Machine {
    fn locations(&self) -> SearchLocations {
        SearchLocations {
            steam_roots: vec![self.steam.clone()],
            documents_roots: Vec::new(),
        }
    }

    fn localconfig(&self) -> PathBuf {
        self.steam.join("userdata/138964437/config/localconfig.vdf")
    }

    fn launch_options_line(&self) -> String {
        let text = fs::read_to_string(self.localconfig()).unwrap();
        text.lines()
            .find(|line| line.contains("\"LaunchOptions\""))
            .unwrap_or("")
            .trim()
            .to_string()
    }
}

fn localconfig(options: Option<&str>) -> String {
    let options = options
        .map(|value| format!("\t\t\t\t\t\t\"LaunchOptions\"\t\t\"{value}\"\n"))
        .unwrap_or_default();
    format!(
        "\"UserLocalConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\t\t\t{{\n\
         \t\t\t\t\"apps\"\n\t\t\t\t{{\n\t\t\t\t\t\"8930\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1\"\n\
         {options}\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
    )
}

/// A Steam client whose library holds the game, and the game's Proton prefix.
fn machine(options: Option<&str>) -> Machine {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    let game = steam.join("steamapps/common/Sid Meier's Civilization V");
    let documents = steam.join(
        "steamapps/compatdata/8930/pfx/drive_c/users/steamuser/Documents/My Games/Sid Meier's Civilization 5",
    );
    fs::create_dir_all(game.join("Assets/DLC")).unwrap();
    fs::create_dir_all(documents.join("MODS")).unwrap();
    fs::create_dir_all(steam.join("userdata/138964437/config")).unwrap();
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::write(
        steam.join("config/loginusers.vdf"),
        "\"users\"\n{\n\t\"76561198099230165\"\n\t{\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n",
    )
    .unwrap();
    fs::write(
        steam.join("userdata/138964437/config/localconfig.vdf"),
        localconfig(options),
    )
    .unwrap();
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: game.join("Assets/DLC"),
        text: documents.join("Text"),
        game_root: game,
    };
    let store = AppDataStore::at(dir.path().join("store"));
    Machine {
        _dir: dir,
        steam,
        folders,
        store,
    }
}

fn shim(game_root: &Path) -> Option<Vec<u8>> {
    fs::read(game_root.join(SHIM_FILE_NAME)).ok()
}

#[test]
fn setting_up_writes_the_shim_and_the_launch_options_and_undo_takes_them_out() {
    let machine = machine(Some("gamemoderun %command% -dx11"));
    let before = fs::read_to_string(machine.localconfig()).unwrap();
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert!(!setup.is_partly_set_up());
    assert_eq!(setup.launch_options, "gamemoderun %command% -dx11");
    assert_eq!(
        setup.launch_options_after.as_deref(),
        Ok(format!("{SETUP} gamemoderun %command% -dx11").as_str())
    );

    set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap();
    assert!(shim(&machine.folders.game_root).is_some_and(|bytes| bytes.starts_with(b"MZ")));
    assert_eq!(
        machine.launch_options_line(),
        "\"LaunchOptions\"\t\t\"PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\\\"msimg32=n,b\\\" gamemoderun %command% -dx11\""
    );
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert!(setup.is_set_up());

    undo_proton_setup(&setup, &machine.folders, &machine.store, false).unwrap();
    assert_eq!(fs::read_to_string(machine.localconfig()).unwrap(), before);
    assert!(shim(&machine.folders.game_root).is_none());
}

#[test]
fn a_game_with_no_launch_options_gets_the_key() {
    let machine = machine(None);
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert_eq!(setup.launch_options, "");
    set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap();
    assert_eq!(
        machine.launch_options_line(),
        format!("\"LaunchOptions\"\t\t\"{}\"", format!("{SETUP} %command%").replace('"', "\\\""))
    );
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    undo_proton_setup(&setup, &machine.folders, &machine.store, false).unwrap();
    assert_eq!(machine.launch_options_line(), "\"LaunchOptions\"\t\t\"\"");
}

#[test]
fn steam_running_stops_it_before_anything_is_written() {
    let machine = machine(Some("%command%"));
    let before = fs::read_to_string(machine.localconfig()).unwrap();
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert_eq!(
        set_up_proton(&setup, &machine.folders, &machine.store, true),
        Err(ProtonSetupError::SteamRunning)
    );
    assert_eq!(fs::read_to_string(machine.localconfig()).unwrap(), before);
    assert!(shim(&machine.folders.game_root).is_none());
}

#[test]
fn launch_options_changed_since_are_undone_word_by_word() {
    let machine = machine(Some("%command%"));
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap();
    // The player adds something of their own afterwards, in Steam.
    let text = fs::read_to_string(machine.localconfig())
        .unwrap()
        .replace("%command%", "DXVK_HUD=fps %command%");
    fs::write(machine.localconfig(), text).unwrap();

    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    undo_proton_setup(&setup, &machine.folders, &machine.store, false).unwrap();
    assert_eq!(
        machine.launch_options_line(),
        "\"LaunchOptions\"\t\t\"DXVK_HUD=fps %command%\""
    );
}

#[test]
fn another_msimg32_is_left_alone() {
    let machine = machine(Some("%command%"));
    fs::write(machine.folders.game_root.join(SHIM_FILE_NAME), b"someone else's").unwrap();
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert_eq!(setup.shim, ShimState::Other);
    undo_proton_setup(&setup, &machine.folders, &machine.store, false).unwrap();
    assert_eq!(
        shim(&machine.folders.game_root).as_deref(),
        Some(&b"someone else's"[..])
    );
}

#[test]
fn a_game_outside_proton_needs_none_of_it() {
    let machine = machine(Some("%command%"));
    let folders = GameFolders {
        mods: PathBuf::from("/home/someone/Documents/My Games/Sid Meier's Civilization 5/MODS"),
        ..machine.folders.clone()
    };
    assert_eq!(
        proton_setup(&folders, &machine.locations()),
        Err(ProtonSetupError::NotProton)
    );
}

/// Another `msimg32.dll` in the game folder is replaced by Set up, as the page says before the
/// click - and comes back at Undo, which puts things back as they were.
#[test]
fn another_msimg32_replaced_by_set_up_comes_back_at_undo() {
    let machine = machine(Some("%command%"));
    let theirs = machine.folders.game_root.join(SHIM_FILE_NAME);
    fs::write(&theirs, b"someone else's").unwrap();
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert_eq!(setup.shim, ShimState::Other);

    set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap();
    assert!(shim(&machine.folders.game_root).is_some_and(|bytes| bytes.starts_with(b"MZ")));
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert!(setup.is_set_up());

    undo_proton_setup(&setup, &machine.folders, &machine.store, false).unwrap();
    assert_eq!(
        shim(&machine.folders.game_root).as_deref(),
        Some(&b"someone else's"[..])
    );
}

/// A Civilization V that Steam does not run - the Epic copy under Heroic, say - has a Wine
/// prefix too, but Steam's launch options are not what starts it: nothing is offered.
#[test]
fn a_game_steam_does_not_run_gets_no_setup() {
    let machine = machine(Some("%command%"));
    let folders = GameFolders {
        mods: machine
            ._dir
            .path()
            .join("Heroic/Prefixes/Civ5/drive_c/users/me/Documents/My Games/Sid Meier's Civilization 5/MODS"),
        game_root: machine._dir.path().join("Heroic/CivilizationV"),
        ..machine.folders.clone()
    };
    assert_eq!(
        proton_setup(&folders, &machine.locations()),
        Err(ProtonSetupError::NotProton)
    );
}

/// The Proton the game last ran under is read from the file beside its prefix, and one from
/// before the launch option existed is said to be too old - in each spelling the file has had.
#[test]
fn a_proton_older_than_10_is_said_to_ignore_the_setup() {
    let machine = machine(None);
    let version = machine.steam.join("steamapps/compatdata/8930/version");
    let read = || proton_setup(&machine.folders, &machine.locations()).unwrap();

    // Before the game's first run there is no file: nothing is known, nothing is said.
    assert_eq!(read().proton_version, None);
    assert!(!read().proton_too_old());

    for (text, too_old) in [
        ("11.0-100\n", false),
        ("10.1000-105\n", false),
        ("10.0-2\n", false),
        ("9.0-203\n", true),
        ("8.0-5\n", true),
        ("GE-Proton9-20\n", true),
        ("GE-Proton10-4\n", false),
        // proton-cachyos, and Proton Wineland built from it (a player's, 2026-12-03).
        ("CachyOS-11.0-100\n", false),
        ("CachyOS-9.0-100\n", true),
        ("something else\n", false),
    ] {
        fs::write(&version, text).unwrap();
        let setup = read();
        assert_eq!(setup.proton_version.as_deref(), Some(text.trim()));
        assert_eq!(setup.proton_too_old(), too_old, "{text}");
    }
}
