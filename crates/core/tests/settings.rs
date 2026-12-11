//! Core-seam tests for what the installer remembers between runs, and where it keeps it.

#[path = "fixtures/steam.rs"]
mod steam;

use std::path::PathBuf;

use civ5vp_core::{
    AppDataStore, BuildConfiguration, DllSource, Eui, Flavor, FortyThreeCivs, InstallConfiguration,
    InstallMode, InstallationSource, LuaJitEngine, SearchLocations, Settings, Version, start_up,
};

fn temp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// A store in a temporary directory, so no test touches the real App Data Store.
fn store(temp: &tempfile::TempDir) -> AppDataStore {
    AppDataStore::at(temp.path().join("app-data"))
}

/// Nowhere to search: every start-up test that is about remembering, rather than about
/// finding, uses this so the machine running the tests is never consulted.
fn nowhere() -> SearchLocations {
    SearchLocations::default()
}

/// The store answers "how big" and "make it go away", and clearing leaves a
/// state a next install starts cleanly from.
#[test]
fn the_store_reports_its_size_and_clears_to_nothing() {
    let temp = temp();
    let store = store(&temp);
    assert_eq!(store.size_on_disk(), 0, "an unwritten store is zero bytes");
    store.save(&Settings::default()).unwrap();
    // Something cache-shaped beside the settings, like the real store holds.
    let cache = store.root().join("toolchain-cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("blob"), vec![7u8; 4096]).unwrap();

    let size = store.size_on_disk();
    assert!(size >= 4096, "the cache bytes must be counted, got {size}");

    store.clear().unwrap();
    assert_eq!(store.size_on_disk(), 0);
    assert_eq!(
        std::fs::read_dir(store.root()).unwrap().count(),
        0,
        "the store is emptied, the directory itself stays"
    );
    // With no Backup Store to keep, clearing really does empty the directory - see
    // `clearing_the_store_keeps_the_backed_up_game_engine` for the one exception.
    // A cleared store reads back as a first run, not an error.
    assert_eq!(store.load().unwrap(), Settings::default());
    // Clearing twice, or clearing a store that never existed, is fine.
    store.clear().unwrap();
    AppDataStore::at(temp.path().join("never-created"))
        .clear()
        .unwrap();
}

/// Clearing the cache must not throw away the player's own game file.
///
/// The Backup Store holds the stock `lua51_Win32.dll` that LuaJIT was installed over. Nothing
/// else in the store is irreplaceable - caches re-download, objects rebuild, settings are
/// remembered again. Deleting this one makes an overwrite the installer already performed
/// permanent, and leaves the next install saving LuaJIT as "the original".
#[test]
fn clearing_the_store_keeps_the_backed_up_game_engine() {
    let temp = temp();
    let store = store(&temp);
    store.save(&Settings::default()).unwrap();

    let cache = store.root().join("toolchain-cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("blob"), vec![7u8; 4096]).unwrap();

    let backups = store.root().join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let engine = backups.join("lua51_Win32.dll");
    std::fs::write(&engine, b"the game's own Lua 5.1").unwrap();

    store.clear().unwrap();

    assert!(
        engine.is_file(),
        "the backed-up game engine must survive a cache clear"
    );
    assert_eq!(
        std::fs::read(&engine).unwrap(),
        b"the game's own Lua 5.1",
        "and survive unchanged"
    );
    assert!(!cache.exists(), "everything replaceable still goes");
    assert!(
        !store.settings_file().exists(),
        "including the remembered settings"
    );
    assert_eq!(
        std::fs::read_dir(store.root()).unwrap().count(),
        1,
        "the backups directory is the only thing kept"
    );
}

#[test]
fn a_first_run_has_nothing_remembered() {
    let temp = temp();
    let settings = store(&temp).load().expect("a missing file is a first run");
    assert_eq!(settings, Settings::default());
}

/// What the player has read and agreed to is remembered, and a settings file from before
/// those lines existed reads as neither.
#[test]
fn what_was_read_and_agreed_is_remembered() {
    let temp = temp();
    let store = store(&temp);
    store
        .save(&Settings {
            notice_read: true,
            build_tools_agreed: true,
            menu_offer_declined: true,
            ..Settings::default()
        })
        .expect("the store takes settings");
    let settings = store.load().expect("what was saved reads back");
    assert!(settings.notice_read && settings.build_tools_agreed && settings.menu_offer_declined);

    store.save(&Settings::default()).expect("the store takes settings");
    let settings = store.load().expect("what was saved reads back");
    assert!(!settings.notice_read && !settings.build_tools_agreed && !settings.menu_offer_declined);
}

/// Every field of the remembered state survives the round trip, for every shape an Install
/// Configuration can take.
#[test]
fn the_remembered_state_survives_the_round_trip() {
    let temp = temp();
    let store = store(&temp);

    let configurations = [
        InstallConfiguration {
            source: InstallationSource::LocalRepo {
                path: PathBuf::from("/home/player/src/Community-Patch-DLL"),
            },
            flavor: Flavor::CommunityPatch,
            forty_three_civs: FortyThreeCivs::Disabled,
            // Debug in the round-trip: the Dev-mode choice must survive a relaunch too.
            build_configuration: BuildConfiguration::Debug,
            install_mode: InstallMode::Mods,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: Version::Release("Release-4.19.1".to_owned()),
            },
            flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
            forty_three_civs: FortyThreeCivs::Enabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Mods,
            extra_mods: Vec::new(),
            // LuaJIT in the round-trip: a choice that replaces a file belonging to the game
            // must survive a relaunch, or the next Deployment would quietly revert it.
            luajit: LuaJitEngine::LuaJit,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: Version::LatestDevelopmentVersion,
            },
            flavor: Flavor::VoxPopuli { eui: Eui::Disabled },
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Mods,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: Version::ArbitraryRef("d34db33f".to_owned()),
            },
            flavor: Flavor::CommunityPatch,
            forty_three_civs: FortyThreeCivs::Enabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Mods,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
        // An unofficial build: the label and the commit both survive.
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: Version::UnofficialBuild {
                    label: "5.4.3.07".to_owned(),
                    commit: "a".repeat(40),
                },
            },
            flavor: Flavor::VoxPopuli { eui: Eui::Disabled },
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Mods,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
        // Compiling a release by choice: the one setting that costs a multi-gigabyte
        // download, so a relaunch that forgot it would be a surprise the player never asked
        // for a second time.
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: Version::Release("Release-4.19.1".to_owned()),
            },
            flavor: Flavor::CommunityPatch,
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Mods,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::AlwaysCompile,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
        // Modpack mode with extra picks - names with spaces and parentheses, like real
        // mod folders have.
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: Version::Release("Release-4.19.1".to_owned()),
            },
            flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Modpack,
            extra_mods: vec!["Even More Bonuses (v 3)".to_owned(), "My Modmod".to_owned()],
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
        // A Modpack of the player's own mods alone - neither Community Patch nor Vox Populi.
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: Version::Release("Release-4.19.1".to_owned()),
            },
            flavor: Flavor::OwnModsOnly,
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Modpack,
            extra_mods: vec!["My Modmod".to_owned()],
            luajit: LuaJitEngine::Stock,
            menu_theme: civ5vp_core::MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        },
    ];

    for configuration in configurations {
        let settings = Settings {
            game_installation: Some(PathBuf::from("/games/Sid Meier's Civilization V")),
            documents_folder: Some(PathBuf::from("/prefix/My Games/Sid Meier's Civilization 5")),
            configuration: Some(configuration),
            dev_checkout: None,
            launch_picks: None,
            ..Settings::default()
        };
        store.save(&settings).expect("the store is writable");
        assert_eq!(store.load().expect("just written"), settings);
    }
}

