//! The 64-bit patch (ADR-0022): a Release installs with the patch's pack beside its DLL and
//! the patch's switch on, and every way of taking the patch out puts the game's own settings
//! back. The patch's installer is a fixture: stand-in files, laid out as the real one's.

mod support;

use std::fs;
use std::path::PathBuf;

use civ5vp_core::{
    BuildConfiguration, Core, DeploymentState, DllSource, Flavor, FortyThreeCivs,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, Patch64Catalog,
    Patch64Choice, Patch64Lookup, Patch64Offer, Patch64Status, ProgressReporter, Version,
};
use support::{
    FIXTURE_EXE_STAMP, FIXTURE_FORK_COMMIT, FIXTURE_PROXY, FIXTURE_X64_DLL,
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    PATCH64_DLL_MARKER, miniature_repo, patch64_payload, patch64_release, plant_exe, sha256_of,
};

/// The game's settings file as the game writes it at its first start: CRLF, the patch's keys
/// among others, two of them absent.
const CONFIG_INI: &str = "[Game]\r\nQuickCombat = 0\r\n\r\n[DisableSystems]\r\nOverlayDebug = 1\r\nDecal = 0\r\nForest = 0\r\nFOW = 0\r\nFluidFOW = 0\r\nRiver = 0\r\nColorKeyEdit = 1\r\n\r\n[Video]\r\nFullScreen = 1\r\n";

const DLL: &str = "MODS/(1) Community Patch/CvGameCore_Expansion2.dll";
const KEPT: &str = "MODS/(1) Community Patch/CvGameCore_Expansion2_x86.dll";

fn release_2_0(patch64: Patch64Choice) -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::UpstreamCache {
            version: Version::Release("Release-2.0".to_owned()),
        },
        // Vox Populi: the patch is made and tested for it only.
        flavor: Flavor::VoxPopuli {
            eui: civ5vp_core::Eui::Disabled,
        },
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Mods,
        extra_mods: Vec::new(),
        luajit: LuaJitEngine::Stock,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64,
    }
}

/// A game with Steam's current EXE and a config.ini, and a Core whose patch is made for the
/// miniature repo's shipped DLLs.
struct Setup {
    game: GameFixture,
    core: Core,
    _packs: tempfile::TempDir,
}

fn catalog() -> Patch64Catalog {
    Patch64Catalog::new(vec![
        patch64_release("0.1b5h1", "Release-2.0", "2026-11-28T19:47:02Z"),
        patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z"),
    ])
}

fn setup_with(catalog: Patch64Catalog, accepted: Option<PathBuf>) -> Setup {
    setup_with_payload(catalog, accepted, |_| {})
}

/// The same, with the patch's unpacked release changed first.
fn setup_with_payload(
    catalog: Patch64Catalog,
    accepted: Option<PathBuf>,
    change: impl FnOnce(&mut civ5vp_core::Patch64Payload),
) -> Setup {
    let game = GameFixture::new();
    plant_exe(
        &game.game_root().join("CivilizationV_DX11.exe"),
        FIXTURE_EXE_STAMP,
    );
    game.plant("config.ini", CONFIG_INI);
    let packs = tempfile::tempdir().unwrap();
    let repo = miniature_repo();
    let accepted =
        accepted.unwrap_or_else(|| repo.join("(1) Community Patch/CvGameCore_Expansion2.dll"));
    let mut payload = patch64_payload(
        packs.path(),
        &accepted,
        &repo.join("(3b) 43 Civs Community Patch/CvGameCore_Expansion2.dll"),
    );
    change(&mut payload);
    let core = Core::new(
        Box::new(FixtureSourceProvider::at_a_release_commit(repo).with_patch64(catalog, payload)),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    Setup {
        game,
        core,
        _packs: packs,
    }
}

fn setup() -> Setup {
    setup_with(catalog(), None)
}

fn install(setup: &Setup, configuration: &InstallConfiguration) -> Result<(), String> {
    let plan = setup
        .core
        .plan(configuration, &setup.game.folders())
        .map_err(|error| error.user_message())?;
    setup
        .core
        .execute(&plan, &ProgressReporter::silent())
        .map(|_| ())
        .map_err(|error| error.user_message())
}

fn shipped_dll() -> Vec<u8> {
    fs::read(miniature_repo().join("(1) Community Patch/CvGameCore_Expansion2.dll")).unwrap()
}

#[test]
fn a_release_installs_with_the_patch_beside_its_dll_and_the_switch_on() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let game = &setup.game;

    assert_eq!(
        game.read(DLL),
        FIXTURE_PROXY,
        "the proxy takes the DLL's place"
    );
    assert_eq!(
        fs::read(game.game_root().join(KEPT)).unwrap(),
        shipped_dll(),
        "Vox Populi's DLL is kept under the proxy's fallback name"
    );
    for file in [
        "vp64helper.exe",
        "vpproxy.ini",
        "VP64/server.exe",
        "VP64/CvGameCore_Expansion2_x64.dll",
    ] {
        assert!(
            game.game_root()
                .join("MODS/(1) Community Patch")
                .join(file)
                .is_file(),
            "{file} is beside the proxy"
        );
    }
    let config = game.read("config.ini");
    for key in ["Decal", "Forest", "FOW", "FluidFOW"] {
        assert!(
            config.contains(&format!("{key} = 1\r\n")),
            "{key} on in:\n{config}"
        );
    }
    assert!(
        config.contains("River = 0\r\n"),
        "keys not the patch's stay"
    );
    assert!(config.contains("[Video]\r\nFullScreen = 1\r\n"));
    assert!(game.game_root().join("vp64-config-side.ini").is_file());
    let options = game.read("VP64Options.ini");
    assert!(options.contains("ServerRenderer = 1"), "{options}");
    assert!(
        options.contains("AiDrainUnordered = 1"),
        "the release's option set: {options}"
    );
    assert!(
        game.read("MODS/(1) Community Patch/vpproxy.ini")
            .contains("mode=on")
    );
    assert_eq!(
        setup.core.patch64_status(&game.folders()),
        Patch64Status::On {
            label: Some("0.1b5h2".to_owned())
        }
    );
}

#[test]
fn the_newest_patch_is_the_one_installed_unless_one_is_named() {
    let setup = setup();
    let lookup_catalog = catalog();
    let chosen = release_2_0(Patch64Choice::newest());
    assert_eq!(
        setup
            .core
            .patch64_offer(&chosen, Patch64Lookup::Ready(&lookup_catalog))
            .release()
            .map(|release| release.label.as_str()),
        Some("0.1b5h2")
    );
    let named = release_2_0(Patch64Choice::SixtyFourBit {
        release: "0.1b5h1".to_owned(),
    });
    assert_eq!(
        setup
            .core
            .patch64_offer(&named, Patch64Lookup::Ready(&lookup_catalog))
            .release()
            .map(|release| release.label.as_str()),
        Some("0.1b5h1")
    );
}

#[test]
fn going_32_bit_puts_the_games_own_settings_back_byte_for_byte() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    install(&setup, &release_2_0(Patch64Choice::ThirtyTwoBit)).unwrap();
    let game = &setup.game;

    assert_eq!(game.read("config.ini"), CONFIG_INI);
    assert!(!game.game_root().join("vp64-config-side.ini").exists());
    assert!(!game.game_root().join("vp64-options-side.ini").exists());
    assert_eq!(fs::read(game.game_root().join(DLL)).unwrap(), shipped_dll());
    assert!(!game.game_root().join(KEPT).exists());
    assert!(
        !game
            .game_root()
            .join("MODS/(1) Community Patch/VP64")
            .exists()
    );
    assert_eq!(
        setup.core.patch64_status(&game.folders()),
        Patch64Status::NotInstalled
    );
}

