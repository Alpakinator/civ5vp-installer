//! Core-seam tests: run an Install Configuration, assert the resulting file tree.

mod support;

use std::path::{Path, PathBuf};

use civ5vp_core::{
    BuildConfiguration, ClaimedFolder, Core, DllSource, Eui, Flavor, FortyThreeCivs, GameFolders,
    InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, ProgressReporter, Stage,
};
use support::{
    DLL_MARKER, FailingSourceProvider, FailingToolchainRunner, FixtureModpackAssembler,
    FixtureSourceProvider, GameFixture, MarkerToolchainRunner, miniature_repo,
};

fn community_patch_only() -> InstallConfiguration {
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
        opening_movie: civ5vp_core::OpeningMovie::Stock,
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

/// The tracer bullet: one configuration, all the way through, reported back to the caller.
///
/// The resulting file tree is asserted in `matrix.rs`, which does it for all six legal
/// configurations. What is checked here is the part the shell renders - what the Core says it
/// did - and that the deployed DLL is the built one rather than the repository's stale copy
/// (ADR-0001).
#[test]
fn a_deployment_reports_what_it_did() {
    let game = GameFixture::new();
    let core = core_over(&game);

    let plan = core
        .plan(&community_patch_only(), &game.folders())
        .expect("Community Patch only is a legal configuration");
    let outcome = core
        .execute(&plan, &ProgressReporter::silent())
        .expect("the install should succeed");

    assert_eq!(outcome.deployed, vec![ClaimedFolder::CommunityPatch]);
    assert_eq!(outcome.removed, Vec::new());
    assert_eq!(
        outcome.built_dll,
        Some(
            game.game_root()
                .join("MODS/(1) Community Patch/CvGameCore_Expansion2.dll")
        ),
    );
    assert_eq!(
        game.read("MODS/(1) Community Patch/CvGameCore_Expansion2.dll"),
        DLL_MARKER,
    );
}

/// Progress reaches the caller, in order, and the last word is about the game.
#[test]
fn progress_events_reach_the_caller() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let (sender, receiver) = std::sync::mpsc::channel();

    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::to_channel(sender))
        .unwrap();

    let stages: Vec<Stage> = receiver.iter().map(|event| event.stage).collect();
    assert!(!stages.is_empty(), "expected progress events");
    assert_eq!(stages.first(), Some(&Stage::Fetch));
    assert_eq!(stages.last(), Some(&Stage::Sync));
    assert!(
        stages
            .windows(2)
            .all(|pair| stage_order(pair[0]) <= stage_order(pair[1])),
        "stages should never go backwards: {stages:?}",
    );
}

fn stage_order(stage: Stage) -> u8 {
    match stage {
        Stage::Fetch => 0,
        Stage::Build => 1,
        Stage::Modpack => 2,
        Stage::Check => 3,
        Stage::Sync => 4,
    }
}

/// Running the same configuration again converges on the same tree, and anything that crept
/// into a Claimed Folder in between is gone.
#[test]
fn a_second_run_converges_on_the_same_tree() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();

    core.execute(&plan, &ProgressReporter::silent()).unwrap();
    let after_first = game.files();

    game.plant(
        "MODS/(1) Community Patch/LeftoverFromAnOlderVersion.sql",
        "stale",
    );
    core.execute(&plan, &ProgressReporter::silent()).unwrap();

    assert_eq!(game.files(), after_first);
}

/// Only the Claimed Folders are ever touched.
#[test]
fn content_outside_the_claimed_folders_survives() {
    let game = GameFixture::new();
    let core = core_over(&game);
    game.plant("MODS/Some Other Mod/SomeOtherMod.modinfo", "not ours");
    game.plant("DLC/Expansion2/Expansion2.Civ5Pkg", "the game's own DLC");

    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent()).unwrap();

    assert_eq!(
        game.read("MODS/Some Other Mod/SomeOtherMod.modinfo"),
        "not ours"
    );
    assert_eq!(
        game.read("DLC/Expansion2/Expansion2.Civ5Pkg"),
        "the game's own DLC"
    );
}