/// The settings file is the installer's own, in the App Data Store, and it is plain text a
/// person can read.
#[test]
fn the_settings_file_lives_in_the_app_data_store() {
    let temp = temp();
    let store = store(&temp);
    store
        .save(&Settings {
            game_installation: Some(PathBuf::from("/games/Sid Meier's Civilization V")),
            ..Settings::default()
        })
        .unwrap();

    let file = store.settings_file();
    assert!(
        file.starts_with(store.root()),
        "{file:?} is not in the store"
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("/games/Sid Meier's Civilization V"), "{text}");
}

/// A settings file from another version, or one somebody edited, must not stop the installer
/// from starting.
#[test]
fn unreadable_settings_do_not_stop_the_installer() {
    let temp = temp();
    let store = store(&temp);
    std::fs::create_dir_all(store.root()).unwrap();
    std::fs::write(
        store.settings_file(),
        "# hand-edited\nsomething-from-a-later-version = yes\nnot a key value line\n\
         game-installation = /games/Sid Meier's Civilization V\n",
    )
    .unwrap();

    let settings = store.load().expect("unknown lines are ignored, not fatal");
    assert_eq!(
        settings.game_installation,
        Some(PathBuf::from("/games/Sid Meier's Civilization V")),
    );
    assert_eq!(settings.configuration, None);
}