#[test]
fn uninstall_puts_the_games_own_settings_back() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    setup
        .core
        .uninstall(&setup.game.folders(), &ProgressReporter::silent())
        .unwrap();
    assert_eq!(setup.game.read("config.ini"), CONFIG_INI);
    assert!(!setup.game.game_root().join("vp64-config-side.ini").exists());
    // The player's settings for the patch stay, as the patch's own removal keeps them.
    assert!(
        setup
            .game
            .read("VP64Options.ini")
            .contains("AiDrainUnordered = 1")
    );
}

#[test]
fn a_dll_the_patch_is_not_made_for_is_refused_before_the_game_is_touched() {
    let other = tempfile::NamedTempFile::new().unwrap();
    fs::write(other.path(), "some other DLL").unwrap();
    let setup = setup_with(catalog(), Some(other.path().to_path_buf()));
    let before = setup.game.files();
    let refusal = install(&setup, &release_2_0(Patch64Choice::newest())).unwrap_err();
    assert!(refusal.contains("Pick 32-bit"), "{refusal}");
    assert_eq!(setup.game.files(), before, "nothing in the game changed");
    assert_eq!(setup.game.read("config.ini"), CONFIG_INI);
}

#[test]
fn a_game_build_the_patch_does_not_know_is_refused() {
    let setup = setup();
    plant_exe(
        &setup.game.game_root().join("CivilizationV_DX11.exe"),
        (0x1234_5678, 0x0600_0000),
    );
    let before = setup.game.files();
    let refusal = install(&setup, &release_2_0(Patch64Choice::newest())).unwrap_err();
    assert!(refusal.contains("Civilization V was updated"), "{refusal}");
    assert_eq!(setup.game.files(), before);
}

#[test]
fn the_players_off_switch_survives_an_install_over_it() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let game = &setup.game;
    // The patch's own off switch: the game's settings back, mode=off.
    let ini = game
        .game_root()
        .join("MODS/(1) Community Patch/vpproxy.ini");
    let text = fs::read_to_string(&ini)
        .unwrap()
        .replace("mode=on", "mode=off");
    fs::write(&ini, text).unwrap();
    fs::remove_file(game.game_root().join("vp64-config-side.ini")).unwrap();
    fs::remove_file(game.game_root().join("vp64-options-side.ini")).unwrap();
    game.plant("config.ini", CONFIG_INI);

    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    assert!(
        game.read("MODS/(1) Community Patch/vpproxy.ini")
            .contains("mode=off")
    );
    assert_eq!(game.read("config.ini"), CONFIG_INI, "the switch stays off");
    assert!(matches!(
        setup.core.patch64_status(&game.folders()),
        Patch64Status::SwitchedOff { .. }
    ));

    setup.core.switch_patch64_on(&game.folders()).unwrap();
    assert!(game.read("config.ini").contains("FOW = 1\r\n"));
    assert!(
        game.read("MODS/(1) Community Patch/vpproxy.ini")
            .contains("mode=on")
    );
}

#[test]
fn a_game_never_started_gets_the_switch_once_it_has_its_config_ini() {
    let setup = setup();
    fs::remove_file(setup.game.game_root().join("config.ini")).unwrap();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let folders = setup.game.folders();
    assert!(matches!(
        setup.core.patch64_status(&folders),
        Patch64Status::WaitingForTheGame { .. }
    ));
    assert_eq!(setup.core.settle_patch64_switch(&folders), None);

    setup.game.plant("config.ini", CONFIG_INI);
    assert!(setup.core.settle_patch64_switch(&folders).is_some());
    assert!(setup.game.read("config.ini").contains("FOW = 1\r\n"));
    assert!(matches!(
        setup.core.patch64_status(&folders),
        Patch64Status::On { .. }
    ));
    assert_eq!(
        setup.core.settle_patch64_switch(&folders),
        None,
        "settled once, nothing more to do"
    );
}

#[test]
fn the_deployment_state_knows_32_bit_from_64_bit_and_a_newer_patch() {
    let setup = setup();
    let folders = setup.game.folders();
    let by_name = release_2_0(Patch64Choice::SixtyFourBit {
        release: "0.1b5h2".to_owned(),
    });
    install(&setup, &by_name).unwrap();
    let newest = release_2_0(Patch64Choice::newest());
    let catalog = catalog();
    assert_eq!(
        setup
            .core
            .deployment_state_with(&newest, &folders, Some(&catalog)),
        DeploymentState::Current
    );
    assert_eq!(
        setup
            .core
            .deployment_state(&release_2_0(Patch64Choice::ThirtyTwoBit), &folders),
        DeploymentState::OtherChoices
    );
    let newer = Patch64Catalog::new(vec![
        patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z"),
        patch64_release("0.1b6", "Release-2.0", "2026-12-05T00:00:00Z"),
    ]);
    assert_eq!(
        setup
            .core
            .deployment_state_with(&newest, &folders, Some(&newer)),
        DeploymentState::NewerPatch64 {
            installed: "0.1b5h2".to_owned(),
            newest: "0.1b6".to_owned(),
        }
    );
    // The patch on the disk is newer than the newest for this Release - made for a later one,
    // as 0.1b8 is for 5.5.1 while the page says 5.5: no "update" to an older patch (a player's
    // report, 2026-12-11).
    let later = Patch64Catalog::new(vec![
        patch64_release("0.1b5h1", "Release-2.0", "2026-11-28T00:00:00Z"),
        patch64_release("0.1b5h2", "Release-2.1", "2026-11-29T06:35:59Z"),
    ]);
    assert_eq!(
        setup
            .core
            .deployment_state_with(&newest, &folders, Some(&later)),
        DeploymentState::Current
    );
    // And by the label where the catalog no longer lists the one on the disk.
    let gone = Patch64Catalog::new(vec![patch64_release(
        "0.1b5",
        "Release-2.0",
        "2026-12-05T00:00:00Z",
    )]);
    assert_eq!(
        setup
            .core
            .deployment_state_with(&newest, &folders, Some(&gone)),
        DeploymentState::Current
    );
}

#[test]
fn which_patch_is_newer_goes_by_publication_then_by_the_label() {
    let catalog = Patch64Catalog::new(vec![
        patch64_release("0.1b7h1", "Release-5.5", "2026-12-07T00:59:15Z"),
        patch64_release("0.1b8", "Release-5.5.1", "2026-12-10T07:17:21Z"),
        patch64_release("0.1b7-test-flicker3", "Release-5.5", "2026-12-07T03:29:48Z"),
    ]);
    assert!(catalog.is_newer("0.1b8", "0.1b7h1"));
    assert!(!catalog.is_newer("0.1b7h1", "0.1b8"), "older for another Release");
    assert!(!catalog.is_newer("0.1b7h1", "0.1b7h1"));
    // Not listed: the labels' numbers decide.
    assert!(catalog.is_newer("0.1b10", "0.1b9"));
    assert!(catalog.is_newer("0.1b7h1", "0.1b7"), "a hotfix after what it fixes");
    assert!(!catalog.is_newer("0.1b7", "0.1b7h1"));
    assert!(catalog.is_newer("0.1b9", "0.1b8h3"));
}