/// The stale-cache corruption the community fixes by hand. The game's `cache`
/// folder is emptied after Deployment, and `ModUserData` - its sibling - is left alone.
#[test]
fn the_game_cache_is_cleared_and_mod_user_data_is_preserved() {
    let game = GameFixture::new();
    let core = core_over(&game);
    game.plant(
        "cache/Civ5DebugDatabase.db",
        "stale cache from the last install",
    );
    game.plant("cache/Localization-Merged.db", "also stale");
    game.plant(
        "ModUserData/(1) Community Patch.db",
        "my saved mod settings",
    );

    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent()).unwrap();

    assert!(
        !game.game_root().join("cache/Civ5DebugDatabase.db").exists(),
        "the cache should have been cleared",
    );
    assert!(
        !game
            .game_root()
            .join("cache/Localization-Merged.db")
            .exists(),
        "the cache should have been cleared",
    );
    assert!(
        game.game_root().join("cache").is_dir(),
        "the cache folder itself should survive - the game expects to find it",
    );
    assert_eq!(
        game.read("ModUserData/(1) Community Patch.db"),
        "my saved mod settings",
        "ModUserData is never touched",
    );
}

/// Uninstall returns an unmodded game.
#[test]
fn uninstall_removes_every_claimed_folder_and_leaves_everything_else() {
    let game = GameFixture::new();
    let core = core_over(&game);
    game.plant("MODS/Some Other Mod/SomeOtherMod.modinfo", "not ours");
    game.plant("DLC/Expansion2/Expansion2.Civ5Pkg", "the game's own DLC");
    game.plant(
        "ModUserData/(1) Community Patch.db",
        "my saved mod settings",
    );
    let unmodded = game.files();

    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
    core.execute(&plan, &ProgressReporter::silent()).unwrap();
    game.plant("cache/Civ5DebugDatabase.db", "written by the game since");
    assert_ne!(
        game.files(),
        unmodded,
        "the install should have changed something"
    );

    let outcome = core
        .uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("uninstall should succeed");

    assert_eq!(
        game.files(),
        unmodded,
        "the game should be back to unmodded"
    );
    assert_eq!(outcome.removed, vec![ClaimedFolder::CommunityPatch]);
}

/// Uninstalling a game that was never modded is a no-op rather than an error, so the button
/// is safe to press twice.
#[test]
fn uninstall_is_idempotent() {
    let game = GameFixture::new();
    let core = core_over(&game);
    game.plant("MODS/Some Other Mod/SomeOtherMod.modinfo", "not ours");
    let before = game.files();

    for _ in 0..2 {
        let outcome = core
            .uninstall(&game.folders(), &ProgressReporter::silent())
            .expect("uninstalling an unmodded game should succeed");
        assert_eq!(outcome.removed, Vec::new());
        assert_eq!(game.files(), before);
    }
}

/// Uninstall deletes things, so it runs the same folder checks a Deployment does - otherwise
/// a relative MODS folder would aim `remove_dir_all` at the working directory.
#[test]
fn uninstall_refuses_game_folders_it_cannot_trust() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let folders = GameFolders {
        mods: PathBuf::from("MODS"),
        ..game.folders()
    };

    let error = core
        .uninstall(&folders, &ProgressReporter::silent())
        .expect_err("a relative MODS folder should be refused");

    assert!(
        error.user_message().contains("full path"),
        "expected a plain-language message, got: {}",
        error.user_message(),
    );
    assert!(!Path::new("MODS").exists());
}

/// The `cache` folder Sync clears is the MODS and Text Folders' sibling. If those two do not
/// agree on where the game is, there is no single right answer - so the configuration is
/// refused rather than a `cache` somewhere being emptied on a guess.
#[test]
fn game_folders_that_disagree_about_where_the_game_is_are_refused() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let elsewhere = game.game_root().join("somewhere-else");
    std::fs::create_dir_all(elsewhere.join("Text")).unwrap();

    let folders = GameFolders {
        text: elsewhere.join("Text"),
        ..game.folders()
    };
    let error = core
        .plan(&community_patch_only(), &folders)
        .expect_err("MODS and Text in different places should be refused");

    assert!(
        error
            .user_message()
            .contains("same \"Sid Meier's Civilization 5\" folder"),
        "expected a plain-language message, got: {}",
        error.user_message(),
    );
}