/// The folders and the last configuration pre-fill the next launch.
#[test]
fn remembered_folders_pre_fill_the_next_launch() {
    let temp = temp();
    let store = store(&temp);
    let library = temp.path().join("Steam");
    let game = steam::install_windows_game(&library);
    let documents = steam::create_proton_documents(&library);
    let configuration = InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: PathBuf::from("/home/player/src/Community-Patch-DLL"),
        },
        flavor: Flavor::CommunityPatch,
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    };

    store
        .save(&Settings {
            game_installation: Some(game.clone()),
            documents_folder: Some(documents.clone()),
            configuration: Some(configuration.clone()),
            dev_checkout: None,
            launch_picks: None,
            ..Settings::default()
        })
        .unwrap();

    // Nowhere to search: what comes back can only have come from the store.
    let startup = start_up(&store, &nowhere());

    assert_eq!(startup.game_installation, Some(game));
    assert_eq!(startup.documents_folder, Some(documents));
    assert_eq!(startup.configuration, Some(configuration));
    assert_eq!(
        startup.note, None,
        "nothing to explain: the folders are there"
    );
}

/// Nothing remembered yet - the first launch on a machine finds the game itself.
#[test]
fn a_first_launch_falls_back_to_detection() {
    let temp = temp();
    let library = temp.path().join("Steam");
    let game = steam::install_windows_game(&library);
    let documents = steam::create_proton_documents(&library);
    steam::write_library_folders(&library, &[&library]);

    let startup = start_up(
        &store(&temp),
        &SearchLocations {
            steam_roots: vec![library],
            documents_roots: Vec::new(),
        },
    );

    assert_eq!(startup.game_installation, Some(game));
    assert_eq!(startup.documents_folder, Some(documents));
    assert_eq!(startup.note, None);
}

/// The player moved their Steam library. What was remembered no longer validates, so
/// detection gets the last word.
#[test]
fn remembered_folders_that_are_gone_give_way_to_detection() {
    let temp = temp();
    let store = store(&temp);
    let library = temp.path().join("Steam");
    let game = steam::install_windows_game(&library);
    let documents = steam::create_proton_documents(&library);
    steam::write_library_folders(&library, &[&library]);

    store
        .save(&Settings {
            game_installation: Some(temp.path().join("an-old-drive/Sid Meier's Civilization V")),
            documents_folder: Some(temp.path().join("an-old-drive/Sid Meier's Civilization 5")),
            configuration: None,
            dev_checkout: None,
            launch_picks: None,
            ..Settings::default()
        })
        .unwrap();

    let startup = start_up(
        &store,
        &SearchLocations {
            steam_roots: vec![library],
            documents_roots: Vec::new(),
        },
    );

    assert_eq!(startup.game_installation, Some(game));
    assert_eq!(startup.documents_folder, Some(documents));
    assert!(
        !startup.log.is_empty(),
        "why the remembered folders were dropped belongs in the log (rule 11)",
    );
}

