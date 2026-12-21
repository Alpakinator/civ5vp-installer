//! What is installed, held against what is chosen: the page's one button - Install, Update,
//! Apply changes or Play - asks the Core this.

mod support;

use civ5vp_core::{
    BuildConfiguration, Core, DeploymentState, DllSource, Flavor, FortyThreeCivs,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, ProgressReporter,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

fn community_patch() -> InstallConfiguration {
    InstallConfiguration {
        source: InstallationSource::LocalRepo {
            path: miniature_repo(),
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
    }
}

fn core_over(game: &GameFixture) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

fn install(core: &Core, game: &GameFixture, configuration: &InstallConfiguration) {
    let plan = core.plan(configuration, &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent()).unwrap();
}

#[test]
fn nothing_installed_then_installed_then_uninstalled() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let chosen = community_patch();
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::NotInstalled
    );

    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );

    core.uninstall(&game.folders(), &ProgressReporter::silent())
        .unwrap();
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::NotInstalled
    );
}

/// Another choice is "apply changes"; another source is another Version; the player's own
/// mods, ticked at Play in a Mods Deployment, change nothing installed.
#[test]
fn what_differs_is_named() {
    let game = GameFixture::new();
    let core = core_over(&game);
    install(&core, &game, &community_patch());

    let mut more_civs = community_patch();
    more_civs.forty_three_civs = FortyThreeCivs::Enabled;
    assert_eq!(
        core.deployment_state(&more_civs, &game.folders()),
        DeploymentState::OtherChoices
    );

    let mut elsewhere = community_patch();
    elsewhere.source = InstallationSource::LocalRepo {
        path: game.work_dir().join("another-checkout"),
    };
    assert_eq!(
        core.deployment_state(&elsewhere, &game.folders()),
        DeploymentState::OtherVersion {
            installed: "Local".to_owned()
        }
    );

    let mut with_own_mods = community_patch();
    with_own_mods.extra_mods = vec!["My Mod".to_owned()];
    assert_eq!(
        core.deployment_state(&with_own_mods, &game.folders()),
        DeploymentState::Current
    );
}

/// Mods removed by hand are not installed, whatever the record says.
#[test]
fn removed_by_hand_is_not_installed() {
    let game = GameFixture::new();
    let core = core_over(&game);
    install(&core, &game, &community_patch());
    std::fs::remove_dir_all(game.game_root().join("MODS/(1) Community Patch")).unwrap();

    assert_eq!(
        core.deployment_state(&community_patch(), &game.folders()),
        DeploymentState::NotInstalled
    );
}

/// An install that stops partway through writing the game leaves it neither as it was nor as
/// chosen: the page must not go on saying Play over it, whatever was installed before.
#[cfg(unix)]
#[test]
fn an_install_that_fails_partway_is_not_current() {
    use std::os::unix::fs::PermissionsExt as _;
    let game = GameFixture::new();
    let core = core_over(&game);
    let chosen = community_patch();
    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );

    // A folder the Sync cannot empty: the stand-in for a file the game or an antivirus holds.
    let held = std::fs::read_dir(game.folders().mods.join("(1) Community Patch"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("the Community Patch has a folder in it");
    let mode = |bits| std::fs::set_permissions(&held, std::fs::Permissions::from_mode(bits));
    mode(0o555).unwrap();
    let plan = core.plan(&chosen, &game.folders()).unwrap();
    let outcome = core.execute(&plan, &ProgressReporter::silent());
    mode(0o755).unwrap();
    assert!(outcome.is_err(), "the Sync could not empty the held folder");

    assert_ne!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current,
        "a half-written game is not offered for Play"
    );
    // The next install finishes the job.
    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap().path();
        let target = to.join(entry.file_name().unwrap());
        if entry.is_dir() {
            copy_tree(&entry, &target);
        } else {
            std::fs::copy(&entry, &target).unwrap();
        }
    }
}