/// A failed fetch aborts before the game is touched.
#[test]
fn a_failed_fetch_leaves_the_game_untouched() {
    let game = GameFixture::new();
    game.plant(
        "MODS/(1) Community Patch/(1) Community Patch.modinfo",
        "the install I am playing",
    );
    let before = game.files();

    let core = Core::new(
        Box::new(FailingSourceProvider),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
    let error = core
        .execute(&plan, &ProgressReporter::silent())
        .expect_err("the fetch should fail");

    assert_eq!(game.files(), before);
    assert!(
        error.user_message().contains("internet connection"),
        "expected a plain-language message, got: {}",
        error.user_message(),
    );
}

/// A cancelled install leaves the game untouched and is not reported as a failure - with
/// everything prepared without a fault, and with a fetch that failed because it was cut short.
#[test]
fn a_cancelled_install_leaves_the_game_untouched() {
    use civ5vp_core::{CancelToken, InstallError};
    for failing_fetch in [false, true] {
        let game = GameFixture::new();
        game.plant(
            "MODS/(1) Community Patch/(1) Community Patch.modinfo",
            "the install I am playing",
        );
        let before = game.files();
        let source: Box<dyn civ5vp_core::SourceProvider> = if failing_fetch {
            Box::new(FailingSourceProvider)
        } else {
            Box::new(FixtureSourceProvider::new(miniature_repo()))
        };
        let core = Core::new(
            source,
            Box::new(MarkerToolchainRunner),
            Box::new(FixtureModpackAssembler::ignored()),
            game.work_dir(),
        );
        let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
        let token = CancelToken::new();
        assert!(token.cancel());
        let error = core
            .execute(&plan, &ProgressReporter::silent().cancellable(token.clone()))
            .expect_err("a cancelled install does not finish");

        assert!(matches!(error, InstallError::Cancelled), "{error:?}");
        assert_eq!(error.user_message(), "Cancelled. Your game is unchanged.");
        assert_eq!(game.files(), before, "failing fetch: {failing_fetch}");
        assert!(!token.is_committed());
    }
}

/// Once the install has written the game it can no longer be cancelled: the cancel is refused,
/// and the install is whole.
#[test]
fn an_install_that_reached_the_game_refuses_a_cancel() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
    let token = civ5vp_core::CancelToken::new();
    core.execute(&plan, &ProgressReporter::silent().cancellable(token.clone()))
        .expect("the install runs through");

    assert!(token.is_committed());
    assert!(!token.cancel(), "too late to cancel");
    assert!(
        game.files()
            .iter()
            .any(|file| file.contains("(1) Community Patch")),
        "{:?}",
        game.files()
    );
}

/// One stage later: a failed build must not touch the game either.
#[test]
fn a_failed_build_leaves_the_game_untouched() {
    let game = GameFixture::new();
    game.plant(
        "MODS/(1) Community Patch/(1) Community Patch.modinfo",
        "the install I am playing",
    );
    let before = game.files();

    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(FailingToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );
    let plan = core.plan(&community_patch_only(), &game.folders()).unwrap();
    let error = core
        .execute(&plan, &ProgressReporter::silent())
        .expect_err("the build should fail");

    assert_eq!(game.files(), before);
    // A build failure suggests picking a Release.
    assert!(
        error.user_message().contains("Release"),
        "expected the Release suggestion, got: {}",
        error.user_message(),
    );
}

/// Sync derives every path it writes from a game folder root, so a root that is not
/// a real absolute location would send its deletes at the working directory. Each such folder
/// is refused at plan time, before any fetching, building, or writing.
#[test]
fn game_folders_that_are_not_real_absolute_directories_are_refused() {
    let game = GameFixture::new();
    let core = core_over(&game);
    let good = game.folders();

    let cases = [
        (
            "relative",
            GameFolders {
                mods: PathBuf::from("MODS"),
                ..good.clone()
            },
            "full path",
        ),
        (
            "empty",
            GameFolders {
                dlc: PathBuf::new(),
                ..good.clone()
            },
            "Choose your DLC folder",
        ),
        (
            "missing",
            GameFolders {
                text: good.text.join("does-not-exist"),
                ..good.clone()
            },
            "There is no Text folder at",
        ),
    ];

    for (name, folders, expected) in cases {
        let error = core
            .plan(&community_patch_only(), &folders)
            .err()
            .unwrap_or_else(|| panic!("the {name} case should be refused"));
        assert!(
            error.user_message().contains(expected),
            "{name}: expected a message mentioning {expected:?}, got: {}",
            error.user_message(),
        );
    }

    assert_eq!(game.files(), Vec::<String>::new());
    assert!(
        !Path::new("MODS").exists(),
        "a relative MODS folder must never be created next to the test process",
    );
}