/// Nothing remembered and nothing found: the launch still produces something the player can
/// act on, rather than an empty window.
#[test]
fn a_launch_with_nothing_to_go_on_explains_itself() {
    let temp = temp();
    let startup = start_up(&store(&temp), &nowhere());

    assert_eq!(startup.game_installation, None);
    assert_eq!(startup.documents_folder, None);
    let note = startup
        .note
        .expect("the player needs to be told what to do");
    assert!(note.contains("Civilization V"), "got: {note}");
}

/// The native port refusal survives the trip through start-up: it is what the player sees.
#[test]
fn a_native_port_refusal_reaches_the_launch_note() {
    let temp = temp();
    let library = temp.path().join("Steam");
    steam::install_native_linux_port(&library);
    steam::create_proton_documents(&library);

    let startup = start_up(
        &store(&temp),
        &SearchLocations {
            steam_roots: vec![library],
            documents_roots: Vec::new(),
        },
    );

    let note = startup.note.expect("a refusal explains itself");
    assert!(note.contains("Proton"), "got: {note}");
    assert_eq!(
        startup.game_installation, None,
        "there is nothing to install into"
    );
}

/// The App Data Store is the platform's app-data location, not somewhere next to the exe.
#[test]
fn the_platform_app_data_store_is_the_platform_app_data_location() {
    let store = AppDataStore::for_this_platform().expect("this machine has an app-data location");
    assert!(store.root().is_absolute(), "{:?}", store.root());

    #[cfg(unix)]
    {
        let expected = match std::env::var_os("XDG_DATA_HOME") {
            Some(xdg) if !xdg.is_empty() => PathBuf::from(xdg),
            _ => PathBuf::from(std::env::var_os("HOME").expect("HOME is set")).join(".local/share"),
        };
        assert_eq!(store.root(), expected.join("civ5vp-installer"));
    }
}

/// A Flavor chosen before the sources have been pointed at anything is still remembered.
///
/// The Install Configuration is otherwise remembered whole or not at all, which is right for
/// everything except the Installation Source: on a first run nobody has named one yet, and
/// dropping the whole configuration over that would mean the Flavor silently never persisted.
#[test]
fn a_configuration_with_no_installation_source_still_remembers_its_flavor() {
    let store = AppDataStore::at(tempfile::tempdir().unwrap().path().join("app-data"));

    store
        .save(&Settings {
            game_installation: None,
            documents_folder: None,
            configuration: Some(InstallConfiguration {
                source: InstallationSource::unchosen(),
                flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
                forty_three_civs: FortyThreeCivs::Enabled,
                build_configuration: BuildConfiguration::Release,
                install_mode: InstallMode::Mods,
                extra_mods: Vec::new(),
                luajit: LuaJitEngine::Stock,
                menu_theme: civ5vp_core::MenuTheme::Stock,
                dll_source: DllSource::ShippedWhenCurrent,
                patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
            }),
            dev_checkout: None,
            launch_picks: None,
            ..Settings::default()
        })
        .unwrap();

    let restored = store
        .load()
        .unwrap()
        .configuration
        .expect("the Flavor and the toggles should have survived on their own");
    assert_eq!(restored.flavor, Flavor::VoxPopuli { eui: Eui::Enabled });
    assert_eq!(restored.forty_three_civs, FortyThreeCivs::Enabled);
    assert_eq!(restored.source, InstallationSource::unchosen());
}