#[test]
fn where_there_is_no_patch_the_install_is_32_bit_and_says_why() {
    let setup = setup();
    let catalog = catalog();
    let lookup = Patch64Lookup::Ready(&catalog);
    let mut cases = Vec::new();

    let mut checkout = release_2_0(Patch64Choice::newest());
    checkout.source = InstallationSource::LocalRepo {
        path: miniature_repo(),
    };
    cases.push(("a checkout", checkout));
    let mut older = release_2_0(Patch64Choice::newest());
    older.source = InstallationSource::UpstreamCache {
        version: Version::Release("Release-1.0".to_owned()),
    };
    cases.push(("a release without a patch", older));
    let mut own = release_2_0(Patch64Choice::newest());
    own.flavor = Flavor::OwnModsOnly;
    own.install_mode = InstallMode::Modpack;
    cases.push(("only your own mods", own));
    // Made and tested for Vox Populi only: locked with the Community Patch alone (owner,
    // 2026-12-06).
    let mut community_patch = release_2_0(Patch64Choice::newest());
    community_patch.flavor = Flavor::CommunityPatch;
    cases.push(("the Community Patch alone", community_patch));

    for (case, configuration) in cases {
        assert!(
            matches!(
                setup.core.patch64_offer(&configuration, lookup),
                Patch64Offer::NotOffered(_)
            ),
            "{case}"
        );
        assert_eq!(
            setup.core.settled_patch64(&configuration, lookup),
            Patch64Choice::ThirtyTwoBit,
            "{case}"
        );
    }
    let offline = release_2_0(Patch64Choice::newest());
    assert!(matches!(
        setup
            .core
            .patch64_offer(&offline, Patch64Lookup::Failed("offline")),
        Patch64Offer::NotOffered(_)
    ));
    assert_eq!(
        setup.core.settled_patch64(&offline, Patch64Lookup::Pending),
        Patch64Choice::newest(),
        "while the lookup runs the choice stands"
    );
}

#[test]
fn compile_the_dll_myself_compiles_the_64_bit_dll_and_stamps_the_pack_for_it() {
    let setup = setup();
    let mut configuration = release_2_0(Patch64Choice::newest());
    configuration.dll_source = DllSource::AlwaysCompile;
    install(&setup, &configuration).unwrap();
    let game = &setup.game;
    let home = game.game_root().join("MODS/(1) Community Patch");

    let built = fs::read(home.join("VP64/CvGameCore_Expansion2_x64.dll")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&built),
        format!("{PATCH64_DLL_MARKER} {FIXTURE_FORK_COMMIT} c++14"),
        "the DLL compiled from the commit the manifest names"
    );
    assert_eq!(
        fs::read(game.game_root().join(KEPT)).unwrap(),
        shipped_dll(),
        "the 32-bit fallback stays the release's, the one the pack is made for"
    );
    let built_hash = sha256_of(&built);
    let purity = fs::read(home.join("VP64/purity.tsv")).unwrap();
    assert!(
        String::from_utf8_lossy(&purity).contains(&format!("dll_sha256\t{built_hash}\r\n")),
        "purity.tsv names the built DLL"
    );
    let manifest = game.read("MODS/(1) Community Patch/VP64/manifest.json");
    assert!(
        manifest.contains(&format!("\"sha256\": \"{built_hash}\"")),
        "{manifest}"
    );
    assert!(
        manifest.contains(&format!("\"sha256\": \"{}\"", sha256_of(&purity))),
        "the manifest names the rewritten purity.tsv: {manifest}"
    );
    assert!(!manifest.contains(&sha256_of(FIXTURE_X64_DLL.as_bytes())));
    assert_eq!(
        setup.core.patch64_status(&game.folders()),
        Patch64Status::On {
            label: Some("0.1b5h2".to_owned())
        }
    );
}

/// The newest fixture release with `vp64-<commit>.profdata` among its files.
fn catalog_with_profile(commit: &str, sha256: Option<&str>) -> Patch64Catalog {
    let mut newest = patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z");
    newest.profile = Some(Box::new(civ5vp_core::Patch64Profile {
        asset_name: format!("vp64-{commit}.profdata"),
        asset_url: "https://example.invalid/profile".to_owned(),
        size: 7,
        sha256: sha256.map(str::to_owned),
    }));
    Patch64Catalog::new(vec![newest])
}

fn compiled_64_bit_dll(catalog: Patch64Catalog) -> String {
    let setup = setup_with(catalog, None);
    let mut configuration = release_2_0(Patch64Choice::newest());
    configuration.dll_source = DllSource::AlwaysCompile;
    install(&setup, &configuration).unwrap();
    setup
        .game
        .read("MODS/(1) Community Patch/VP64/CvGameCore_Expansion2_x64.dll")
}

/// A release that publishes the profile its DLL was compiled with has the DLL compiled here
/// with it too - when it is that source's, and a checksum vouches for the file.
#[test]
fn the_64_bit_dll_is_compiled_with_the_releases_own_profile() {
    let sha = "8fe13cfb6407a12f9c4bf51be79cc39965e76cb8d75435b87cd8d5918d86d0ca";
    let plain = format!("{PATCH64_DLL_MARKER} {FIXTURE_FORK_COMMIT} c++14");
    assert_eq!(
        compiled_64_bit_dll(catalog_with_profile(&FIXTURE_FORK_COMMIT[..9], Some(sha))),
        format!("{plain} with vp64-{}.profdata", &FIXTURE_FORK_COMMIT[..9])
    );
    assert_eq!(
        compiled_64_bit_dll(catalog_with_profile("79e4e8100", Some(sha))),
        plain,
        "a profile trained on another source is left out"
    );
    assert_eq!(
        compiled_64_bit_dll(catalog_with_profile(&FIXTURE_FORK_COMMIT[..9], None)),
        plain,
        "a profile no checksum vouches for is left out"
    );
}

/// The defines a release's DLL is compiled with are the release's; one made with another compiler
/// is not compiled here, and its own DLL goes in.
#[test]
fn the_64_bit_dll_is_compiled_as_the_release_says() {
    let compiled = |llvm: &str| {
        let setup = setup_with_changed_package(None, |package| {
            package.dll_build = Some(civ5vp_core::Patch64DllBuild {
                llvm: llvm.to_owned(),
                marker_defines: vec![(
                    "Lamps.h".to_owned(),
                    vec!["LAMPS".to_owned(), "LAMPS_2".to_owned()],
                )],
            });
        });
        let mut configuration = release_2_0(Patch64Choice::newest());
        configuration.dll_source = DllSource::AlwaysCompile;
        install(&setup, &configuration).unwrap();
        setup
            .game
            .read("MODS/(1) Community Patch/VP64/CvGameCore_Expansion2_x64.dll")
    };
    assert_eq!(
        compiled("0.0.1"),
        format!("{PATCH64_DLL_MARKER} {FIXTURE_FORK_COMMIT} c++14 Lamps.h:LAMPS,LAMPS_2")
    );
    assert_eq!(compiled("0.0.2"), FIXTURE_X64_DLL);
}