/// Vox Populi used to be refused at plan time - the walking skeleton could only deploy the
/// Community Patch. It plans now. What the whole matrix actually deploys is `matrix.rs`.
#[test]
fn vox_populi_is_a_legal_configuration() {
    let game = GameFixture::new();
    let core = core_over(&game);

    let configuration = InstallConfiguration {
        flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
        ..community_patch_only()
    };

    core.plan(&configuration, &game.folders())
        .expect("Vox Populi with EUI is a legal configuration");
}

// ── The Replaced File (ADR-0006) ─────────────────────────────────────────────

/// Brave New World's theme, as a real Game Installation has it. Fake music: bytes that are not
/// all zero, which is the whole difference between the game's file and the installer's.
fn with_a_stock_menu_theme(game: &GameFixture) -> PathBuf {
    let music = game
        .folders()
        .game_root
        .join("Assets/DLC/Expansion2/Sounds/Streamed/Music");
    std::fs::create_dir_all(&music).expect("the music folder");
    let theme = music.join("OpeningMenu_Exp2.wav");
    let mut wav = b"RIFF____WAVEfmt ".to_vec();
    wav.resize(44, 0);
    wav.extend_from_slice(&[0x11, 0x22, 0x33, 0x44]); // actual audio
    std::fs::write(&theme, &wav).expect("the stock theme");
    theme
}

fn with_a_silent_menu() -> InstallConfiguration {
    InstallConfiguration {
        menu_theme: civ5vp_core::MenuTheme::Silent,
        ..community_patch_only()
    }
}

/// The default leaves the theme alone, for the same reason the engine is left alone.
#[test]
fn the_menu_theme_is_untouched_when_silence_is_not_chosen() {
    let game = GameFixture::new();
    let theme = with_a_stock_menu_theme(&game);
    let before = std::fs::read(&theme).expect("the theme");
    let core = core_over(&game);

    let plan = core
        .plan(&community_patch_only(), &game.folders())
        .expect("a plan");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    assert_eq!(std::fs::read(&theme).expect("the theme"), before);
}

/// Opting in replaces the theme with silence, and Uninstall gives the original back byte for
/// byte - the same round trip the engine makes.
#[test]
fn silencing_the_menu_replaces_the_theme_and_uninstall_puts_it_back() {
    let game = GameFixture::new();
    let theme = with_a_stock_menu_theme(&game);
    let before = std::fs::read(&theme).expect("the theme");
    let core = core_over(&game);

    let plan = core
        .plan(&with_a_silent_menu(), &game.folders())
        .expect("a plan");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    let after = std::fs::read(&theme).expect("the theme");
    assert_ne!(after, before, "the theme was replaced");
    assert_eq!(&after[0..4], b"RIFF", "and the replacement is still a WAV");
    assert!(
        after[44..].iter().all(|byte| *byte == 0),
        "carrying only silence"
    );

    core.uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("an Uninstall");
    assert_eq!(
        std::fs::read(&theme).expect("the theme"),
        before,
        "Uninstall restores the game's own theme byte for byte"
    );
}

/// Clearing the box is the other half of the promise: it must put the theme back without
/// needing an Uninstall, exactly as clearing the LuaJIT box restores the engine.
#[test]
fn clearing_the_silence_box_puts_the_menu_theme_back() {
    let game = GameFixture::new();
    let theme = with_a_stock_menu_theme(&game);
    let before = std::fs::read(&theme).expect("the theme");
    let core = core_over(&game);

    let silenced = core
        .plan(&with_a_silent_menu(), &game.folders())
        .expect("a plan");
    core.execute(&silenced, &ProgressReporter::silent())
        .expect("silencing");
    assert_ne!(std::fs::read(&theme).expect("the theme"), before);

    let stock = core
        .plan(&community_patch_only(), &game.folders())
        .expect("a plan");
    core.execute(&stock, &ProgressReporter::silent())
        .expect("restoring");

    assert_eq!(
        std::fs::read(&theme).expect("the theme"),
        before,
        "clearing the box restores the theme"
    );
}

/// Brave New World's opening movie, as a real Game Installation has it. Fake video: any bytes
/// that are not the Vox Populi intro.
fn with_a_stock_opening_movie(game: &GameFixture) -> PathBuf {
    let expansion = game.folders().game_root.join("Assets/DLC/Expansion2");
    std::fs::create_dir_all(&expansion).expect("the Expansion2 folder");
    let movie = expansion.join("Civ5XP2_Opening_Movie_en_US.wmv");
    std::fs::write(&movie, b"Brave New World's own opening movie").expect("the stock movie");
    movie
}