/// A checkout edited after it was installed is not what is installed (owner, 2026-12-06: "if
/// i change the checkout just after installing it, will the text still wrongly say i
/// installed this checkout?"): a file of a mod folder changed, or one deleted, says so until
/// the next install - and a file the install never reads changes nothing.
#[test]
fn a_checkout_changed_after_its_install_is_said() {
    let game = GameFixture::new();
    let checkout = game.work_dir().join("checkout");
    copy_tree(&miniature_repo(), &checkout);
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(checkout.clone())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    let mut chosen = community_patch();
    chosen.source = InstallationSource::LocalRepo {
        path: checkout.clone(),
    };
    let state = || core.deployment_state(&chosen, &game.folders());
    install(&core, &game, &chosen);
    assert_eq!(state(), DeploymentState::Current);

    std::fs::write(checkout.join("README.md"), "notes").unwrap();
    assert_eq!(state(), DeploymentState::Current, "the install never reads the README");

    let mod_file = std::fs::read_dir(checkout.join("(1) Community Patch"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_file())
        .expect("the Community Patch has a file in it");
    std::fs::write(&mod_file, "edited").unwrap();
    assert_eq!(state(), DeploymentState::CheckoutChanged);

    install(&core, &game, &chosen);
    assert_eq!(state(), DeploymentState::Current, "installed again, it is current");

    std::fs::remove_file(&mod_file).unwrap();
    assert_eq!(state(), DeploymentState::CheckoutChanged, "a deletion is a change too");
}

/// A runner with LuaJIT ready-made, as a launcher the release workflow built: an install puts
/// exactly `engine` in the game.
struct ReadyMadeLuaJit {
    engine: Vec<u8>,
}

impl civ5vp_core::ToolchainRunner for ReadyMadeLuaJit {
    fn build_dll(
        &self,
        request: &civ5vp_core::BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), civ5vp_core::BoundaryError> {
        MarkerToolchainRunner.build_dll(request, progress)
    }

    fn build_luajit(
        &self,
        request: &civ5vp_core::LuaJitBuildRequest,
        _progress: &ProgressReporter,
    ) -> Result<(), civ5vp_core::BoundaryError> {
        if let Some(parent) = request.output_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&request.output_path, &self.engine).unwrap();
        Ok(())
    }

    fn toolchain_identity(&self) -> String {
        MarkerToolchainRunner.toolchain_identity()
    }

    fn dll_flag_override(&self) -> Option<String> {
        None
    }

    fn luajit_ready_made(&self) -> bool {
        true
    }

    fn ready_made_luajit(&self) -> Option<&[u8]> {
        Some(&self.engine)
    }
}

/// A launcher with LuaJIT ready-made, `engine` its bytes, over `game`.
fn launcher_carrying(game: &GameFixture, engine: &[u8]) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(ReadyMadeLuaJit {
            engine: engine.to_vec(),
        }),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

/// A player who updates the launcher gets its LuaJIT: the engine an older launcher put in the
/// game is offered for an update until an install puts this one's there (owner, 2026-12-11:
/// 2.1.2's engine is several times faster at Lua that builds tables).
#[test]
fn a_luajit_an_older_launcher_put_in_the_game_is_offered_for_an_update() {
    let game = GameFixture::new();
    let mut chosen = community_patch();
    chosen.luajit = LuaJitEngine::LuaJit;
    let older = launcher_carrying(&game, b"MZ luaJIT_version, the engine of 2.1.1");
    install(&older, &game, &chosen);
    assert_eq!(
        older.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current,
        "the engine a launcher put in is its own"
    );

    let newer = launcher_carrying(&game, b"MZ luaJIT_version, the engine of 2.1.2");
    assert_eq!(
        newer.deployment_state(&chosen, &game.folders()),
        DeploymentState::NewerLuaJit
    );
    let mut stock = chosen.clone();
    stock.luajit = LuaJitEngine::Stock;
    assert_eq!(
        newer.deployment_state(&stock, &game.folders()),
        DeploymentState::OtherChoices,
        "LuaJIT unticked is a change of choice, not a newer engine"
    );

    install(&newer, &game, &chosen);
    assert_eq!(
        newer.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );
}

/// Only a LuaJIT is replaced by a newer one: the game's own engine back in its place (Steam's
/// file check puts it back) is not an older LuaJIT. And a launcher with no engine ready-made
/// cannot know what its install would put there, so it offers nothing.
#[test]
fn only_a_luajit_from_another_launcher_is_offered_for_an_update() {
    let game = GameFixture::new();
    let mut chosen = community_patch();
    chosen.luajit = LuaJitEngine::LuaJit;
    let older = launcher_carrying(&game, b"MZ luaJIT_version, the engine of 2.1.1");
    install(&older, &game, &chosen);

    assert_eq!(
        core_over(&game).deployment_state(&chosen, &game.folders()),
        DeploymentState::Current,
        "a launcher that builds its engine has nothing to compare with"
    );

    let engine = game.folders().game_root.join("lua51_Win32.dll");
    std::fs::write(&engine, b"MZ the game's own Lua 5.1").unwrap();
    let newer = launcher_carrying(&game, b"MZ luaJIT_version, the engine of 2.1.2");
    assert_eq!(
        newer.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );
}

/// A LuaJIT engine as a linker writes one: a PE header, its link time `time`, and `code`.
fn linked_engine(time: u32, code: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x200];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x88..0x8c].copy_from_slice(&time.to_le_bytes());
    // The checksum over the file, which changes with the time.
    bytes[0xd8..0xdc].copy_from_slice(&time.wrapping_mul(7).to_le_bytes());
    bytes.extend_from_slice(b"luaJIT_version ");
    bytes.extend_from_slice(code);
    bytes
}

/// Every release links the engine again from the same source, which changes only the time
/// and checksum in its header: that is the engine already in the game, not a newer one.
#[test]
fn the_same_engine_linked_again_is_not_offered_as_newer() {
    let game = GameFixture::new();
    let mut chosen = community_patch();
    chosen.luajit = LuaJitEngine::LuaJit;
    let older = launcher_carrying(&game, &linked_engine(1_700_000_000, b"the engine of 2.1.2"));
    install(&older, &game, &chosen);

    let relinked = launcher_carrying(&game, &linked_engine(1_800_000_000, b"the engine of 2.1.2"));
    assert_eq!(
        relinked.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );
    let rebuilt = launcher_carrying(&game, &linked_engine(1_800_000_000, b"the engine of 2.1.3"));
    assert_eq!(
        rebuilt.deployment_state(&chosen, &game.folders()),
        DeploymentState::NewerLuaJit
    );
}