/// A release that says how its DLL is compiled, in a way this installer cannot read, gets its own
/// DLL: one compiled by the list for a release that says nothing would be another.
#[test]
fn a_64_bit_dll_is_not_compiled_by_a_description_that_cannot_be_read() {
    let setup = setup_with_changed_package(None, |package| package.dll_build_unread = true);
    let mut configuration = release_2_0(Patch64Choice::newest());
    configuration.dll_source = DllSource::AlwaysCompile;
    let plan = setup.core.plan(&configuration, &setup.game.folders()).unwrap();
    let (sender, events) = std::sync::mpsc::channel();
    setup
        .core
        .execute(&plan, &ProgressReporter::to_channel(sender))
        .unwrap();
    assert_eq!(
        setup
            .game
            .read("MODS/(1) Community Patch/VP64/CvGameCore_Expansion2_x64.dll"),
        FIXTURE_X64_DLL
    );
    let said: Vec<String> = events
        .try_iter()
        .filter(|event| event.heads_up)
        .map(|event| event.message)
        .collect();
    assert_eq!(
        said,
        ["The 64-bit patch 0.1b5h2 says how its DLL is compiled in a way this launcher cannot \
          read. The DLL of the release is installed instead."]
    );
}

/// A 64-bit DLL that cannot be compiled here does not cost the player the install: the
/// release's DLL goes in, its pack untouched, and the result says why.
#[test]
fn a_64_bit_dll_that_cannot_be_compiled_falls_back_to_the_releases() {
    let setup = setup_with_payload(catalog(), None, |payload| {
        for pack in &mut payload.packs {
            pack.fork_commit = None;
        }
    });
    let mut configuration = release_2_0(Patch64Choice::newest());
    configuration.dll_source = DllSource::AlwaysCompile;
    let plan = setup.core.plan(&configuration, &setup.game.folders()).unwrap();
    let (sender, events) = std::sync::mpsc::channel();
    setup
        .core
        .execute(&plan, &ProgressReporter::to_channel(sender))
        .unwrap();

    let home = setup.game.game_root().join("MODS/(1) Community Patch");
    assert_eq!(
        fs::read(home.join("VP64/CvGameCore_Expansion2_x64.dll")).unwrap(),
        FIXTURE_X64_DLL.as_bytes(),
        "the release's DLL"
    );
    let manifest = setup.game.read("MODS/(1) Community Patch/VP64/manifest.json");
    assert!(manifest.contains(&sha256_of(FIXTURE_X64_DLL.as_bytes())), "{manifest}");
    assert_eq!(
        setup.core.patch64_status(&setup.game.folders()),
        Patch64Status::On {
            label: Some("0.1b5h2".to_owned())
        }
    );
    let said: Vec<String> = events
        .try_iter()
        .filter(|event| event.heads_up)
        .map(|event| event.message)
        .collect();
    assert_eq!(
        said,
        ["The 64-bit patch 0.1b5h2 does not say which source its DLL was built from, so it \
          cannot be compiled here. The DLL of the release is installed instead."]
    );
}

#[test]
fn a_43_civ_install_takes_the_43_civ_pack() {
    let setup = setup();
    let mut forty_three = release_2_0(Patch64Choice::newest());
    forty_three.forty_three_civs = FortyThreeCivs::Enabled;
    install(&setup, &forty_three).unwrap();
    let kept = fs::read(setup.game.game_root().join(KEPT)).unwrap();
    assert_eq!(
        kept,
        fs::read(miniature_repo().join("(3b) 43 Civs Community Patch/CvGameCore_Expansion2.dll"))
            .unwrap()
    );
    assert_eq!(setup.game.read(DLL), FIXTURE_PROXY);
}

#[test]
fn the_switch_off_is_the_first_thing_an_install_without_the_patch_does() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    // A config.ini the switch cannot write: the 32-bit install must stop before it removes
    // anything, or the game would keep the patch's settings with nothing left to undo them.
    let config = setup.game.game_root().join("config.ini");
    let mut permissions = fs::metadata(&config).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&config, permissions.clone()).unwrap();
    let before = setup.game.files();
    let refusal = install(&setup, &release_2_0(Patch64Choice::ThirtyTwoBit));
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&config, permissions).unwrap();
    assert!(refusal.is_err());
    assert_eq!(setup.game.files(), before);
    // And what is installed is still known: the record was set to "unfinished" before the
    // switch refused, and the page took Play away from a game nothing had touched (found
    // 2026-12-05).
    assert_eq!(
        setup
            .core
            .deployment_state(&release_2_0(Patch64Choice::newest()), &setup.game.folders()),
        civ5vp_core::DeploymentState::Current
    );
}

/// A Modpack is what the game runs once it is in. Going from 64-bit through the Mods menu to
/// a 32-bit Modpack leaves the old MODS folders, the patch in them: that copy is not the
/// installed patch, and nothing turns its settings back on for a game that no longer has it.
#[test]
fn a_32_bit_modpack_is_32_bit_whatever_is_left_in_mods() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let pack = InstallConfiguration {
        install_mode: InstallMode::Modpack,
        ..release_2_0(Patch64Choice::ThirtyTwoBit)
    };
    // What a pack is built from: the game's own interface files and data.
    for (file, text) in [
        ("DLC/Expansion2/UI/InGame/InGame.lua", "-- base\n"),
        ("DLC/Expansion2/UI/InGame/CityView/CityView.lua", "-- base\n"),
        ("DLC/Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua", "-- base\n"),
        (
            "DLC/Expansion2/Gameplay/CIV5Fixture.xml",
            "<?xml version=\"1.0\"?>\n<GameData>\n</GameData>\n",
        ),
    ] {
        setup.game.plant(file, text);
    }
    let snapshot = setup.game.work_dir().join("modpack-base");
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(snapshot.join("Civ5DebugDatabase.db"), "pristine base").unwrap();
    fs::write(snapshot.join("Localization-Merged.db"), "pristine text").unwrap();
    install(&setup, &pack).unwrap();
    let game = &setup.game;
    let folders = game.folders();
    assert!(
        game.game_root().join(KEPT).exists(),
        "the MODS copy, patch and all, is left as a Modpack install leaves it"
    );

    assert_eq!(game.read("config.ini"), CONFIG_INI);
    assert_eq!(
        setup.core.patch64_status(&folders),
        Patch64Status::NotInstalled
    );
    assert_eq!(setup.core.settle_patch64_switch(&folders), None);
    assert_eq!(
        game.read("config.ini"),
        CONFIG_INI,
        "the patch's settings stay out of a game without the patch"
    );
    assert_eq!(
        setup.core.deployment_state(&pack, &folders),
        civ5vp_core::DeploymentState::Current
    );
}