/// The intro the installer downloads, read from the repository rather than from the Core: the
/// test is that the game ends up with this file, not with whatever the Core says it is.
/// The intro this platform's build writes: the WMV on Windows, the WebM Proton can play
/// everywhere else (ADR-0009).
fn the_vox_populi_intro() -> Vec<u8> {
    let encoding = if cfg!(windows) { "wmv" } else { "webm" };
    intro_asset(encoding)
}

/// The intro the other platform's build writes - on Linux, the WMV the 0.1.8 build wrote.
fn the_other_platforms_intro() -> Vec<u8> {
    let encoding = if cfg!(windows) { "webm" } else { "wmv" };
    intro_asset(encoding)
}

fn intro_asset(extension: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../assets/intro/Civ5XP2_Opening_Movie_en_US.{extension}"
    ));
    std::fs::read(path).expect("the intro in the repository")
}

fn with_the_vox_populi_intro() -> InstallConfiguration {
    InstallConfiguration {
        opening_movie: civ5vp_core::OpeningMovie::VoxPopuli,
        ..community_patch_only()
    }
}

/// The default leaves the movie alone, as it does the theme and the engine.
#[test]
fn the_opening_movie_is_untouched_when_the_intro_is_not_chosen() {
    let game = GameFixture::new();
    let movie = with_a_stock_opening_movie(&game);
    let before = std::fs::read(&movie).expect("the movie");
    let core = core_over(&game);

    let plan = core
        .plan(&community_patch_only(), &game.folders())
        .expect("a plan");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    assert_eq!(std::fs::read(&movie).expect("the movie"), before);
}

/// Opting in puts the Vox Populi intro where the game looks for its movie, and Uninstall gives
/// the original back byte for byte.
#[test]
fn the_vox_populi_intro_replaces_the_opening_movie_and_uninstall_puts_it_back() {
    let game = GameFixture::new();
    let movie = with_a_stock_opening_movie(&game);
    let before = std::fs::read(&movie).expect("the movie");
    let core = core_over(&game);

    let plan = core
        .plan(&with_the_vox_populi_intro(), &game.folders())
        .expect("a plan");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    assert!(
        std::fs::read(&movie).expect("the movie") == the_vox_populi_intro(),
        "the game's movie is now the Vox Populi intro"
    );

    core.uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("an Uninstall");
    assert_eq!(
        std::fs::read(&movie).expect("the movie"),
        before,
        "Uninstall restores the game's own movie byte for byte"
    );
}

/// A download the Core does not recognise as one of its intros stops the install before the
/// game is touched: written, it could never be told apart from the game's own movie again.
#[test]
fn an_intro_download_that_is_not_an_installer_intro_is_refused_before_the_game_is_touched() {
    let game = GameFixture::new();
    let movie = with_a_stock_opening_movie(&game);
    let files_before = game.files();
    let stranger = game.work_dir().join("downloaded-intro.wmv");
    std::fs::create_dir_all(game.work_dir()).expect("the work dir");
    std::fs::write(&stranger, b"a movie, but not the installer's").expect("the stranger");
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo()).with_intro(stranger)),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );

    let plan = core
        .plan(&with_the_vox_populi_intro(), &game.folders())
        .expect("a plan");
    let error = core
        .execute(&plan, &ProgressReporter::silent())
        .expect_err("the install stops");

    assert!(
        error.user_message().contains("intro"),
        "{}",
        error.user_message()
    );
    assert_eq!(game.files(), files_before, "nothing was deployed");
    assert_eq!(
        std::fs::read(&movie).expect("the movie"),
        b"Brave New World's own opening movie"
    );
}

/// Installing twice must not save the intro over the original, and clearing the box puts the
/// original back without an Uninstall.
#[test]
fn clearing_the_intro_box_puts_the_opening_movie_back_after_any_number_of_installs() {
    let game = GameFixture::new();
    let movie = with_a_stock_opening_movie(&game);
    let before = std::fs::read(&movie).expect("the movie");
    let core = core_over(&game);

    let intro = core
        .plan(&with_the_vox_populi_intro(), &game.folders())
        .expect("a plan");
    for _ in 0..2 {
        core.execute(&intro, &ProgressReporter::silent())
            .expect("installing the intro");
    }

    let stock = core
        .plan(&community_patch_only(), &game.folders())
        .expect("a plan");
    core.execute(&stock, &ProgressReporter::silent())
        .expect("restoring");

    assert_eq!(
        std::fs::read(&movie).expect("the movie"),
        before,
        "clearing the box restores the game's own movie"
    );
}