/// A modpack an older launcher built is offered a rebuild once this one builds packs otherwise
/// (owner, 2026-12-21): its record has no `pack-rules` line, or an older one. A rebuild makes
/// it current; through the Mods menu nothing is built, so nothing is offered.
#[test]
fn a_modpack_an_older_launcher_built_is_offered_a_rebuild() {
    let game = GameFixture::new();
    // What a pack build reads of the game: the UI entry files it hooks, and a clean cache.
    for (file, text) in [
        ("DLC/Expansion2/UI/InGame/InGame.lua", "-- base InGame.lua\n"),
        ("DLC/Expansion2/UI/InGame/CityView/CityView.lua", "-- base CityView.lua\n"),
        (
            "DLC/Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua",
            "-- base LeaderHeadRoot.lua\n",
        ),
        ("cache/Civ5DebugDatabase.db", "pristine base"),
        ("cache/Localization-Merged.db", "pristine text"),
    ] {
        game.plant(file, text);
    }
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::new().0),
        game.work_dir(),
    );
    let mut chosen = community_patch();
    chosen.install_mode = InstallMode::Modpack;
    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current,
        "a pack this launcher built"
    );

    let record = game.work_dir().join("deployed.txt");
    let built_by = std::fs::read_to_string(&record).unwrap();
    assert!(built_by.contains("pack-rules = "), "{built_by}");
    let older: String = built_by
        .lines()
        .filter(|line| !line.starts_with("pack-rules = "))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&record, &older).unwrap();
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::OlderModpack,
        "a pack built before the rules were numbered"
    );
    std::fs::write(&record, format!("{older}pack-rules = 0\n")).unwrap();
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::OlderModpack,
        "a pack built by older rules"
    );
    let mut other = chosen.clone();
    other.forty_three_civs = FortyThreeCivs::Enabled;
    assert_eq!(
        core.deployment_state(&other, &game.folders()),
        DeploymentState::OtherChoices,
        "another choice rebuilds it anyway, and is said as the change it is"
    );

    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );

    let mods = community_patch();
    install(&core, &game, &mods);
    let record_text = std::fs::read_to_string(&record).unwrap();
    assert!(!record_text.contains("pack-rules"), "{record_text}");
    assert_eq!(
        core.deployment_state(&mods, &game.folders()),
        DeploymentState::Current,
        "through the Mods menu nothing is built"
    );
}

/// A mod of the player baked into the pack and changed in MODS since - an update dropped over
/// it under the same version, with the times the files had in its archive - is named, and
/// the pack rebuilt from it is current (azum4roll, 2026-12-21). A mod not in the pack changes
/// nothing; through the Mods menu the game reads the files as they are.
#[test]
fn a_mod_changed_since_the_modpack_was_built_is_named() {
    let game = GameFixture::new();
    for (file, text) in [
        ("DLC/Expansion2/UI/InGame/InGame.lua", "-- base InGame.lua\n"),
        ("DLC/Expansion2/UI/InGame/CityView/CityView.lua", "-- base CityView.lua\n"),
        (
            "DLC/Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua",
            "-- base LeaderHeadRoot.lua\n",
        ),
        ("cache/Civ5DebugDatabase.db", "pristine base"),
        ("cache/Localization-Merged.db", "pristine text"),
        (
            "MODS/Mixed Tweaks/Mixed Tweaks.modinfo",
            "<Mod id=\"aaaaaaaa-0000-0000-0000-00000000000a\" version=\"5\"/>",
        ),
        ("MODS/Mixed Tweaks/Tweaks.sql", "UPDATE Defines SET Value = 1;"),
        (
            "MODS/Not Packed/Not Packed.modinfo",
            "<Mod id=\"aaaaaaaa-0000-0000-0000-00000000000b\" version=\"1\"/>",
        ),
    ] {
        game.plant(file, text);
    }
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::new().0),
        game.work_dir(),
    );
    let mut chosen = community_patch();
    chosen.install_mode = InstallMode::Modpack;
    chosen.extra_mods = vec!["Mixed Tweaks".to_owned()];
    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current
    );

    game.plant("MODS/Not Packed/More.lua", "-- not in the pack");
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current,
        "a mod the pack does not hold"
    );

    // The update: the same version, the same size, and a time older than the build, as an
    // archive unpacked over the folder leaves it.
    let sql = game.game_root().join("MODS/Mixed Tweaks/Tweaks.sql");
    std::fs::write(&sql, "UPDATE Defines SET Value = 2;").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&sql)
        .unwrap()
        .set_modified(
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
        )
        .unwrap();
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::ModsChanged {
            mods: vec!["Mixed Tweaks".to_owned()]
        }
    );

    install(&core, &game, &chosen);
    assert_eq!(
        core.deployment_state(&chosen, &game.folders()),
        DeploymentState::Current,
        "rebuilt from it"
    );
}
