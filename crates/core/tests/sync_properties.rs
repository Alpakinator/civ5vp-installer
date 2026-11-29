//! Sync's two promises, checked over random games rather than hand-picked ones.
//!
//! - **Bounded:** a Deployment or an Uninstall changes nothing outside the installer's own
//!   paths: the Claimed Folders under every name they ever had, the Claimed Files, the Replaced
//!   Files, and the contents of `cache`. Every other file in the game is the player's, and
//!   comes out byte for byte as it went in.
//! - **Idempotent:** running the same Deployment again changes nothing.
//!
//! Each case builds a game holding the player's own files, named to look like the installer's
//! (a `(1) Community Patch` nested inside another mod, a `VPUI_tips_en_us.xml` one folder
//! down, `VP_MODPACK_old`), plus stale junk inside the Claimed Folders. It then runs a random
//! earlier Deployment, the Deployment under test twice, and an Uninstall, checking after each.
//! Uninstall must give back the game as the player had it. A Deployment that fails must leave
//! the game untouched (spec: failure aborts before the game is touched).
//!
//! Unlike `GameFixture`'s other users, the game here is laid out as a real one is: the
//! Documents side (MODS, Text, cache, Maps, ModUserData) apart from the installation (the
//! engine, `Assets/DLC`). The Modpack reads GameData from everything under `Assets`, and with
//! the two sides collapsed into one folder it would read the Text Folder too, which no real
//! game puts there.
//!
//! The installer's paths come from the Core's own `ClaimedFolder`, `ClaimedFile` and
//! `ReplacedFile`; that those name what `CONTEXT.md` names is `crates/standards`' rule 6 check.
//!
//! `PROPTEST_CASES=1000 cargo test -p civ5vp-core --test sync_properties` runs a longer search.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    BuildConfiguration, ClaimedFile, ClaimedFolder, Core, DllSource, Eui, Flavor, FortyThreeCivs,
    GameFolders, InstallConfiguration, InstallMode, InstallationSource, LuaJitEngine, MenuTheme,
    OpeningMovie, ProgressReporter, ReplacedFile,
};
use proptest::prelude::*;
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

/// Every file in the game, by `/`-separated path from its root, with its bytes.
type Snapshot = BTreeMap<String, Vec<u8>>;

/// The paths that differ between two snapshots, each marked: `+` appeared, `-` went, `~` changed.
fn differences(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let went = before
        .keys()
        .filter(|path| !after.contains_key(*path))
        .map(|path| format!("- {path}"));
    let came_or_changed = after
        .iter()
        .filter_map(|(path, bytes)| match before.get(path) {
            None => Some(format!("+ {path}")),
            Some(old) if old != bytes => Some(format!("~ {path}")),
            Some(_) => None,
        });
    went.chain(came_or_changed).collect()
}

/// A game with its two sides apart, as on a player's machine.
struct Game {
    fixture: GameFixture,
}

impl Game {
    const DOCUMENTS: &str = "Documents";
    const INSTALLATION: &str = "Installation";

    fn new() -> Self {
        let game = Self {
            fixture: GameFixture::new(),
        };
        for folder in ["MODS", "Text", "cache", "ModUserData"] {
            fs::create_dir_all(game.root().join(Self::DOCUMENTS).join(folder)).unwrap();
        }
        fs::create_dir_all(game.folders().dlc).unwrap();
        game
    }

    fn root(&self) -> PathBuf {
        self.fixture.game_root()
    }

    fn folders(&self) -> GameFolders {
        let documents = self.root().join(Self::DOCUMENTS);
        let installation = self.root().join(Self::INSTALLATION);
        GameFolders {
            mods: documents.join("MODS"),
            dlc: installation.join("Assets/DLC"),
            text: documents.join("Text"),
            game_root: installation,
        }
    }

    fn cache(&self) -> PathBuf {
        self.root().join(Self::DOCUMENTS).join("cache")
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(self.root())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/")
    }