/// A player who cleared the App Data Store while the intro was in the game has no original
/// left. The intro must not be banked as one in its place, or once Steam has put the real movie
/// back, an Uninstall would "restore" the intro over it.
#[test]
fn the_vox_populi_intro_is_never_saved_as_the_original() {
    let game = GameFixture::new();
    let movie = with_a_stock_opening_movie(&game);
    let before = std::fs::read(&movie).expect("the movie");
    let core = core_over(&game);
    let plan = core
        .plan(&with_the_vox_populi_intro(), &game.folders())
        .expect("a plan");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    std::fs::remove_dir_all(game.work_dir()).expect("the player clears the App Data Store");
    let core = core_over(&game);
    let plan = core
        .plan(&with_the_vox_populi_intro(), &game.folders())
        .expect("a plan");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("installing again, with the intro already in the game");

    std::fs::write(&movie, &before).expect("Steam verifies the game's files");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("installing again, with the real movie back");
    core.uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("an Uninstall");

    assert_eq!(
        std::fs::read(&movie).expect("the movie"),
        before,
        "the game's own movie was banked once it was back, not the intro before it"
    );
}

/// A game still holding the intro an older or other-platform build wrote - the 0.1.8 Linux
/// build wrote the WMV - with no original saved. That intro is the installer's own, so it is
/// replaced and never banked as the game's movie.
#[test]
fn the_other_platforms_intro_is_never_saved_as_the_original() {
    let game = GameFixture::new();
    let movie = with_a_stock_opening_movie(&game);
    let before = std::fs::read(&movie).expect("the movie");
    std::fs::write(&movie, the_other_platforms_intro()).expect("an older build's intro");
    let core = core_over(&game);
    let plan = core
        .plan(&with_the_vox_populi_intro(), &game.folders())
        .expect("a plan");

    core.execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");
    assert!(
        std::fs::read(&movie).expect("the movie") == the_vox_populi_intro(),
        "this build's intro replaced the other one"
    );
    std::fs::write(&movie, &before).expect("Steam verifies the game's files");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("installing again, with the real movie back");
    core.uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("an Uninstall");

    assert_eq!(
        std::fs::read(&movie).expect("the movie"),
        before,
        "the game's own movie was banked, not the older intro"
    );
}

/// The stock engine, as a real Game Installation has it before anything is installed.
fn with_a_stock_engine(game: &GameFixture) -> PathBuf {
    let engine = game.folders().game_root.join("lua51_Win32.dll");
    std::fs::write(&engine, b"stock Lua 5.1.4").expect("the stock engine");
    engine
}

fn with_luajit() -> InstallConfiguration {
    InstallConfiguration {
        luajit: LuaJitEngine::LuaJit,
        menu_theme: civ5vp_core::MenuTheme::Stock,
        opening_movie: civ5vp_core::OpeningMovie::Stock,
        ..community_patch_only()
    }
}

/// The default must leave the engine alone. Replacing a file belonging to the game is only
/// ever something the player asked for.
#[test]
fn the_stock_engine_is_untouched_when_luajit_is_not_chosen() {
    let game = GameFixture::new();
    let engine = with_a_stock_engine(&game);
    let core = core_over(&game);

    let plan = core
        .plan(&community_patch_only(), &game.folders())
        .expect("a plan");
    let outcome = core
        .execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    assert_eq!(outcome.engine, civ5vp_core::EngineOutcome::Untouched);
    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        b"stock Lua 5.1.4"
    );
}

/// Opting in replaces the engine, and Uninstall gives the player their file back byte for
/// byte. That round trip is the whole promise of a Replaced File.
#[test]
fn luajit_replaces_the_engine_and_uninstall_puts_the_original_back() {
    let game = GameFixture::new();
    let engine = with_a_stock_engine(&game);
    let core = core_over(&game);

    let plan = core.plan(&with_luajit(), &game.folders()).expect("a plan");
    let outcome = core
        .execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    assert_eq!(outcome.engine, civ5vp_core::EngineOutcome::Replaced);
    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        support::LUAJIT_MARKER.as_bytes(),
        "the engine should now be the built one"
    );

    let uninstalled = core
        .uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("an Uninstall");

    assert_eq!(
        uninstalled.engine_restored,
        civ5vp_core::Restored::FromBackup
    );
    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        b"stock Lua 5.1.4",
        "Uninstall must restore the engine the game shipped with"
    );
}

