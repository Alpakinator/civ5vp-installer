//! Proton Setup (ADR-0024): the shim beside the game's EXE and the game's launch options in
//! Steam, set up and taken back out.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    AppDataStore, GameFolders, GameProcess, ProtonSetupError, SHIM_FILE_NAME, SearchLocations,
    ShimState, last_proton_run, note_proton_run, proton_run, proton_setup, set_up_proton,
    undo_proton_setup,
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

/// Launch options asking for WoW64 without what keeps the game alive there are said to crash
/// it at startup, before it is started: a player had `PROTON_USE_WOW64=1` alone, by hand, and the
/// page said only "Not set up" (found 2026-12-05). Each half missing, alone or together; what
/// does not ask for WoW64 never crashes so; another msimg32.dll may be the guide's own.
#[test]
fn wow64_without_the_shim_or_its_override_is_said_to_crash_at_startup() {
    use civ5vp_core::StartupCrash::{NoOverride, NoShim};
    let both = SETUP;
    let wow64 = "PROTON_USE_WOW64=1";
    let only_override = "WINEDLLOVERRIDES=\"msimg32=n,b\"";
    for (options, shim, expected) in [
        (format!("{wow64} %command%"), None, Some(NoOverride)),
        (format!("{wow64} %command%"), Some(&b"MZ other"[..]), Some(NoOverride)),
        (format!("{wow64} gamemoderun %command%"), None, Some(NoOverride)),
        (format!("gamemoderun {wow64} %command%"), None, None),
        (format!("{both} %command%"), None, Some(NoShim)),
        (format!("{both} %command%"), Some(&b"MZ other"[..]), None),
        (format!("{only_override} %command%"), None, None),
        ("%command%".to_owned(), None, None),
        ("PROTON_USE_WOW64=0 %command%".to_owned(), None, None),
    ] {
        let machine = machine(Some(&options.replace('"', "\\\"")));
        if let Some(bytes) = shim {
            fs::write(machine.folders.game_root.join(SHIM_FILE_NAME), bytes).unwrap();
        }
        let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
        assert_eq!(setup.crash_at_startup(), expected, "{options}, shim {:?}", shim.is_some());
        // Set up Proton mends each it can edit; a line it cannot is refused, as ever.
        if setup.launch_options_after.is_err() {
            continue;
        }
        set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap();
        let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
        assert_eq!(setup.crash_at_startup(), None, "{options}, after Set up");
    }
}

/// What the setup keeps for Undo outlives "Clear stored data": kept at the store's top, it was
/// cleared with the caches, and Undo then removed the shim with nothing to put back - the
/// player's own msimg32.dll gone (found 2026-12-05). One kept there by an older installer is
/// still put back.
#[test]
fn what_undo_puts_back_outlives_clearing_the_stored_data() {
    for kept_by_an_older_installer in [false, true] {
        let machine = machine(Some("%command%"));
        let theirs = machine.folders.game_root.join(SHIM_FILE_NAME);
        fs::write(&theirs, b"someone else's").unwrap();
        let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
        set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap();
        if kept_by_an_older_installer {
            let backups = machine.store.root().join("backups");
            for name in ["proton-msimg32-before.dll", "proton-setup.txt"] {
                fs::rename(backups.join(name), machine.store.root().join(name)).unwrap();
            }
        } else {
            machine.store.clear().unwrap();
        }
        let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
        undo_proton_setup(&setup, &machine.folders, &machine.store, false).unwrap();
        assert_eq!(
            shim(&machine.folders.game_root).as_deref(),
            Some(&b"someone else's"[..]),
            "older installer: {kept_by_an_older_installer}"
        );
        assert_eq!(machine.launch_options_line(), "\"LaunchOptions\"\t\t\"%command%\"");
        for place in [machine.store.root().to_path_buf(), machine.store.root().join("backups")] {
            assert!(!place.join("proton-setup.txt").exists());
            assert!(!place.join("proton-msimg32-before.dll").exists());
        }
    }
}