/// A remembered Version survives a run that never touches the source, so that a build with no
/// Version picker cannot quietly throw one away.
#[test]
fn a_remembered_upstream_version_survives_a_round_trip() {
    let store = AppDataStore::at(tempfile::tempdir().unwrap().path().join("app-data"));
    let chosen = InstallationSource::UpstreamCache {
        version: Version::Release("Release-5.4.2".to_owned()),
    };

    store
        .save(&Settings {
            game_installation: None,
            documents_folder: None,
            configuration: Some(InstallConfiguration {
                source: chosen.clone(),
                flavor: Flavor::CommunityPatch,
                forty_three_civs: FortyThreeCivs::Disabled,
                build_configuration: BuildConfiguration::Release,
                install_mode: InstallMode::Mods,
                extra_mods: Vec::new(),
                luajit: LuaJitEngine::Stock,
                menu_theme: civ5vp_core::MenuTheme::Stock,
                dll_source: DllSource::ShippedWhenCurrent,
                patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
            }),
            dev_checkout: None,
            launch_picks: None,
            ..Settings::default()
        })
        .unwrap();

    assert_eq!(
        store.load().unwrap().configuration.unwrap().source,
        chosen,
        "the remembered Version should come back exactly",
    );
}

/// The Dev-mode checkout is remembered on its own, not inside the configuration: naming it
/// once, then installing from GitHub, must not cost the player the path.
#[test]
fn the_dev_checkout_outlives_a_switch_back_to_github() {
    let store = AppDataStore::at(tempfile::tempdir().unwrap().path().join("app-data"));
    store
        .save(&Settings {
            game_installation: None,
            documents_folder: None,
            // The active source is GitHub - the checkout is not part of the configuration.
            configuration: Some(InstallConfiguration {
                source: InstallationSource::UpstreamCache {
                    version: Version::Release("Release-5.4.3".to_owned()),
                },
                flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
                forty_three_civs: FortyThreeCivs::Disabled,
                build_configuration: BuildConfiguration::Release,
                install_mode: InstallMode::Mods,
                extra_mods: Vec::new(),
                luajit: LuaJitEngine::Stock,
                menu_theme: civ5vp_core::MenuTheme::Stock,
                dll_source: DllSource::ShippedWhenCurrent,
                patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
            }),
            dev_checkout: Some(PathBuf::from("/home/player/src/Community-Patch-DLL")),
            launch_picks: None,
            ..Settings::default()
        })
        .unwrap();

    let startup = start_up(&store, &nowhere());

    assert_eq!(
        startup.dev_checkout,
        Some(PathBuf::from("/home/player/src/Community-Patch-DLL")),
    );
}

/// A key this build has never heard of survives a save.
///
/// The real case: a player keeps two installer versions on one machine and runs the older
/// one. It rewrites the settings whole from the fields it knows, and every choice only the
/// newer build understands would otherwise vanish - silently, and invisibly until they go
/// looking for the setting again.
#[test]
fn a_setting_this_build_does_not_understand_survives_being_rewritten() {
    let temp = temp();
    let store = store(&temp);

    // Written by some future build: one key this one knows, one it does not.
    store.save(&Settings::default()).unwrap();
    let path = store.settings_file();
    let seeded = std::fs::read_to_string(&path).unwrap()
        + "\nsomething-from-the-future = keep me\ngame-installation = /somewhere\n";
    std::fs::write(&path, seeded).unwrap();

    store
        .save(&Settings {
            game_installation: Some(PathBuf::from("/elsewhere")),
            ..Settings::default()
        })
        .unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.contains("something-from-the-future = keep me"),
        "an unknown key must be carried across, got:\n{written}"
    );
    assert!(
        written.contains("game-installation = /elsewhere"),
        "a known key must still be rewritten from this build's own state, got:\n{written}"
    );
    assert!(
        !written.contains("/somewhere"),
        "the old value of a known key must not survive, got:\n{written}"
    );
}