    fn plant(&self, path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn snapshot(&self) -> Snapshot {
        self.fixture
            .files()
            .into_iter()
            .map(|path| {
                let bytes = fs::read(self.root().join(&path)).unwrap();
                (path, bytes)
            })
            .collect()
    }

    fn core(&self) -> Core {
        Core::new(
            Box::new(FixtureSourceProvider::new(miniature_repo())),
            Box::new(MarkerToolchainRunner),
            Box::new(FixtureModpackAssembler::ignored()),
            self.fixture.work_dir(),
        )
    }
}

/// The paths the installer may write, move or delete, relative to the game's root. Compared
/// ignoring case: on Windows `(1) community patch` is the Claimed Folder.
struct InstallersPaths {
    /// A Claimed Folder under any of its names, as `…/name/`.
    folders: Vec<String>,
    /// The game's `cache`, which every Deployment empties.
    cache: String,
    /// The Claimed Files and the Replaced Files.
    files: Vec<String>,
}

impl InstallersPaths {
    fn of(game: &Game) -> Self {
        let folders = game.folders();
        let claimed = ClaimedFolder::ALL.iter().flat_map(|folder| {
            let root = folder.path_in(&folders).parent().unwrap().to_path_buf();
            folder
                .folder_names()
                .iter()
                .map(move |name| root.join(name))
        });
        Self {
            folders: claimed
                .map(|path| format!("{}/", game.relative(&path)).to_lowercase())
                .collect(),
            cache: format!("{}/", game.relative(&game.cache())).to_lowercase(),
            files: ClaimedFile::ALL
                .iter()
                .map(|file| file.path_in(&folders))
                .chain(REPLACED.iter().map(|file| file.path_in(&folders)))
                .map(|path| game.relative(&path).to_lowercase())
                .collect(),
        }
    }

    fn holds(&self, path: &str) -> bool {
        let path = path.to_lowercase();
        self.files.contains(&path)
            || path.starts_with(&self.cache)
            || self.folders.iter().any(|folder| path.starts_with(folder))
    }