/// Launch options that changed after the page read them - Steam writes its own copy as it
/// closes, so an edit made just before Close Steam can land after the reading - are not
/// written over: the setup refuses, and the player's edit stays (found 2026-12-05).
#[test]
fn launch_options_changed_after_the_reading_are_not_written_over() {
    let machine = machine(Some("%command%"));
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    fs::write(machine.localconfig(), localconfig(Some("gamemoderun %command%"))).unwrap();
    let refused = set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap_err();
    assert_eq!(refused, civ5vp_core::ProtonSetupError::Changed);
    assert!(machine.launch_options_line().contains("gamemoderun %command%"));
    // Read again, it goes through.
    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    set_up_proton(&setup, &machine.folders, &machine.store, false).unwrap();
    assert!(machine.launch_options_line().contains("gamemoderun"));
    assert!(machine.launch_options_line().contains("PROTON_USE_WOW64=1"));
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

/// What the game's process showed on the owner's machine (proton-cachyos 11.0, 2026-12-03),
/// cut down to the lines that tell: the program, the top of the 4 GB, the `msimg32.dll`
/// loaded, and the two variables.
fn game_process(wow64: bool, shim: bool, variables: &str) -> GameProcess {
    let mut maps = String::from(
        "7f3a10000000-7f3a10021000 rw-p 00000000 00:00 0 \n\
         fdf00000-fff00000 rwxp 00000000 00:00 0 \n\
         fff00000-ffff0000 ---p 00000000 00:00 0 \n",
    );
    if shim {
        maps.push_str(
            "10000000-10001000 r--p 00000000 00:2a 4418 /data/SteamLibrary/steamapps/common/\
             Sid Meier's Civilization V/msimg32.dll\n\
             ffff0000-100000000 ---p 00000000 00:00 0 \n",
        );
    } else {
        maps.push_str(
            "6a280000-6a281000 r--p 00000000 00:2a 977 /home/someone/proton/files/lib/wine/\
             i386-windows/msimg32.dll\n",
        );
    }
    maps.push_str("100000000-100001000 r-xp 00000000 00:00 0 \n");
    let mut environment = b"HOME=/home/someone\0".to_vec();
    for variable in variables.split(' ').filter(|variable| !variable.is_empty()) {
        environment.extend_from_slice(variable.as_bytes());
        environment.push(0);
    }
    GameProcess {
        // An ELF header: class 2 is 64-bit, 1 is 32-bit.
        program_header: vec![0x7f, b'E', b'L', b'F', if wow64 { 2 } else { 1 }, 1, 1, 0],
        maps,
        environment,
        closed_after: None,
    }
}

/// The running game says whether the setup took effect, not only whether it is in place: Wine
/// outside the 4 GB and the top of it kept free, or which half is missing and what reached the
/// game. The run is kept, and counts only for the setup it was made under.
#[test]
fn the_running_game_says_whether_the_setup_took_effect() {
    let machine = machine(Some("%command%"));
    let read = || proton_setup(&machine.folders, &machine.locations()).unwrap();
    let both = "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=msimg32=n,b;steam.exe=b;d3d11=n";

    let setup = read();
    let run = proton_run(&game_process(true, true, both), &setup, &machine.folders.game_root);
    assert!(run.works());
    assert!(run.wine_outside && run.top_kept_free && run.shim_loaded);
    assert!(run.wow64_asked && run.override_asked);

    // Proton's default: the 32-bit loader, Wine's own msimg32, no variables.
    let run = proton_run(
        &game_process(false, false, "WINEDLLOVERRIDES=steam.exe=b;d3d11=n"),
        &setup,
        &machine.folders.game_root,
    );
    assert!(!run.works());
    assert!(!run.wine_outside && !run.top_kept_free && !run.shim_loaded);
    assert!(!run.wow64_asked && !run.override_asked);

    // The variable reached a Proton that ignores it.
    let run = proton_run(&game_process(false, false, both), &setup, &machine.folders.game_root);
    assert!(!run.works() && run.wow64_asked);

    // WoW64 without the shim: the top of the 4 GB is free for the game to wrap past.
    let run = proton_run(
        &game_process(true, false, "PROTON_USE_WOW64=1"),
        &setup,
        &machine.folders.game_root,
    );
    assert!(run.wine_outside && !run.top_kept_free && !run.works());
    assert!(!run.shim_loaded && !run.override_asked);
    assert_eq!(run.closed_after, None);

    // An override list naming msimg32 among others, or as built-in, read as Wine reads it.
    for (overrides, native) in [
        ("WINEDLLOVERRIDES=d3d9,msimg32=n,b", true),
        ("WINEDLLOVERRIDES=msimg32=b,n", false),
        ("WINEDLLOVERRIDES=msimg32=", false),
    ] {
        let process = game_process(true, true, overrides);
        let run = proton_run(&process, &setup, &machine.folders.game_root);
        assert_eq!(run.override_asked, native, "{overrides}");
    }

    // Kept, and read back as it was.
    assert_eq!(last_proton_run(&machine.store), None);
    let run = proton_run(&game_process(true, true, both), &setup, &machine.folders.game_root);
    note_proton_run(&run, &machine.store).unwrap();
    assert_eq!(last_proton_run(&machine.store), Some(run.clone()));
    assert!(run.applies_to(&read()));

    // Set up since: that run was made under other launch options and another shim.
    set_up_proton(&read(), &machine.folders, &machine.store, false).unwrap();
    assert!(!run.applies_to(&read()));

    // WoW64 without the shim, gone half a second in (a player's Proton Experimental 11,
    // 2026-12-05): its last reading, and how long it ran, kept and read back.
    let process = GameProcess {
        closed_after: Some(0),
        ..game_process(true, false, "PROTON_USE_WOW64=1")
    };
    let run = proton_run(&process, &read(), &machine.folders.game_root);
    assert!(run.wine_outside && !run.top_kept_free && !run.works());
    assert_eq!(run.closed_after, Some(0));
    note_proton_run(&run, &machine.store).unwrap();
    assert_eq!(last_proton_run(&machine.store), Some(run));
}

/// Steam's `config.vdf` as Steam writes it, with `name` as the game's compatibility tool, or
/// no entry for the game when `None`.
fn steam_config(tool: Option<&str>) -> String {
    let game = tool.map_or_else(String::new, |name| {
        format!(
            "\t\t\t\t\t\"8930\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"name\"\t\t\"{name}\"\n\
             \t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}}\n"
        )
    });
    format!(
        "\"InstallConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\
         \t\t\t{{\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{{\n\t\t\t\t\t\"16830\"\n\t\t\t\t\t{{\n\
         \t\t\t\t\t\t\"name\"\t\t\"proton_9\"\n\t\t\t\t\t}}\n{game}\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\
         \t}}\n}}\n"
    )
}

/// The Proton picked for the game in Steam's Properties is read from Steam's `config.vdf`, and
/// counts over the one the game last ran under: Proton 11 and Experimental are recommended
/// (owner, 2026-12-09), 10 works, 9 ignores the setup, and no tool at all is Civilization V's
/// version for Linux, which cannot run Vox Populi.
#[test]
fn the_proton_picked_in_steam_is_read_and_sorted() {
    use civ5vp_core::{ProtonChoice, SteamTool};
    let machine = machine(None);
    fs::write(
        machine.steam.join("steamapps/compatdata/8930/version"),
        "9.0-203\n",
    )
    .unwrap();
    let config = machine.steam.join("config/config.vdf");
    let read = || proton_setup(&machine.folders, &machine.locations()).unwrap();

    // Without Steam's config, the last run's version.
    assert_eq!(read().steam_tool, SteamTool::Unread);
    assert_eq!(read().proton_choice(), ProtonChoice::TooOld);
    assert_eq!(read().proton_name().as_deref(), Some("Proton 9.0-203"));

    for (tool, choice, name) in [
        ("proton_11", ProtonChoice::Recommended, "Proton 11"),
        ("proton_experimental", ProtonChoice::Recommended, "Proton Experimental"),
        ("GE-Proton11-2", ProtonChoice::Recommended, "GE-Proton11-2"),
        ("proton_10", ProtonChoice::Older, "Proton 10"),
        ("GE-Proton10-25", ProtonChoice::Older, "GE-Proton10-25"),
        ("proton-cachyos-10.0-20261101", ProtonChoice::Older, "proton-cachyos-10.0-20261101"),
        ("proton_9", ProtonChoice::TooOld, "Proton 9"),
        ("proton_63", ProtonChoice::TooOld, "Proton 63"),
        ("proton_513", ProtonChoice::TooOld, "Proton 513"),
        ("Proton-6.21-GE-2", ProtonChoice::TooOld, "Proton-6.21-GE-2"),
        ("proton_hotfix", ProtonChoice::Unknown, "Proton Hotfix"),
        ("steamlinuxruntime", ProtonChoice::Unknown, "steamlinuxruntime"),
    ] {
        fs::write(&config, steam_config(Some(tool))).unwrap();
        let setup = read();
        assert_eq!(setup.steam_tool, SteamTool::Named(tool.to_owned()), "{tool}");
        assert_eq!(setup.proton_choice(), choice, "{tool}");
        assert_eq!(setup.proton_name().as_deref(), Some(name), "{tool}");
    }

    for config_text in [steam_config(None), steam_config(Some(""))] {
        fs::write(&config, config_text).unwrap();
        assert_eq!(read().steam_tool, SteamTool::None);
        assert_eq!(read().proton_choice(), ProtonChoice::LinuxVersion);
    }
}

/// Two accounts on one Steam, and a `loginusers.vdf` that marks neither: the one whose
/// settings Steam wrote last is the one signed in, so its launch options are read.
#[test]
fn with_two_accounts_and_none_marked_the_settings_written_last_are_read() {
    let machine = machine(Some("%command% -mine"));
    fs::write(machine.steam.join("config/loginusers.vdf"), "\"users\"\n{\n}\n").unwrap();
    let older = machine.steam.join("userdata/12345/config/localconfig.vdf");
    fs::create_dir_all(older.parent().unwrap()).unwrap();
    fs::write(&older, localconfig(Some("%command% -other"))).unwrap();
    let file = fs::File::options().write(true).open(&older).unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();

    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();
    assert_eq!(setup.launch_options, "%command% -mine");
}

/// Why the settings were not found is said, with where the installer looked: a player's
/// screenshot of the bare message told nothing of which step failed (2026-12-21).
#[test]
fn why_the_steam_settings_are_not_found_is_said() {
    let machine = machine(Some("%command%"));
    fs::write(machine.localconfig(), [0xFF, 0xFE, 0x00]).unwrap();
    let Err(ProtonSetupError::NoSteam(why)) = proton_setup(&machine.folders, &machine.locations())
    else {
        panic!("the settings are unreadable");
    };
    assert!(why.starts_with("Could not read "), "{why}");
    assert!(why.contains("localconfig.vdf"), "{why}");

    // An account folder without the file is one Steam keeps no settings for yet, and what
    // makes Steam write them is said.
    fs::remove_file(machine.localconfig()).unwrap();
    let Err(ProtonSetupError::NoSteam(why)) = proton_setup(&machine.folders, &machine.locations())
    else {
        panic!("the settings are missing");
    };
    assert!(
        why.contains("holds 1 Steam account, which has no Steam settings yet"),
        "{why}"
    );
    assert!(why.contains("Open Steam and sign in, then close Steam"), "{why}");

    fs::remove_dir_all(machine.steam.join("userdata/138964437")).unwrap();
    let Err(error) = proton_setup(&machine.folders, &machine.locations()) else {
        panic!("no account");
    };
    assert!(
        error.user_message().contains("holds 0 Steam accounts"),
        "{}",
        error.user_message()
    );

    fs::remove_dir_all(machine.steam.join("userdata")).unwrap();
    let Err(error) = proton_setup(&machine.folders, &machine.locations()) else {
        panic!("no userdata");
    };
    let message = error.user_message();
    assert!(message.contains("No Steam folder with a userdata folder"), "{message}");
    assert!(message.contains(&machine.steam.display().to_string()), "{message}");
}

/// `loginusers.vdf` in the words of the Steam client of 2026-12: no `MostRecent`, a `timestamp`
/// for each user, the latest naming `latest` (an account number).
fn signed_in_last(latest: u64, others: &[u64]) -> String {
    let user = |account: u64, at: u64| {
        format!(
            "\t\"{}\"\n\t{{\n\t\t\"AutoLogin\"\t\t\"0\"\n\t\t\"timestamp\"\t\t\"{at}\"\n\t}}\n",
            76_561_197_960_265_728 + account
        )
    };
    let mut text = "\"users\"\n{\n".to_owned();
    for (at, account) in (1_700_000_000..).zip(others) {
        text.push_str(&user(*account, at));
    }
    text.push_str(&user(latest, 1_800_000_000));
    text.push_str("}\n");
    text
}

/// A player's machine (CachyOS, 2026-12-21): 16 account folders in `userdata`, only one of
/// them with a `config/localconfig.vdf`, and a `loginusers.vdf` without `MostRecent`. Where its
/// latest timestamp names one of the other 15, 2.1.9 took that account and could not read its
/// settings; now the only settings file in `userdata` is read.
#[test]
fn of_sixteen_account_folders_the_one_with_settings_is_read() {
    let machine = machine(Some("%command% -mine"));
    let others: Vec<u64> = (1..=15).map(|n| 1_000 + n).collect();
    for account in &others {
        let folder = machine.steam.join(format!("userdata/{account}"));
        // What else Steam leaves there: a cloud folder, an empty config.
        fs::create_dir_all(folder.join("config")).unwrap();
        fs::create_dir_all(folder.join("760/remote")).unwrap();
    }
    fs::write(
        machine.steam.join("config/loginusers.vdf"),
        signed_in_last(others[7], &[138_964_437]),
    )
    .unwrap();

    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();

    assert_eq!(setup.launch_options, "%command% -mine");
    assert_eq!(setup.launch_config, machine.localconfig());
}

/// Of two accounts with settings, the one `loginusers.vdf` names as signed in last is read,
/// though the settings of the other were written since: the times of the files only choose
/// where `loginusers.vdf` names no account with settings.
#[test]
fn the_account_loginusers_names_wins_where_it_has_settings() {
    let machine = machine(Some("%command% -mine"));
    let other = machine.steam.join("userdata/12345/config/localconfig.vdf");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, localconfig(Some("%command% -other"))).unwrap();
    let file = fs::File::options().write(true).open(machine.localconfig()).unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    fs::write(
        machine.steam.join("config/loginusers.vdf"),
        signed_in_last(138_964_437, &[12_345]),
    )
    .unwrap();

    let setup = proton_setup(&machine.folders, &machine.locations()).unwrap();

    assert_eq!(setup.launch_options, "%command% -mine");
}