/// A Modpack of the player's own mods holds no Community Patch, so no patch: the one an
/// earlier 64-bit install left in MODS is not the game's any more. Read as "no Community Patch
/// in the pack, so look in MODS", it was found there, its switch was turned back on at the next
/// start - the game without the proxy, drawing no forests and no fog - and the page read
/// "Apply changes" for good (found 2026-12-05).
#[test]
fn a_modpack_of_own_mods_does_not_switch_a_patch_left_in_mods_back_on() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    for (file, text) in [
        ("DLC/Expansion2/UI/InGame/InGame.lua", "-- base\n"),
        ("DLC/Expansion2/UI/InGame/CityView/CityView.lua", "-- base\n"),
        ("DLC/Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua", "-- base\n"),
        (
            "DLC/Expansion2/Gameplay/CIV5Fixture.xml",
            "<?xml version=\"1.0\"?>\n<GameData>\n</GameData>\n",
        ),
        (
            "MODS/Even More Bonuses/Even More Bonuses.modinfo",
            "<Mod id=\"11111111-2222-3333-4444-555555555555\" version=\"3\">\n\
             <Actions><OnModActivated>\n\
             <UpdateDatabase>Data/MoreBonuses.sql</UpdateDatabase>\n\
             </OnModActivated></Actions>\n</Mod>",
        ),
        ("MODS/Even More Bonuses/Data/MoreBonuses.sql", "UPDATE Defines SET Value = 2;"),
    ] {
        setup.game.plant(file, text);
    }
    let snapshot = setup.game.work_dir().join("modpack-base");
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(snapshot.join("Civ5DebugDatabase.db"), "pristine base").unwrap();
    fs::write(snapshot.join("Localization-Merged.db"), "pristine text").unwrap();
    let own = InstallConfiguration {
        source: InstallationSource::unchosen(),
        flavor: Flavor::OwnModsOnly,
        install_mode: InstallMode::Modpack,
        extra_mods: vec!["Even More Bonuses".to_owned()],
        ..release_2_0(Patch64Choice::ThirtyTwoBit)
    };
    install(&setup, &own).unwrap();
    let game = &setup.game;
    let folders = game.folders();
    assert!(game.game_root().join(KEPT).exists(), "the patch is left in MODS");
    assert_eq!(game.read("config.ini"), CONFIG_INI);
    assert_eq!(
        setup.core.patch64_status(&folders),
        Patch64Status::NotInstalled
    );
    assert_eq!(setup.core.settle_patch64_switch(&folders), None);
    assert_eq!(game.read("config.ini"), CONFIG_INI, "the switch stays off");
    assert_eq!(
        setup.core.deployment_state(&own, &folders),
        civ5vp_core::DeploymentState::Current
    );
}

/// A player who deletes config.ini - the usual first step when the game misbehaves - can
/// still uninstall: there is nothing left in it to put back.
#[test]
fn uninstall_works_with_config_ini_gone() {
    let setup = setup();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let game = &setup.game;
    fs::remove_file(game.game_root().join("config.ini")).unwrap();

    setup
        .core
        .uninstall(&game.folders(), &ProgressReporter::silent())
        .unwrap();
    assert!(!game.game_root().join("MODS/(1) Community Patch").exists());
    assert!(!game.game_root().join("vp64-config-side.ini").exists());
    // And a 32-bit install over it likewise.
    game.plant("config.ini", CONFIG_INI);
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    fs::remove_file(game.game_root().join("config.ini")).unwrap();
    install(&setup, &release_2_0(Patch64Choice::ThirtyTwoBit)).unwrap();
}

/// A game first started from Steam, the installer closed: its config.ini is there, the
/// patch's settings are not in it. That is not "on" - it still waits to be settled.
#[test]
fn a_patch_whose_settings_are_not_in_yet_is_not_on() {
    let setup = setup();
    fs::remove_file(setup.game.game_root().join("config.ini")).unwrap();
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let folders = setup.game.folders();
    setup.game.plant("config.ini", CONFIG_INI);

    assert!(
        matches!(
            setup.core.patch64_status(&folders),
            Patch64Status::WaitingForTheGame { .. }
        ),
        "{:?}",
        setup.core.patch64_status(&folders)
    );
    assert!(setup.core.settle_patch64_switch(&folders).is_some());
    assert!(matches!(
        setup.core.patch64_status(&folders),
        Patch64Status::On { .. }
    ));
}

/// An install takes the patch's releases the page looked up this session: it puts in the
/// release the page offered without asking GitHub again, which takes seconds. Here GitHub would
/// now answer with no release at all, and an install asking it would refuse.
#[test]
fn an_install_takes_the_releases_the_page_looked_up() {
    let configuration = release_2_0(Patch64Choice::newest());
    let page = catalog();

    let asked_again = setup_with(Patch64Catalog::new(Vec::new()), None);
    assert!(install(&asked_again, &configuration).unwrap_err().contains("no 64-bit patch"));

    let setup = setup_with(Patch64Catalog::new(Vec::new()), None);
    let folders = setup.game.folders();
    let plan = setup.core.plan(&configuration, &folders).unwrap();
    setup
        .core
        .execute_with(&plan, Some(page.clone()), &ProgressReporter::silent())
        .unwrap();
    assert_eq!(
        setup.core.deployment_state_with(&configuration, &folders, Some(&page)),
        DeploymentState::Current
    );
}

/// Vox Populi 5.5.1 came out two days before a 64-bit patch for it (2026-12-08): "Latest
/// release" with the patch chosen stays on the newest Release the patch has, and says why,
/// until the patch for the newest is out - then it is the newest, and the page offers the
/// update. A Release picked by name is told when a newer one has the patch: nothing else on
/// the page moves a pick made by name, and a player missed the patch for 5.5.1 (2026-12-10).
#[test]
fn latest_release_with_the_patch_waits_for_the_patch_and_a_pick_by_name_is_told() {
    let setup = setup();
    let releases = vec!["Release-2.1".to_owned(), "Release-2.0".to_owned()];
    let sixty_four = release_2_0(Patch64Choice::newest());
    let thirty_two = release_2_0(Patch64Choice::ThirtyTwoBit);

    // The patch has nothing for 2.1 yet.
    let before = catalog();
    let lookup = Patch64Lookup::Ready(&before);
    let newest = |configuration: &InstallConfiguration, lookup| {
        setup.core.newest_release_for(configuration, &releases, lookup)
    };
    assert_eq!(newest(&sixty_four, lookup).as_deref(), Some("Release-2.0"));
    assert_eq!(newest(&thirty_two, lookup).as_deref(), Some("Release-2.1"));
    assert_eq!(
        newest(&sixty_four, Patch64Lookup::Pending).as_deref(),
        Some("Release-2.1"),
        "the newest while the patch is still being looked up"
    );
    assert_eq!(
        setup.core.patch64_release_news(&sixty_four, None, None, &releases, lookup).as_deref(),
        Some(
            "Vox Populi 2.1 is out, and there is no 64-bit patch for it yet: \"Latest release\" \
             stays on 2.0 with the patch until there is. To play 2.1 now, choose 32-bit."
        )
    );
    assert_eq!(
        setup.core.patch64_release_news(&thirty_two, None, None, &releases, lookup),
        None,
        "32-bit follows the newest and has nothing to say"
    );
    assert_eq!(
        setup.core.patch64_release_news(&sixty_four, Some("Release-2.0"), None, &releases, lookup),
        None,
        "2.0 by name is the newest with the patch"
    );

    // The patch for 2.1 is out.
    let mut releases_after = catalog().releases().to_vec();
    releases_after.insert(0, support::patch64_release("0.1b8", "Release-2.1", "2026-12-10T07:17:21Z"));
    let after = Patch64Catalog::new(releases_after);
    let lookup = Patch64Lookup::Ready(&after);
    assert_eq!(newest(&sixty_four, lookup).as_deref(), Some("Release-2.1"));
    assert_eq!(setup.core.patch64_release_news(&sixty_four, None, None, &releases, lookup), None);
    assert_eq!(
        setup.core.patch64_release_news(&sixty_four, Some("Release-2.0"), None, &releases, lookup).as_deref(),
        Some(
            "The 64-bit patch 0.1b8 is out for Vox Populi 2.1. To get it, open More options \
             and pick \"Latest release\" as the Version."
        )
    );
    assert_eq!(
        setup.core.patch64_release_news(&thirty_two, Some("Release-2.0"), None, &releases, lookup),
        None,
        "a 32-bit pick by name is left alone"
    );
    // That patch already in the game - its own installer ran after Vox Populi was updated by
    // hand: the pick no longer matches the game, and that is what is said (a player's report,
    // 2026-12-11).
    assert_eq!(
        setup
            .core
            .patch64_release_news(&sixty_four, Some("Release-2.0"), Some("0.1b8"), &releases, lookup)
            .as_deref(),
        Some(
            "The 64-bit patch 0.1b8 in the game is made for Vox Populi 2.1, not 2.0. To install \
             the two together, open More options and pick \"Latest release\" as the Version."
        )
    );
}