/// A settings file from before the 64-bit choice existed has no line for it: that player never
/// chose the patch, so the next install is 32-bit, as theirs always was (ADR-0022).
#[test]
fn a_settings_file_older_than_the_64_bit_choice_stays_32_bit() {
    let temp = temp();
    let store = store(&temp);
    store
        .save(&Settings {
            configuration: Some(InstallConfiguration {
                source: InstallationSource::unchosen(),
                flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
                forty_three_civs: FortyThreeCivs::Disabled,
                build_configuration: BuildConfiguration::Release,
                install_mode: InstallMode::Mods,
                extra_mods: Vec::new(),
                luajit: LuaJitEngine::Stock,
                menu_theme: civ5vp_core::MenuTheme::Stock,
                dll_source: DllSource::ShippedWhenCurrent,
                patch64: civ5vp_core::Patch64Choice::newest(),
            }),
            ..Settings::default()
        })
        .unwrap();
    let path = store.settings_file();
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("patch64 = newest"), "{written}");
    let older: String = written
        .lines()
        .filter(|line| !line.starts_with("patch64"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&path, older).unwrap();

    let restored = store.load().unwrap().configuration.unwrap();
    assert_eq!(restored.patch64, civ5vp_core::Patch64Choice::ThirtyTwoBit);
}

/// A key this build knows but did not write on this run must not come back from the old
/// file. `version` belongs to a configuration; with no configuration there is no version,
/// and resurrecting the previous one would install something nobody chose.
#[test]
fn a_known_key_left_out_this_time_is_not_resurrected() {
    let temp = temp();
    let store = store(&temp);
    let path = store.settings_file();

    store
        .save(&Settings {
            configuration: Some(InstallConfiguration {
                source: InstallationSource::UpstreamCache {
                    version: Version::Release("Release-4.0".to_owned()),
                },
                flavor: Flavor::CommunityPatch,
                forty_three_civs: FortyThreeCivs::Disabled,
                build_configuration: BuildConfiguration::Release,
                install_mode: InstallMode::Mods,
                extra_mods: Vec::new(),
                luajit: LuaJitEngine::Stock,
                menu_theme: civ5vp_core::MenuTheme::Stock,
                dll_source: DllSource::ShippedWhenCurrent,
                patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
            }),
            ..Settings::default()
        })
        .unwrap();
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Release-4.0")
    );

    store.save(&Settings::default()).unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        !written.contains("Release-4.0"),
        "a known key this build chose not to write must stay gone, got:\n{written}"
    );
}

/// The Launch Picks are remembered as given, and "none ticked" is remembered as a choice: only
/// a player who never had any starts from the game's own ticks.
#[test]
fn the_launch_picks_are_remembered_and_none_is_a_choice() {
    let store = AppDataStore::at(tempfile::tempdir().unwrap().path().join("app-data"));
    let save = |picks: Option<Vec<String>>| {
        store
            .save(&Settings {
                game_installation: None,
                documents_folder: None,
                configuration: None,
                dev_checkout: None,
                launch_picks: picks,
                ..Settings::default()
            })
            .unwrap();
        store.load().unwrap().launch_picks
    };

    let picks = vec![
        "8411a7a8-dad3-4622-a18e-fcc18324c799".to_owned(),
        "d1b6328c-ff44-4b0d-aad7-c657f83610cd".to_owned(),
    ];
    assert_eq!(save(Some(picks.clone())), Some(picks));
    assert_eq!(save(Some(Vec::new())), Some(Vec::new()));
    assert_eq!(save(None), None);
}