/// Unticking the choice undoes it. A player who tries LuaJIT and does not like it gets their
/// engine back from the next Deployment, without having to uninstall everything else first.
#[test]
fn turning_luajit_off_puts_the_stock_engine_back() {
    let game = GameFixture::new();
    let engine = with_a_stock_engine(&game);
    let core = core_over(&game);

    let plan = core.plan(&with_luajit(), &game.folders()).expect("a plan");
    core.execute(&plan, &ProgressReporter::silent())
        .expect("the Deployment that opts in");
    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        support::LUAJIT_MARKER.as_bytes(),
        "the opt-in Deployment should have replaced the engine"
    );

    let plan = core
        .plan(&community_patch_only(), &game.folders())
        .expect("a plan");
    let outcome = core
        .execute(&plan, &ProgressReporter::silent())
        .expect("the Deployment that opts back out");

    assert_eq!(outcome.engine, civ5vp_core::EngineOutcome::Restored);
    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        b"stock Lua 5.1.4",
        "opting out must put the game's own engine back"
    );
}

/// Opting out when nothing was ever replaced must not write into the Game Installation at
/// all. The relaxation of the Claimed-Folders invariant is only justified while every write
/// outside it is one the player asked for.
#[test]
fn opting_out_without_a_backup_leaves_the_game_alone() {
    let game = GameFixture::new();
    let engine = with_a_stock_engine(&game);
    let core = core_over(&game);

    let plan = core
        .plan(&community_patch_only(), &game.folders())
        .expect("a plan");
    let outcome = core
        .execute(&plan, &ProgressReporter::silent())
        .expect("a Deployment");

    assert_eq!(outcome.engine, civ5vp_core::EngineOutcome::Untouched);
    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        b"stock Lua 5.1.4"
    );
}

/// The back-up-once rule, observed from outside: after two Deployments the saved copy is
/// still the *stock* engine, so Uninstall restores that rather than the installer's own.
#[test]
fn a_second_deployment_does_not_save_luajit_over_the_original() {
    let game = GameFixture::new();
    let engine = with_a_stock_engine(&game);
    let core = core_over(&game);

    for _ in 0..2 {
        let plan = core.plan(&with_luajit(), &game.folders()).expect("a plan");
        core.execute(&plan, &ProgressReporter::silent())
            .expect("a Deployment");
    }

    core.uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("an Uninstall");

    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        b"stock Lua 5.1.4",
        "the second Deployment must not have backed up its own engine"
    );
}

/// The game is not touched until everything that can fail has succeeded - and that now
/// includes the LuaJIT build, which happens after the DLL is already built.
#[test]
fn a_failing_luajit_build_leaves_the_game_untouched() {
    let game = GameFixture::new();
    let engine = with_a_stock_engine(&game);
    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(support::FailingLuaJitToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    );

    let plan = core.plan(&with_luajit(), &game.folders()).expect("a plan");
    let error = core
        .execute(&plan, &ProgressReporter::silent())
        .expect_err("the Deployment must fail");

    assert!(error.user_message().contains("LuaJIT"), "{error:?}");
    assert_eq!(
        std::fs::read(&engine).expect("the engine"),
        b"stock Lua 5.1.4",
        "a failed engine build must not have changed the game"
    );
    assert_eq!(
        game.files(),
        vec!["lua51_Win32.dll".to_owned()],
        "nothing at all should have been deployed"
    );
}

/// A player who cleared the App Data Store between installing and uninstalling has no saved
/// original. That is reported, not treated as a failure - everything else still comes out.
#[test]
fn uninstalling_without_a_backup_reports_it_rather_than_failing() {
    let game = GameFixture::new();
    let core = core_over(&game);

    let uninstalled = core
        .uninstall(&game.folders(), &ProgressReporter::silent())
        .expect("an Uninstall with nothing to restore still succeeds");

    assert_eq!(
        uninstalled.engine_restored,
        civ5vp_core::Restored::NothingToRestore
    );
}
