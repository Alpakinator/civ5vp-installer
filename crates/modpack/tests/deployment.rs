//! Exercise the real database assembler through the Core, with fixture sources and a
//! marker compiler. In particular, a distributed Modpack must carry the text that the
//! creator would otherwise see only through their Documents/Text folder (#13364).

#[path = "../../core/tests/support/mod.rs"]
mod support;

use civ5vp_core::{
    BuildConfiguration, Core, DllSource, Eui, Flavor, FortyThreeCivs, InstallConfiguration,
    InstallMode, InstallationSource, LuaJitEngine, MenuTheme, ProgressReporter,
};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;
use support::{FixtureSourceProvider, GameFixture, MarkerToolchainRunner};

fn miniature_repo() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/miniature-repo")
}

#[test]
fn a_distributed_modpack_carries_vpui_text_from_the_selected_source() {
    for flavor in [
        Flavor::VoxPopuli { eui: Eui::Enabled },
        Flavor::VoxPopuli { eui: Eui::Disabled },
        Flavor::CommunityPatch,
    ] {
        let game = GameFixture::new();
        for file in [
            "DLC/Expansion2/UI/InGame/InGame.lua",
            "DLC/Expansion2/UI/InGame/CityView/CityView.lua",
            "DLC/Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua",
        ] {
            game.plant(file, "-- fixture base UI");
        }
        let base = game.work_dir().join("modpack-base");
        std::fs::create_dir_all(&base).unwrap();
        Connection::open(base.join("Civ5DebugDatabase.db"))
            .unwrap()
            .execute_batch("CREATE TABLE Defines (Name text, Value integer);")
            .unwrap();
        Connection::open(base.join("Localization-Merged.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);
                 INSERT INTO Language_en_US VALUES ('TXT_KEY_BASE', 'Base text');
                 INSERT INTO Language_en_US VALUES ('TXT_KEY_VPUI_TITLE_TIP', 'Old tip title');",
            )
            .unwrap();
        // A stale local Text file must not supply the text for the selected Version.
        game.plant("Text/VPUI_tips_en_us.xml", "stale local text");
        let core = Core::new(
            Box::new(FixtureSourceProvider::new(miniature_repo())),
            Box::new(MarkerToolchainRunner),
            Box::new(SqliteModpackAssembler::new()),
            game.work_dir(),
        );
        let configuration = InstallConfiguration {
            source: InstallationSource::LocalRepo {
                path: miniature_repo(),
            },
            flavor: flavor.clone(),
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: BuildConfiguration::Release,
            install_mode: InstallMode::Modpack,
            extra_mods: Vec::new(),
            luajit: LuaJitEngine::Stock,
            menu_theme: MenuTheme::Stock,
            dll_source: DllSource::ShippedWhenCurrent,
            patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
        };
        let plan = core.plan(&configuration, &game.folders()).unwrap();
        core.execute(&plan, &ProgressReporter::silent()).unwrap();
        let dump_path = "DLC/VP_MODPACK/Override/CIV5Units_Mongol.xml";
        let first_dump = game.read(dump_path);
        assert!(first_dump.contains("<Text>\n\t\t\t\tBase text\n\t\t\t</Text>"));
        if matches!(flavor, Flavor::VoxPopuli { .. }) {
            for (tag, text) in [
                ("TXT_KEY_VPUI_TITLE_TIP", "Tip"),
                ("TXT_KEY_VPUI_TIP_26", "A fixture loading tip."),
                ("TXT_KEY_EUI_PROMOTION_FLAGS_DISPLAY", "Promotion Flags"),
            ] {
                assert!(
                    first_dump.contains(&format!(
                        "<Replace Tag=\"{tag}\">\n\t\t\t<Text>\n\t\t\t\t{text}\n\t\t\t</Text>"
                    )),
                    "{flavor:?}: missing {tag} in the distributed Modpack"
                );
            }
            assert!(!first_dump.contains("Old tip title"));
            assert!(!first_dump.contains("stale local text"));
        } else {
            assert!(!first_dump.contains("TXT_KEY_EUI_PROMOTION_FLAGS_DISPLAY"));
            assert!(!first_dump.contains("TXT_KEY_VPUI_TIP_26"));
        }
        // Recipients need only the DLC text dump, and rebuilding from an older saved base
        // must keep producing it even without any local Text file or game cache.
        std::fs::remove_dir_all(game.folders().text).unwrap();
        std::fs::create_dir_all(game.folders().text).unwrap();
        core.execute(&plan, &ProgressReporter::silent()).unwrap();
        assert_eq!(game.read(dump_path), first_dump);
    }
}

/// A Modpack of the player's own mods alone, through the real merge: the mod's change lands
/// on the bare game's data, with no Community Patch or Vox Populi anywhere in it - and with
/// no Installation Source and no compiler to reach for, since both here fail on contact.
#[test]
fn a_modpack_of_only_own_mods_merges_them_into_the_bare_game() {
    let game = GameFixture::new();
    for file in [
        "DLC/Expansion2/UI/InGame/InGame.lua",
        "DLC/Expansion2/UI/InGame/CityView/CityView.lua",
        "DLC/Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua",
    ] {
        game.plant(file, "-- fixture base UI");
    }
    let base = game.work_dir().join("modpack-base");
    std::fs::create_dir_all(&base).unwrap();
    Connection::open(base.join("Civ5DebugDatabase.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE Defines (Name text, Value integer);
             INSERT INTO Defines VALUES ('BASE_DEFINE', 1);",
        )
        .unwrap();
    Connection::open(base.join("Localization-Merged.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);
             INSERT INTO Language_en_US VALUES ('TXT_KEY_BASE', 'Base text');",
        )
        .unwrap();
    game.plant(
        "MODS/Even More Bonuses/Even More Bonuses.modinfo",
        "<Mod id=\"11111111-2222-3333-4444-555555555555\" version=\"3\">\n\
         <Actions><OnModActivated>\n\
         <UpdateDatabase>Data/MoreBonuses.sql</UpdateDatabase>\n\
         </OnModActivated></Actions>\n\
         </Mod>",
    );
    game.plant(
        "MODS/Even More Bonuses/Data/MoreBonuses.sql",
        "UPDATE Defines SET Value = 2 WHERE Name = 'BASE_DEFINE';",
    );
    let core = Core::new(
        Box::new(support::FailingSourceProvider),
        Box::new(support::FailingToolchainRunner),
        Box::new(SqliteModpackAssembler::new()),
        game.work_dir(),
    );
    let configuration = InstallConfiguration {
        source: InstallationSource::unchosen(),
        flavor: Flavor::OwnModsOnly,
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Modpack,
        extra_mods: vec!["Even More Bonuses".to_owned()],
        luajit: LuaJitEngine::Stock,
        menu_theme: MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    };

    let plan = core.plan(&configuration, &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent()).unwrap();

    let gameplay = game.read("DLC/VP_MODPACK/Override/CIV5Units.xml");
    assert!(
        gameplay.contains("<Name>BASE_DEFINE</Name>\n\t\t\t<Value>2</Value>"),
        "the mod's change, applied to the bare game: {gameplay}"
    );
    assert!(!gameplay.contains("CustomModOptions"), "no Community Patch");
    let text = game.read("DLC/VP_MODPACK/Override/CIV5Units_Mongol.xml");
    assert!(text.contains("Base text"));
    assert!(!text.contains("TXT_KEY_VPUI"), "no Vox Populi text");
}

/// A machine with the game's base files and data, the modpack's starting point.
fn a_machine() -> GameFixture {
    let game = GameFixture::new();
    for file in [
        "DLC/Expansion2/UI/InGame/InGame.lua",
        "DLC/Expansion2/UI/InGame/CityView/CityView.lua",
        "DLC/Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua",
    ] {
        game.plant(file, "-- fixture base UI");
    }
    let base = game.work_dir().join("modpack-base");
    std::fs::create_dir_all(&base).unwrap();
    Connection::open(base.join("Civ5DebugDatabase.db"))
        .unwrap()
        .execute_batch("CREATE TABLE Defines (Name text, Value integer);")
        .unwrap();
    Connection::open(base.join("Localization-Merged.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE Language_en_US (Tag text PRIMARY KEY, Text text);
             INSERT INTO Language_en_US VALUES ('TXT_KEY_BASE', 'Base text');",
        )
        .unwrap();
    game
}

/// The player's own mod, as `version`.
fn plant_own_mod(game: &GameFixture, version: u32) {
    let folder = "MODS/Own Mod (v 2)";
    game.plant(
        &format!("{folder}/Own Mod (v 2).modinfo"),
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"0a1b2c3d-0000-4000-8000-000000000001\" \
         version=\"2\">\n<Properties><Name>Own Mod</Name></Properties>\n<Files>\n\
         <File md5=\"\" import=\"0\">SQL/Own.sql</File>\n</Files>\n<Actions><OnModActivated>\n\
         <UpdateDatabase>SQL/Own.sql</UpdateDatabase>\n</OnModActivated></Actions>\n</Mod>\n",
    );
    game.plant(
        &format!("{folder}/SQL/Own.sql"),
        &format!("INSERT INTO Defines (Name, Value) VALUES ('OWN_MOD', {version});"),
    );
}

fn core_on(game: &GameFixture) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::at_a_release_commit(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(SqliteModpackAssembler::new()),
        game.work_dir(),
    )
}

/// Vox Populi from a release, with the player's own mod baked in.
fn shared_choices() -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::UpstreamCache {
            version: civ5vp_core::Version::Release("Release-2.0".to_owned()),
        },
        flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
        forty_three_civs: FortyThreeCivs::Disabled,
        build_configuration: BuildConfiguration::Release,
        install_mode: InstallMode::Modpack,
        extra_mods: vec!["Own Mod (v 2)".to_owned()],
        luajit: LuaJitEngine::Stock,
        menu_theme: MenuTheme::Stock,
        dll_source: DllSource::ShippedWhenCurrent,
        patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
    }
}

fn build(core: &Core, game: &GameFixture, configuration: &InstallConfiguration) {
    let plan = core.plan(configuration, &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent()).unwrap();
}

/// The same choices on two machines build the same pack, byte for byte: what the modpack code
/// a multiplayer game compares stands on (ADR-0038). Two games apart, at different paths, each
/// with its own copy of the mod.
#[test]
fn the_same_choices_build_the_same_pack_on_two_machines() {
    let code_of_a_build = || {
        let game = a_machine();
        plant_own_mod(&game, 2);
        build(&core_on(&game), &game, &shared_choices());
        civ5vp_core::modpack_code(&game.folders()).unwrap()
    };
    let first = code_of_a_build();
    let second = code_of_a_build();
    assert!(first.files.iter().any(|(path, _)| path.contains("Own Mod")), "{:?}", first.files);
    assert_eq!(
        civ5vp_core::differing_files(&first, &second),
        Vec::<String>::new(),
        "files that differ between two builds of the same pack"
    );
    assert_eq!(first.code, second.code);
}

/// A 32-bit and a 64-bit player desync (owner, 2026-12-07), so their codes differ: the 64-bit
/// patch sits in the pack's Community Patch, its switch too, and the code says which DLL runs
/// the game - also in the shared file, for the friend's page to say in words. A patch that
/// failed at a start and switched itself off runs the 32-bit DLL, and says so.
#[test]
fn a_pack_run_in_64_bit_has_another_code_and_says_so() {
    let game = a_machine();
    plant_own_mod(&game, 2);
    let core = core_on(&game);
    build(&core, &game, &shared_choices());
    let thirty_two = civ5vp_core::modpack_code(&game.folders()).unwrap();
    assert_eq!(thirty_two.sixty_four, Some(false));

    // The patch, as its layer lies beside the DLL: the proxy's settings and the kept DLL.
    let home = "DLC/VP_MODPACK/Mods/(1) Community Patch";
    game.plant(&format!("{home}/{}", civ5vp_core::PROXY_INI_FILE_NAME), "mode=on\n");
    game.plant(&format!("{home}/{}", civ5vp_core::KEPT_DLL_FILE_NAME), "the 32-bit DLL");
    let sixty_four = civ5vp_core::modpack_code(&game.folders()).unwrap();
    assert_eq!(sixty_four.sixty_four, Some(true));
    assert_ne!(sixty_four.code, thirty_two.code);

    let recipe = core
        .share_modpack(&game.folders())
        .unwrap()
        .into_iter()
        .find_map(|part| match part {
            civ5vp_core::ReportPart::Text { name, text } if name == civ5vp_core::SHARED_RECIPE => {
                Some(text)
            }
            _ => None,
        })
        .unwrap();
    assert!(recipe.contains("\nbits = 64\n"), "{recipe}");

    game.plant(
        &format!("{home}/{}", civ5vp_core::PROXY_INI_FILE_NAME),
        "mode=on\nfailed=1\n",
    );
    let failed = civ5vp_core::modpack_code(&game.folders()).unwrap();
    assert_eq!(failed.sixty_four, Some(false));
    assert_ne!(failed.code, sixty_four.code);
}

/// Multiplayer is played with LuaJIT (owner, 2026-12-12): the original engine and LuaJIT make
/// different maps from the same settings, so players on different engines desync. A recipe is
/// not shared from a game without it; a shared one names the LuaJIT by its build; and a friend
/// who opens one is set to LuaJIT, whatever the choices in the recipe say - one from an older
/// launcher can say off - and expects the sender's build.
#[test]
fn multiplayer_is_played_with_luajit() {
    let game = a_machine();
    plant_own_mod(&game, 2);
    let core = core_on(&game);
    build(&core, &game, &shared_choices());

    game.plant("lua51_Win32.dll", "the original Lua 5.1");
    let code = civ5vp_core::modpack_code(&game.folders()).unwrap();
    assert_eq!(code.lua, Some(civ5vp_core::GameLua::Stock));
    let Err(refused) = core.share_modpack(&game.folders()) else {
        panic!("a recipe was shared from a game without LuaJIT");
    };
    assert_eq!(refused, civ5vp_core::MULTIPLAYER_NEEDS_LUAJIT);

    game.plant("lua51_Win32.dll", "a LuaJIT build, exporting luaJIT_version");
    let Some(civ5vp_core::GameLua::LuaJit { build: tag }) =
        civ5vp_core::modpack_code(&game.folders()).unwrap().lua
    else {
        panic!("LuaJIT not recognised in the game");
    };
    assert_eq!(tag.len(), 8);
    let unpacked = tempfile::tempdir().unwrap();
    for part in core.share_modpack(&game.folders()).unwrap() {
        let to = unpacked.path().join(part.name());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        match part {
            civ5vp_core::ReportPart::Text { text, .. } => std::fs::write(&to, text).unwrap(),
            civ5vp_core::ReportPart::File { path, .. } => {
                std::fs::copy(&path, &to).unwrap();
            }
            civ5vp_core::ReportPart::Cut { .. } => panic!("a shared modpack cuts no file"),
        }
    }
    let recipe = std::fs::read_to_string(unpacked.path().join(civ5vp_core::SHARED_RECIPE)).unwrap();
    assert!(recipe.contains(&format!("\nlua = luajit {tag}\n")), "{recipe}");
    assert!(recipe.contains("\nluajit = off\n"), "the sender's choice stays in the recipe");

    let friend = a_machine();
    let opened = core_on(&friend).take_shared_modpack(unpacked.path(), &friend.folders()).unwrap();
    assert_eq!(opened.configuration.luajit, LuaJitEngine::LuaJit);
    assert_eq!(opened.expected.lua, Some(civ5vp_core::GameLua::LuaJit { build: tag }));
}

/// A modpack shared from one machine and opened on another: the friend's MODS folder gets the
/// mod, the choices are the sharer's, and the pack built from them has the sharer's code. A mod
/// of the same name but other contents already there is refused, not overwritten.
#[test]
fn a_shared_modpack_builds_the_same_pack_on_a_friends_machine() {
    let sharer = a_machine();
    plant_own_mod(&sharer, 2);
    let core = core_on(&sharer);
    build(&core, &sharer, &shared_choices());
    let code = civ5vp_core::modpack_code(&sharer.folders()).unwrap();

    // The file, as the shell would unpack it.
    let unpacked = tempfile::tempdir().unwrap();
    for part in core.share_modpack(&sharer.folders()).unwrap() {
        let to = unpacked.path().join(part.name());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        match part {
            civ5vp_core::ReportPart::Text { text, .. } => std::fs::write(&to, text).unwrap(),
            civ5vp_core::ReportPart::File { path, .. } => {
                std::fs::copy(&path, &to).unwrap();
            }
            civ5vp_core::ReportPart::Cut { .. } => panic!("a shared modpack cuts no file"),
        }
    }

    // A friend with another "Own Mod (v 2)" - edited - is told, and nothing is written.
    let edited = a_machine();
    plant_own_mod(&edited, 3);
    let refused = core_on(&edited)
        .take_shared_modpack(unpacked.path(), &edited.folders())
        .unwrap_err();
    assert!(refused.contains("another version of \"Own Mod (v 2)\""), "{refused}");
    assert!(edited.read("MODS/Own Mod (v 2)/SQL/Own.sql").contains(", 3)"));

    let friend = a_machine();
    let friends_core = core_on(&friend);
    let taken = friends_core
        .take_shared_modpack(unpacked.path(), &friend.folders())
        .unwrap();
    assert_eq!(taken.mods_added, ["Own Mod (v 2)"]);
    // The choices of the sender, but LuaJIT, which multiplayer is played with.
    assert_eq!(
        taken.configuration,
        InstallConfiguration {
            luajit: LuaJitEngine::LuaJit,
            ..shared_choices()
        }
    );
    assert_eq!(taken.expected.code, code.code);
    assert_eq!(taken.expected.sixty_four, Some(false), "the shared file says 32-bit");
    build(&friends_core, &friend, &taken.configuration);
    let friends = civ5vp_core::modpack_code(&friend.folders()).unwrap();
    assert_eq!(civ5vp_core::differing_files(&taken.expected, &friends), Vec::<String>::new());
    assert_eq!(friends.code, code.code);

    // Opened again: the mod is there, the same - nothing to add, nothing refused.
    let again = friends_core
        .take_shared_modpack(unpacked.path(), &friend.folders())
        .unwrap();
    assert!(again.mods_added.is_empty());

    // Unpacked and packed again by hand, in a folder of its own: the same modpack.
    let repacked = tempfile::tempdir().unwrap();
    let inner = repacked.path().join("Vox Populi modpack");
    std::fs::rename(unpacked.path(), &inner).unwrap();
    let third = a_machine();
    let taken = core_on(&third)
        .take_shared_modpack(repacked.path(), &third.folders())
        .unwrap();
    assert_eq!(taken.expected.code, code.code);
    assert_eq!(taken.expected.sixty_four, Some(false), "the shared file says 32-bit");

    // Anything else - a modpack made by hand, without the recipe - is refused, saying what
    // to ask for instead.
    let by_hand = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(by_hand.path().join("VP_MODPACK/Mods")).unwrap();
    let refused = core_on(&third)
        .take_shared_modpack(by_hand.path(), &third.folders())
        .unwrap_err();
    assert!(refused.contains("'Share this modpack's recipe'"), "{refused}");
}