// ---- releases that describe themselves in vp64-package.json (ADR-0050) ---------------------

const GRAPHICS_INI: &str = "[GraphicsDetailSettings]\r\nTerrain64Chunks = 4096\r\n";
const CHANGED: &str = "MODS/(2) Vox Populi/(2) Vox Populi.modinfo";

/// The two-release catalog with the newest one's `vp64-package.json`, and the payload it
/// unpacks to: one file of Vox Populi changed, one option, and `key` among the keys its switch
/// sets when one is given.
fn setup_with_package(key: Option<&str>) -> Setup {
    setup_with_changed_package(key, |_| {})
}

/// The same, its description changed first.
fn setup_with_changed_package(
    key: Option<&str>,
    change: impl FnOnce(&mut civ5vp_core::Patch64Package),
) -> Setup {
    let repo = miniature_repo();
    let original = fs::read(repo.join("(2) Vox Populi/(2) Vox Populi.modinfo")).unwrap();
    let dll = sha256_of(&shipped_dll());
    let mut switch = civ5vp_core::Patch64SwitchKeys::default();
    switch.ours.extend(key.map(str::to_owned));
    let mut package = civ5vp_core::Patch64Package {
        label: "0.1b5h2".to_owned(),
        vp_release: "Release-2.0".to_owned(),
        text: format!("{{\"package of\": \"0.1b5h2\", \"key\": {key:?}}}"),
        options: vec![civ5vp_core::Patch64OptionGroup {
            section: "Extras".to_owned(),
            options: Vec::new(),
        }],
        switch,
        file_changes: vec![civ5vp_core::Patch64FileChange {
            root: civ5vp_core::Patch64FileRoot::Mods,
            path: "(2) Vox Populi/(2) Vox Populi.modinfo".to_owned(),
            before: Some(sha256_of(&original)),
            after: sha256_of(b"changed"),
            modpack_ui_copy: None,
            from: "(2) Vox Populi/(2) Vox Populi.modinfo".to_owned(),
            pull_requests: Vec::new(),
        }],
        file_changes_dlls: vec![dll],
        ..civ5vp_core::Patch64Package::default()
    };
    change(&mut package);
    let mut newest = patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z");
    newest.package = Some(std::sync::Arc::new(package));
    let catalog = Patch64Catalog::new(vec![
        patch64_release("0.1b5h1", "Release-2.0", "2026-11-28T19:47:02Z"),
        newest,
    ]);
    let setup = setup_with_payload(catalog, None, |payload| {
        let changes = payload.packs[0].root.parent().unwrap().join("changes");
        fs::create_dir_all(changes.join("(2) Vox Populi")).unwrap();
        fs::write(
            changes.join("(2) Vox Populi/(2) Vox Populi.modinfo"),
            "changed",
        )
        .unwrap();
        payload.changes_root = Some(changes);
    });
    setup.game.plant("GraphicsSettingsDX11.ini", GRAPHICS_INI);
    setup
}

#[test]
fn a_release_with_a_package_file_brings_its_changes_to_vox_populi() {
    let setup = setup_with_package(None);
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let game = &setup.game;
    assert_eq!(game.read(CHANGED), "changed");
    let proxy_ini = game.read("MODS/(1) Community Patch/vpproxy.ini");
    assert!(
        proxy_ini.ends_with(
            "# the patch's own Lua changes to Vox Populi: 1 of 1 files replaced by the changed \
             versions\r\n"
        ),
        "{proxy_ini}"
    );
    assert!(
        game.read("MODS/(1) Community Patch/VP64/vp64-package.json")
            .contains("package of"),
        "the release's own description lies in its pack"
    );
    assert!(
        game.read("GraphicsSettingsDX11.ini")
            .contains("Terrain64Chunks = 16\r\n")
    );
    assert!(matches!(
        setup.core.patch64_status(&game.folders()),
        Patch64Status::On { .. }
    ));

    install(&setup, &release_2_0(Patch64Choice::ThirtyTwoBit)).unwrap();
    assert_ne!(game.read(CHANGED), "changed", "Vox Populi's own file again");
    assert_eq!(game.read("GraphicsSettingsDX11.ini"), GRAPHICS_INI);
    assert!(!game.game_root().join("vp64-graphics-side.ini").exists());
    assert_eq!(game.read("config.ini"), CONFIG_INI);
}

/// A graphics file that cannot be edited stops neither way out: the patch leaves, the player's own
/// number stays recorded, and it goes back once the file can be edited.
#[test]
fn a_graphics_file_that_cannot_be_put_back_does_not_stop_the_way_out() {
    const SIDE: &str = "vp64-graphics-side.ini";
    let capped = GRAPHICS_INI.replace("4096", "16");
    let twice = format!("{capped}Terrain64Chunks = 16\r\n");
    let setup = setup_with_package(None);
    let game = &setup.game;
    let thirty_two = release_2_0(Patch64Choice::ThirtyTwoBit);
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let recorded = game.read(SIDE);
    game.plant("GraphicsSettingsDX11.ini", &twice);

    let plan = setup.core.plan(&thirty_two, &game.folders()).unwrap();
    let (sender, events) = std::sync::mpsc::channel();
    setup
        .core
        .execute(&plan, &ProgressReporter::to_channel(sender))
        .unwrap();
    assert_eq!(
        setup.core.patch64_status(&game.folders()),
        Patch64Status::NotInstalled
    );
    assert_eq!(game.read("config.ini"), CONFIG_INI);
    assert_eq!(game.read("GraphicsSettingsDX11.ini"), twice);
    assert_eq!(game.read(SIDE), recorded);
    assert!(
        events
            .try_iter()
            .any(|event| event.message.contains("Terrain64Chunks more than once")),
        "the log says why"
    );
    setup
        .core
        .uninstall(&game.folders(), &ProgressReporter::silent())
        .unwrap();
    assert_eq!(game.read(SIDE), recorded);

    // In again, and out, with a file that can be edited: the number is the player's own.
    game.plant("GraphicsSettingsDX11.ini", &capped);
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    assert_eq!(game.read(SIDE), recorded);
    install(&setup, &thirty_two).unwrap();
    assert_eq!(game.read("GraphicsSettingsDX11.ini"), GRAPHICS_INI);
    assert!(!game.game_root().join(SIDE).exists());
}

/// A change outside the folders the installer owns is left, and the notice does not put it down to
/// another mod alone.
#[test]
fn the_notice_of_files_left_is_true_for_one_outside_the_claimed_folders() {
    let setup = setup_with_changed_package(None, |package| {
        package.file_changes[0].path = "Some Mod/A.lua".to_owned();
    });
    let plan = setup
        .core
        .plan(&release_2_0(Patch64Choice::newest()), &setup.game.folders())
        .unwrap();
    let (sender, events) = std::sync::mpsc::channel();
    setup
        .core
        .execute(&plan, &ProgressReporter::to_channel(sender))
        .unwrap();
    let said: Vec<String> = events
        .try_iter()
        .filter(|event| event.heads_up && event.message.contains("left these"))
        .map(|event| event.message)
        .collect();
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("not in a folder this launcher changes"), "{said:?}");
}