/// Every line the settings write is read back as this build wrote it last, saved over a file
/// that held other values: a key missing from the list of those this build writes was carried
/// over from the old file as another version's, after the new line, and the old value won.
/// The folded kinds of "Mods to download" were such a key - the first fold stayed forever
/// (found 2026-12-05).
#[test]
fn every_remembered_choice_can_change_again() {
    let temp = temp();
    let store = store(&temp);
    let first = Settings {
        launch_picks: Some(vec!["a".into()]),
        notice_read: true,
        build_tools_agreed: true,
        menu_offer_declined: true,
        folded_mod_kinds: vec!["UI".into()],
        follows_newest_release: true,
        start_directly: true,
        mod_groups: vec![
            civ5vp_core::ModGroup {
                name: "Big games".into(),
                members: vec![civ5vp_core::ModGroupMember {
                    id: "a".into(),
                    name: "A: the mod".into(),
                }],
            },
            civ5vp_core::ModGroup {
                name: "Small".into(),
                members: Vec::new(),
            },
        ],
        ..Settings::default()
    };
    store.save(&first).unwrap();
    assert_eq!(store.load().unwrap(), first, "every group, in order");
    for second in [
        Settings {
            launch_picks: Some(vec!["b".into()]),
            folded_mod_kinds: vec!["UI".into(), "Custom Civ".into()],
            mod_groups: first.mod_groups[1..].to_vec(),
            ..first.clone()
        },
        Settings::default(),
    ] {
        store.save(&second).unwrap();
        assert_eq!(store.load().unwrap(), second);
        let text = std::fs::read_to_string(store.root().join("settings.txt")).unwrap();
        assert!(!text.contains("different version"), "nothing carried as unknown:\n{text}");
    }
}

/// A player on "Latest release" is remembered as following the newest, beside the tag it
/// named: the tag lets the page know what is installed before the Releases are listed, the
/// line that it was the newest and not a Release picked by name (found 2026-12-05).
#[test]
fn following_the_newest_release_is_remembered() {
    let temp = temp();
    let store = store(&temp);
    store
        .save(&Settings {
            follows_newest_release: true,
            ..Settings::default()
        })
        .unwrap();
    let text = std::fs::read_to_string(store.root().join("settings.txt")).unwrap();
    assert!(text.contains("follow-newest-release = on"), "{text}");
    assert!(start_up(&store, &nowhere()).follows_newest_release);
    store.save(&Settings::default()).unwrap();
    assert!(!start_up(&store, &nowhere()).follows_newest_release);
}

/// A configuration whose Release has no name yet reads back, as not naming a source: written
/// as `release:`, it read back as no configuration at all, and a pack of the player's own mods
/// built before the list of Releases arrived was taken for not installed (found 2026-12-05).
#[test]
fn a_release_not_named_yet_reads_back_as_unchosen() {
    let temp = temp();
    let store = store(&temp);
    let configuration = InstallConfiguration {
        source: InstallationSource::UpstreamCache {
            version: Version::Release(String::new()),
        },
        flavor: Flavor::OwnModsOnly,
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Modpack,
        extra_mods: vec!["A Mod".to_owned()],
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    };
    store
        .save(&Settings {
            configuration: Some(configuration.clone()),
            ..Settings::default()
        })
        .unwrap();
    let read = store.load().unwrap().configuration.expect("a configuration");
    assert_eq!(
        read,
        InstallConfiguration {
            source: InstallationSource::unchosen(),
            ..configuration
        }
    );
}

/// Play goes through Steam until the player unticks it (owner, 2026-12-09): a file without the
/// line - every file before it - reads as through Steam, and the direct start is written only
/// once chosen.
#[test]
fn starting_the_game_directly_is_off_until_chosen() {
    let temp = temp();
    let store = store(&temp);
    store.save(&Settings::default()).unwrap();
    let text = std::fs::read_to_string(store.root().join("settings.txt")).unwrap();
    assert!(!text.contains("start-directly"), "{text}");
    assert!(!start_up(&store, &nowhere()).start_directly);
    store
        .save(&Settings {
            start_directly: true,
            ..Settings::default()
        })
        .unwrap();
    let text = std::fs::read_to_string(store.root().join("settings.txt")).unwrap();
    assert!(text.contains("start-directly = on"), "{text}");
    assert!(start_up(&store, &nowhere()).start_directly);
}