    fn in_cache(&self, path: &str) -> bool {
        path.to_lowercase().starts_with(&self.cache)
    }
}

const REPLACED: [ReplacedFile; 3] = [
    ReplacedFile::LuaEngine,
    ReplacedFile::MenuTheme,
    ReplacedFile::OpeningMovie,
];

// ── The random game ─────────────────────────────────────────────────────────────────────────

/// Where a player's file starts, relative to the game's root.
const PLACES: &[&str] = &[
    "Documents",
    "Documents/MODS",
    "Documents/Text",
    "Documents/Maps",
    "Documents/ModUserData",
    "Installation",
    "Installation/Assets/DLC",
    "Installation/Assets/DLC/Expansion2",
];

/// Folder names. The installer's own names are here on purpose: one level down, inside
/// another folder, they belong to the player. At the top of their folder `InstallersPaths`
/// filters them out.
const FOLDERS: &[&str] = &[
    "My Mod",
    "(1) Community Patch",
    "(1) Community Patch (old)",
    "(2) Vox Populi",
    "(2) Vox Populi v4",
    "Community Patch",
    "VPUI",
    "VPUI-backup",
    "UI_bc1",
    "VP_MODPACK",
    "VP_MODPACK_old",
    "(3a) VP - EUI Compatibility Files",
    "LUA",
    "EN_US",
    "cache",
];

/// File names, all with an extension so none can collide with a folder name above. The
/// installer's own file names, again, belong to the player anywhere but their one place.
const FILES: &[&str] = &[
    "readme.txt",
    "Mod.modinfo",
    "VPUI_tips_en_us.xml",
    "VP_MODPACK_MapScripts.xml",
    "lua51_Win32.dll",
    "CvGameCore_Expansion2.dll",
    "OpeningMenu_Exp2.wav",
    "Civ5XP2_Opening_Movie_en_US.wmv",
    "CityView.lua",
    "Civ5DebugDatabase.db",
];

fn player_file() -> impl Strategy<Value = (String, Vec<u8>)> {
    (
        prop::sample::select(PLACES),
        prop::collection::vec(prop::sample::select(FOLDERS), 0..3),
        prop::sample::select(FILES),
        prop::collection::vec(any::<u8>(), 0..16),
    )
        .prop_map(|(place, folders, file, bytes)| {
            let path = std::iter::once(place)
                .chain(folders)
                .chain(std::iter::once(file))
                .collect::<Vec<_>>()
                .join("/");
            (path, bytes)
        })
}

/// A file left inside a Claimed Folder by some earlier install: the installer's to remove.
fn stale_file() -> impl Strategy<Value = (usize, &'static str)> {
    (0..ClaimedFolder::ALL.len(), prop::sample::select(FILES))
}

fn configuration() -> impl Strategy<Value = InstallConfiguration> {
    (
        prop::sample::select(vec![
            Flavor::CommunityPatch,
            Flavor::VoxPopuli { eui: Eui::Disabled },
            Flavor::VoxPopuli { eui: Eui::Enabled },
        ]),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(flavor, civs, modpack, luajit, silent, intro)| InstallConfiguration {
                source: InstallationSource::LocalRepo {
                    path: miniature_repo(),
                },
                flavor,
                forty_three_civs: if civs {
                    FortyThreeCivs::Enabled
                } else {
                    FortyThreeCivs::Disabled
                },
                build_configuration: BuildConfiguration::Release,
                install_mode: if modpack {
                    InstallMode::Modpack
                } else {
                    InstallMode::Mods
                },
                extra_mods: Vec::new(),
                luajit: if luajit {
                    LuaJitEngine::LuaJit
                } else {
                    LuaJitEngine::Stock
                },
                menu_theme: if silent {
                    MenuTheme::Silent
                } else {
                    MenuTheme::Stock
                },
                opening_movie: if intro {
                    OpeningMovie::VoxPopuli
                } else {
                    OpeningMovie::Stock
                },
                dll_source: DllSource::ShippedWhenCurrent,
                patch64: civ5vp_core::Patch64Choice::ThirtyTwoBit,
            },
        )
}

/// What a real game has before any of the player's files: the three files the installer may
/// replace, and the base UI and GameData a Modpack is built from.
fn plant_the_game(game: &Game) {
    let folders = game.folders();
    let mut theme = b"RIFF____WAVEfmt ".to_vec();
    theme.resize(44, 0);
    theme.extend_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    game.plant(
        &ReplacedFile::LuaEngine.path_in(&folders),
        b"stock Lua 5.1.4",
    );
    game.plant(&ReplacedFile::MenuTheme.path_in(&folders), &theme);
    game.plant(
        &ReplacedFile::OpeningMovie.path_in(&folders),
        b"Brave New World's own opening movie",
    );
    let expansion = folders.dlc.join("Expansion2");
    for (path, text) in [
        ("UI/InGame/InGame.lua", "-- base InGame.lua\n"),
        ("UI/InGame/CityView/CityView.lua", "-- base CityView.lua\n"),
        (
            "UI/InGame/LeaderHead/LeaderHeadRoot.lua",
            "-- base LeaderHeadRoot.lua\n",
        ),
        (
            "Gameplay/CIV5Fixture.xml",
            "<?xml version=\"1.0\"?>\n<GameData>\n</GameData>\n",
        ),
    ] {
        game.plant(&expansion.join(path), text.as_bytes());
    }
}

/// What starting the game without a Modpack leaves in `cache`: a pristine database, which a
/// Modpack Deployment needs until it has taken its snapshot. With a pack deployed the game
/// would write a modded one, which a Modpack never needs, since the snapshot exists by then.
fn launch_the_game(game: &Game) {
    let cache = game.cache();
    let empty = fs::read_dir(&cache).unwrap().next().is_none();
    let pack = ClaimedFolder::Modpack.path_in(&game.folders()).exists();
    if empty && !pack {
        game.plant(&cache.join("Civ5DebugDatabase.db"), b"pristine base");
        game.plant(&cache.join("Localization-Merged.db"), b"pristine text");
    }
}

// ── The properties ──────────────────────────────────────────────────────────────────────────

/// Every file outside the installer's paths is as it was, and every file that appeared or
/// changed is inside them.
fn bounded(
    before: &Snapshot,
    after: &Snapshot,
    paths: &InstallersPaths,
    step: &str,
) -> Result<(), TestCaseError> {
    for (path, bytes) in before {
        if !paths.holds(path) {
            prop_assert!(
                after.get(path) == Some(bytes),
                "{}: the player's {} was changed or removed",
                step,
                path
            );
        }
    }
    for (path, bytes) in after {
        if before.get(path) != Some(bytes) {
            prop_assert!(
                paths.holds(path),
                "{}: wrote {}, which is not the installer's",
                step,
                path
            );
        }
    }
    Ok(())
}

/// One Deployment, checked: bounded and with `cache` emptied when it succeeds, the game
/// untouched when it fails. Returns whether it succeeded.
fn deploy(
    game: &Game,
    configuration: &InstallConfiguration,
    paths: &InstallersPaths,
    step: &str,
) -> Result<bool, TestCaseError> {
    let core = game.core();
    let Ok(plan) = core.plan(configuration, &game.folders()) else {
        return Ok(false);
    };
    let before = game.snapshot();
    let result = core.execute(&plan, &ProgressReporter::silent());
    let after = game.snapshot();
    if result.is_err() {
        let changed = differences(&before, &after);
        prop_assert!(
            changed.is_empty(),
            "{}: failed, but changed the game: {:#?}",
            step,
            changed
        );
        return Ok(false);
    }
    bounded(&before, &after, paths, step)?;
    prop_assert!(
        after.keys().all(|path| !paths.in_cache(path)),
        "{}: left files in cache",
        step
    );
    Ok(true)
}

fn sync_is_bounded_and_idempotent(
    players_files: &[(String, Vec<u8>)],
    stale: &[(usize, &str)],
    earlier: Option<&InstallConfiguration>,
    now: &InstallConfiguration,
) -> Result<(), TestCaseError> {
    let game = Game::new();
    let folders = game.folders();
    let paths = InstallersPaths::of(&game);

    plant_the_game(&game);
    for (path, bytes) in players_files {
        if !paths.holds(path) {
            game.plant(&game.root().join(path), bytes);
        }
    }
    let the_players_game = game.snapshot();
    for (folder, file) in stale {
        let path = ClaimedFolder::ALL[*folder].path_in(&folders).join(file);
        game.plant(&path, b"left by an earlier install");
    }

    if let Some(earlier) = earlier {
        launch_the_game(&game);
        deploy(&game, earlier, &paths, "the earlier Deployment")?;
    }

    launch_the_game(&game);
    if deploy(&game, now, &paths, "the Deployment")? {
        let once = game.snapshot();
        prop_assert!(deploy(&game, now, &paths, "the same Deployment again")?);
        let changed = differences(&once, &game.snapshot());
        prop_assert!(changed.is_empty(), "the second run changed {:#?}", changed);
    }

    let before = game.snapshot();
    game.core()
        .uninstall(&folders, &ProgressReporter::silent())
        .map_err(|error| TestCaseError::fail(error.user_message()))?;
    let after = game.snapshot();
    bounded(&before, &after, &paths, "Uninstall")?;
    let without_cache = |snapshot: &Snapshot| -> Snapshot {
        snapshot
            .iter()
            .filter(|(path, _)| !paths.in_cache(path))
            .map(|(path, bytes)| (path.clone(), bytes.clone()))
            .collect()
    };
    let changed = differences(&without_cache(&the_players_game), &without_cache(&after));
    prop_assert!(
        changed.is_empty(),
        "Uninstall did not give back the game as the player had it: {:#?}",
        changed
    );
    Ok(())
}

proptest! {
    // Each case is up to five installs and an Uninstall from the miniature repository; 64
    // keeps the fast suite fast. PROPTEST_CASES overrides it.
    #![proptest_config(ProptestConfig::with_cases(
        std::env::var("PROPTEST_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(64)
    ))]

    #[test]
    fn sync_touches_only_the_installers_paths_and_running_it_again_changes_nothing(
        players_files in prop::collection::vec(player_file(), 0..24),
        stale in prop::collection::vec(stale_file(), 0..6),
        earlier in prop::option::of(configuration()),
        now in configuration(),
    ) {
        sync_is_bounded_and_idempotent(&players_files, &stale, earlier.as_ref(), &now)?;
    }
}