/// Which release is in the game is read from its own description, not out of the words of its
/// notice; without the description the notice is what there is.
#[test]
fn the_installed_release_is_named_by_its_description() {
    let setup = setup_with_package(None);
    install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
    let folders = setup.game.folders();
    let says = || match setup.core.patch64_status(&folders) {
        Patch64Status::On { label } => label,
        other => panic!("{other:?}"),
    };
    let home = "MODS/(1) Community Patch";
    setup
        .game
        .plant(&format!("{home}/VP64-NOTICE.txt"), "Another first line\r\n");
    assert_eq!(says().as_deref(), Some("0.1b5h2"));
    // The patch's own installer has put another release over it.
    setup.game.plant(
        &format!("{home}/VP64-NOTICE.txt"),
        "Vox Populi 64-bit patch 0.1b9, for Vox Populi 2.0\r\n",
    );
    assert_eq!(says().as_deref(), Some("0.1b9"));
    setup
        .game
        .plant(&format!("{home}/VP64-NOTICE.txt"), "Another first line\r\n");
    assert_eq!(
        setup
            .core
            .installed_configuration(&folders)
            .unwrap()
            .patch64,
        Patch64Choice::SixtyFourBit {
            release: "0.1b5h2".to_owned()
        }
    );
    fs::remove_file(
        setup
            .game
            .game_root()
            .join(format!("{home}/VP64/vp64-package.json")),
    )
    .unwrap();
    assert_eq!(says(), None);
    setup.game.plant(
        &format!("{home}/VP64-NOTICE.txt"),
        "Vox Populi 64-bit patch 0.1b9, for Vox Populi 2.0\r\n",
    );
    assert_eq!(says().as_deref(), Some("0.1b9"));
}

/// The patch's server, for ending it with the game: the program its description lists, in the
/// player's own pack, whatever it is called.
#[test]
fn the_patchs_server_is_the_program_its_description_lists() {
    let folders_of = |setup: &Setup| setup.game.folders();
    let home = |setup: &Setup| setup.game.game_root().join("MODS/(1) Community Patch/VP64");
    let old = setup();
    assert!(old.core.patch64_servers(&folders_of(&old)).is_empty(), "no patch");
    install(&old, &release_2_0(Patch64Choice::newest())).unwrap();
    // Put in by the patch's own installer, it has no description: what is in the folder counts.
    fs::write(home(&old).join("OldServer.exe"), "a program").unwrap();
    fs::write(home(&old).join("else.exe"), "a program").unwrap();
    let servers = old.core.patch64_servers(&folders_of(&old));
    assert!(servers.contains(&home(&old).join("OldServer.exe")), "{servers:?}");
    assert!(!servers.contains(&home(&old).join("else.exe")), "{servers:?}");

    let sha = "0".repeat(64);
    let files = [
        "VP64/PatchServer.exe",
        "VP64/tools/OtherServer.exe",
        "VP64/helper.exe",
        "AServer.exe",
    ];
    let zip = |forty_three_civs| civ5vp_core::Patch64PackageZip {
        forty_three_civs,
        asset_name: String::new(),
        asset_url: String::new(),
        size: 0,
        sha256: sha.clone(),
        accepted_dlls: Vec::new(),
        files: files
            .iter()
            .map(|path| ((*path).to_owned(), sha.clone()))
            .collect(),
    };
    let new = setup_with_changed_package(None, |package| package.zips = vec![zip(false), zip(true)]);
    install(&new, &release_2_0(Patch64Choice::newest())).unwrap();
    assert_eq!(
        new.core.patch64_servers(&folders_of(&new)),
        [home(&new).join("PatchServer.exe")]
    );

    // The folder's name in another case is the same folder.
    let mut other_case = zip(false);
    other_case.files = vec![("vp64/PatchServer.exe".to_owned(), sha.clone())];
    let new = setup_with_changed_package(None, |package| package.zips = vec![other_case]);
    install(&new, &release_2_0(Patch64Choice::newest())).unwrap();
    assert_eq!(
        new.core.patch64_servers(&folders_of(&new)),
        [home(&new).join("PatchServer.exe")]
    );
}

/// The options come with the list of releases: nothing is downloaded to show them.
#[test]
fn the_options_of_a_release_with_a_package_file_are_the_files() {
    let setup = setup_with_package(None);
    let catalog = setup
        .core
        .patch64_releases(&ProgressReporter::silent())
        .unwrap();
    let tree = setup
        .core
        .patch64_option_tree(&catalog.releases()[0], &ProgressReporter::silent())
        .unwrap();
    assert_eq!(tree.len(), 1, "the fixture's payload has no options at all");
}

/// A preset sets the options it names, all in one write of the file, and nothing else: what the
/// player set beside them stays, the switch's own option is never one of them, and an option can
/// be set on its own afterwards.
#[test]
fn a_preset_sets_the_options_it_names_and_no_other() {
    use civ5vp_core::{
        Patch64Option, Patch64OptionGroup, Patch64OptionKind, Patch64Preset, Patch64PresetValue,
        Patch64ValueChoice,
    };
    let option = |key: &str, default: i32, max: i32| Patch64Option {
        section: "Extras".to_owned(),
        key: key.to_owned(),
        title: key.to_owned(),
        help: String::new(),
        default,
        installs_as: None,
        min: 0,
        max,
        offer: None,
        kind: Patch64OptionKind::Switch,
        depth: 1,
        needs: None,
        locked: false,
        main_switch: false,
    };
    let tree = vec![Patch64OptionGroup {
        section: "Extras".to_owned(),
        options: vec![
            Patch64Option {
                locked: true,
                ..option("Fixed", 1, 1)
            },
            option("Lamps", 0, 1),
            Patch64Option {
                kind: Patch64OptionKind::Choice(vec![Patch64ValueChoice {
                    low: 0,
                    high: 128,
                    caption: "rings".to_owned(),
                }]),
                ..option("Rings", 4, 128)
            },
            Patch64Option {
                kind: Patch64OptionKind::Text {
                    on_text: "[64] ".to_owned(),
                },
                ..option("Prefix", 1, 1)
            },
            option("Untouched", 0, 1),
            option("AsItIs", 1, 1),
        ],
    }];
    let number = |key: &str, value| (key.to_owned(), Patch64PresetValue::Number(value));
    let preset = Patch64Preset {
        id: "evening".to_owned(),
        title: "Evening".to_owned(),
        help: "Lamps on.".to_owned(),
        values: vec![
            number("Fixed", 0),
            number("Lamps", 1),
            number("Rings", 12),
            ("Prefix".to_owned(), Patch64PresetValue::Text("mine ".to_owned())),
            number("AsItIs", 1),
            number("NotOfThisRelease", 1),
        ],
    };
    let setup = setup();
    let folders = setup.game.folders();
    let changes = |preset: &Patch64Preset| {
        let sections = setup.core.patch64_option_values(&folders, &tree);
        preset
            .changes(&sections)
            .iter()
            .map(|(state, _)| state.option.key.clone())
            .collect::<Vec<_>>()
    };
    setup.game.plant(
        "VP64Options.ini",
        "; mine\r\n[Extras]\r\nRings = 7 ; seven\r\nUntouched = 1\r\nUnknown = 5\r\n",
    );
    assert_eq!(changes(&preset), ["Lamps", "Rings", "Prefix"]);
    let written = setup
        .core
        .set_patch64_preset(&folders, &tree, &preset)
        .unwrap();
    assert_eq!(written.len(), 3, "{written:?}");
    let text = setup.game.read("VP64Options.ini");
    for line in [
        "; mine\r\n",
        "\r\nLamps = 1\r\n",
        "\r\nRings = 12",
        "\r\nPrefix = \"mine \"\r\n",
        "\r\nUntouched = 1\r\n",
        "\r\nUnknown = 5\r\n",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert!(!text.contains("Fixed") && !text.contains("AsItIs"), "{text}");
    assert!(changes(&preset).is_empty());
    assert!(
        setup
            .core
            .set_patch64_preset(&folders, &tree, &preset)
            .unwrap()
            .is_empty(),
        "nothing left to change"
    );
    setup
        .core
        .set_patch64_option(&folders, &tree[0].options[1], 0)
        .unwrap();
    assert_eq!(changes(&preset), ["Lamps"]);
}

/// Back to the shipped options in one write: every line of it or none, where one cannot be written.
#[test]
fn the_shipped_options_come_back_in_one_write() {
    use civ5vp_core::{Patch64Option, Patch64OptionGroup, Patch64OptionKind};
    let option = |key: &str, installs_as: Option<i32>| Patch64Option {
        section: "Extras".to_owned(),
        key: key.to_owned(),
        title: key.to_owned(),
        help: String::new(),
        default: 0,
        installs_as,
        min: 0,
        max: 9,
        offer: None,
        kind: Patch64OptionKind::Switch,
        depth: 1,
        needs: None,
        locked: false,
        main_switch: false,
    };
    let tree = |last: &str| {
        vec![Patch64OptionGroup {
            section: "Extras".to_owned(),
            options: vec![option("Lamps", None), option("Rings", Some(4)), option(last, None)],
        }]
    };
    let setup = setup();
    let folders = setup.game.folders();
    let changed = "[Extras]\r\nLamps = 1\r\nRings = 7\r\nMoss = 2\r\nTwo Words = 3\r\n";
    setup.game.plant("VP64Options.ini", changed);

    assert!(
        setup
            .core
            .reset_patch64_options(&folders, &tree("Two Words"))
            .is_err()
    );
    assert_eq!(setup.game.read("VP64Options.ini"), changed, "not half of it");

    let written = setup
        .core
        .reset_patch64_options(&folders, &tree("Moss"))
        .unwrap();
    let file = setup.game.game_root().join("VP64Options.ini");
    assert_eq!(
        written,
        ["Lamps = 0", "Rings = 4", "Moss = 0"]
            .map(|line| format!("64-bit patch option: [Extras] {line} in {}", file.display()))
    );
    assert_eq!(
        setup.game.read("VP64Options.ini"),
        "[Extras]\r\nLamps = 0\r\nRings = 4\r\nMoss = 0\r\nTwo Words = 3\r\n"
    );
    assert!(
        setup
            .core
            .reset_patch64_options(&folders, &tree("Moss"))
            .unwrap()
            .is_empty(),
        "nothing left to change"
    );
}

/// Before the install an option the file does not set shows what the install will write. A preset
/// that wants the patch's bare default there has to say so in the file.
#[test]
fn a_preset_holds_against_the_release_set_of_a_later_install() {
    use civ5vp_core::{
        Patch64Option, Patch64OptionGroup, Patch64OptionKind, Patch64Preset, Patch64PresetValue,
    };
    let tree = vec![Patch64OptionGroup {
        section: "Extras".to_owned(),
        options: vec![Patch64Option {
            section: "Extras".to_owned(),
            key: "Lamps".to_owned(),
            title: "Lamps".to_owned(),
            help: String::new(),
            default: 0,
            installs_as: Some(1),
            min: 0,
            max: 1,
            offer: None,
            kind: Patch64OptionKind::Switch,
            depth: 1,
            needs: None,
            locked: false,
            main_switch: false,
        }],
    }];
    let preset = |value| Patch64Preset {
        id: "p".to_owned(),
        title: "P".to_owned(),
        help: "h".to_owned(),
        values: vec![("Lamps".to_owned(), Patch64PresetValue::Number(value))],
    };
    let setup = setup();
    let folders = setup.game.folders();
    let sections = setup.core.patch64_option_values(&folders, &tree);
    assert!(preset(1).changes(&sections).is_empty());
    setup
        .core
        .set_patch64_preset(&folders, &tree, &preset(0))
        .unwrap();
    let text = setup.game.read("VP64Options.ini");
    assert!(text.contains("Lamps = 0\r\n"), "{text}");
}

/// A release can set another key of config.ini than this installer knows; what is in the game
/// says which go back, on the way to 32-bit and to a release that does not know the key.
#[test]
fn the_switch_sets_and_puts_back_the_keys_the_release_names() {
    for next in [
        Patch64Choice::ThirtyTwoBit,
        Patch64Choice::SixtyFourBit {
            release: "0.1b5h1".to_owned(),
        },
    ] {
        let setup = setup_with_package(Some("River"));
        let game = &setup.game;
        install(&setup, &release_2_0(Patch64Choice::newest())).unwrap();
        assert!(game.read("config.ini").contains("River = 1\r\n"));
        assert!(matches!(
            setup.core.patch64_status(&game.folders()),
            Patch64Status::On { .. }
        ));
        install(&setup, &release_2_0(next.clone())).unwrap();
        assert!(game.read("config.ini").contains("River = 0\r\n"), "{next:?}");
        assert_eq!(
            game.read("config.ini").contains("Decal = 1\r\n"),
            next.is_sixty_four_bit()
        );
    }
}

/// A release in a format this installer does not read is passed over for one it does, and the
/// page says there is more; alone, it is not offered.
#[test]
fn a_release_for_a_newer_launcher_asks_for_the_launchers_update() {
    let setup = setup();
    let mut newest = patch64_release("0.1b6", "Release-2.0", "2026-12-20T00:00:00Z");
    newest.needs_newer_launcher = true;
    let wanted = "Update the launcher to install the 64-bit patch 0.1b6.";
    let both = Patch64Catalog::new(vec![
        newest.clone(),
        patch64_release("0.1b5h2", "Release-2.0", "2026-11-29T06:35:59Z"),
    ]);
    let chosen = release_2_0(Patch64Choice::newest());
    let lookup = Patch64Lookup::Ready(&both);
    assert_eq!(
        setup
            .core
            .patch64_offer(&chosen, lookup)
            .release()
            .map(|release| release.label.as_str()),
        Some("0.1b5h2")
    );
    let releases = ["Release-2.0".to_owned()];
    for in_game in [None, Some("0.1b5h2")] {
        assert_eq!(
            setup
                .core
                .patch64_release_news(&chosen, None, in_game, &releases, lookup)
                .as_deref(),
            Some(wanted)
        );
    }
    assert_eq!(
        setup
            .core
            .patch64_release_news(&chosen, None, Some("0.1b6"), &releases, lookup),
        None
    );
    let named = release_2_0(Patch64Choice::SixtyFourBit {
        release: "0.1b6".to_owned(),
    });
    let only = Patch64Catalog::new(vec![newest]);
    for (configuration, catalog) in [(&named, &both), (&chosen, &only)] {
        assert_eq!(
            setup
                .core
                .patch64_offer(configuration, Patch64Lookup::Ready(catalog)),
            Patch64Offer::NotOffered(wanted.to_owned())
        );
    }
}
