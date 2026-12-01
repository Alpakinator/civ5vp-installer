//! The mods the installer offers to download (ADR-0028): into the MODS folder, updated in
//! place with the version before kept, and taken back to it.
//!
//! The download is faked: [`ModsFrom`] hands out a copy of whatever folder the test last
//! made, as the real provider hands out what it unpacked. That the real links lead to these
//! mods has its own test in the sources crate.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use civ5vp_core::{
    BoundaryError, CatalogueMod, CatalogueOutcome, CatalogueStanding, Core, InstallError,
    InstallationSource, LaunchList, MaterializedSource, ProgressReporter, SaveVerdict,
    SourceProvider, UnofficialVersion, VersionCatalog,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

/// A source provider whose catalogue downloads are copies of `offered`.
struct ModsFrom {
    rest: FixtureSourceProvider,
    offered: Arc<Mutex<PathBuf>>,
    scratch: PathBuf,
    /// Whether the place the mods are kept gives a mark with them.
    marks: Arc<std::sync::atomic::AtomicBool>,
}

impl SourceProvider for ModsFrom {
    fn materialize(
        &self,
        source: &InstallationSource,
        progress: &ProgressReporter,
    ) -> Result<MaterializedSource, BoundaryError> {
        self.rest.materialize(source, progress)
    }

    fn available_versions(
        &self,
        progress: &ProgressReporter,
    ) -> Result<VersionCatalog, BoundaryError> {
        self.rest.available_versions(progress)
    }

    fn unofficial_versions(
        &self,
        releases: &[String],
        progress: &ProgressReporter,
    ) -> Result<Vec<UnofficialVersion>, BoundaryError> {
        self.rest.unofficial_versions(releases, progress)
    }

    fn materialize_luajit(&self, progress: &ProgressReporter) -> Result<PathBuf, BoundaryError> {
        self.rest.materialize_luajit(progress)
    }

    fn fetch_vox_populi_intro(
        &self,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, BoundaryError> {
        self.rest.fetch_vox_populi_intro(progress)
    }

    fn fetch_catalogue_mod(
        &self,
        listed: &CatalogueMod,
        _progress: &ProgressReporter,
    ) -> Result<civ5vp_core::FetchedMod, BoundaryError> {
        let from = self.offered.lock().unwrap().clone();
        let to = self.scratch.join(&listed.key).join("unpacked");
        let _ = fs::remove_dir_all(&to);
        copy_tree(&from, &to);
        Ok(civ5vp_core::FetchedMod {
            root: to,
            mark: self.catalogue_mod_mark(listed),
        })
    }

    /// The folder the author has now stands for its mark, unless the place gives none.
    fn catalogue_mod_mark(&self, _listed: &CatalogueMod) -> Option<String> {
        if self.marks.load(std::sync::atomic::Ordering::SeqCst) {
            Some(self.offered.lock().unwrap().display().to_string())
        } else {
            None
        }
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Whichever mod the catalogue lists first. These tests are about any mod of the catalogue,
/// and none of them about what that mod is: the list changes, and they must not with it.
fn listed() -> CatalogueMod {
    civ5vp_core::catalogue().remove(0)
}

/// The ID of a mod that is not on the catalogue.
const ANOTHER_MOD: &str = "ffffffff-0000-0000-0000-00000000000f";

struct Bench {
    game: GameFixture,
    core: Core,
    offered: Arc<Mutex<PathBuf>>,
    marks: Arc<std::sync::atomic::AtomicBool>,
}

impl Bench {
    fn new() -> Self {
        let game = GameFixture::new();
        let offered = Arc::new(Mutex::new(PathBuf::new()));
        let marks = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let core = Core::new(
            Box::new(ModsFrom {
                rest: FixtureSourceProvider::new(miniature_repo()),
                offered: Arc::clone(&offered),
                scratch: game.work_dir().join("mods-cache"),
                marks: Arc::clone(&marks),
            }),
            Box::new(MarkerToolchainRunner),
            Box::new(FixtureModpackAssembler::ignored()),
            game.work_dir(),
        );
        Self {
            game,
            core,
            offered,
            marks,
        }
    }

    /// What the author has now: a mod `id` at `version`, with `contents` in its one data file.
    fn author_has(&self, id: &str, name: &str, version: u32, affects_saves: bool, contents: &str) {
        let folder = self.game.work_dir().join("the-authors").join(format!("{version}-{contents}"));
        fs::create_dir_all(folder.join("SQL")).unwrap();
        fs::write(
            folder.join(format!("{name}.modinfo")),
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"{id}\" version=\"{version}\">\n  \
                 <Properties>\n    <Name>{name}</Name>\n    \
                 <AffectsSavedGames>{}</AffectsSavedGames>\n  </Properties>\n</Mod>\n",
                u8::from(affects_saves)
            ),
        )
        .unwrap();
        fs::write(folder.join("SQL/Data.sql"), contents).unwrap();
        *self.offered.lock().unwrap() = folder;
    }

    fn download(&self, key: &str) -> Result<CatalogueOutcome, InstallError> {
        self.core
            .download_catalogue_mod(key, &self.game.folders(), &ProgressReporter::silent())
    }

    fn standing(&self, key: &str) -> CatalogueStanding {
        let folders = self.game.folders();
        self.core
            .catalogue_mods(&folders, &LaunchList::of(&folders))
            .into_iter()
            .find(|entry| entry.listed.key == key)
            .unwrap()
            .standing
    }

    fn mods(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.game.game_root().join("MODS"))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn a_mod_is_downloaded_updated_with_the_old_one_kept_and_taken_back() {
    let bench = Bench::new();
    assert_eq!(bench.standing(&listed().key), CatalogueStanding::NotDownloaded);

    bench.author_has(&listed().id, "More Wonders", 24, true, "wonders of 24");
    assert_eq!(
        bench.download(&listed().key).unwrap(),
        CatalogueOutcome::Downloaded {
            name: "More Wonders".to_owned(),
            version: 24
        }
    );
    assert_eq!(bench.mods(), ["More Wonders (v 24)"]);
    assert_eq!(
        bench.standing(&listed().key),
        CatalogueStanding::Downloaded {
            version: 24,
            previous: None
        }
    );

    // Asked again with nothing new at its author's: nothing changes.
    assert_eq!(
        bench.download(&listed().key).unwrap(),
        CatalogueOutcome::AlreadyNewest {
            name: "More Wonders".to_owned(),
            version: 24
        }
    );
    assert_eq!(bench.mods(), ["More Wonders (v 24)"]);

    // A new version of a mod that affects saved games: said to break them, the old one kept.
    bench.author_has(&listed().id, "More Wonders", 25, true, "wonders of 25");
    assert_eq!(
        bench.download(&listed().key).unwrap(),
        CatalogueOutcome::Updated {
            name: "More Wonders".to_owned(),
            from: 24,
            to: 25,
            saves: SaveVerdict::Breaks
        }
    );
    assert_eq!(bench.mods(), ["More Wonders (v 25)"], "never both: the game would list two");
    assert_eq!(bench.game.read("MODS/More Wonders (v 25)/SQL/Data.sql"), "wonders of 25");
    assert_eq!(
        bench.standing(&listed().key),
        CatalogueStanding::Downloaded {
            version: 25,
            previous: Some(24)
        }
    );

    // Back to the one before, and forward again the same way.
    assert_eq!(
        bench.core.revert_catalogue_mod(&listed().key, &bench.game.folders()).unwrap(),
        (24, 25)
    );
    assert_eq!(bench.mods(), ["More Wonders (v 24)"]);
    assert_eq!(bench.game.read("MODS/More Wonders (v 24)/SQL/Data.sql"), "wonders of 24");
    assert_eq!(
        bench.standing(&listed().key),
        CatalogueStanding::Downloaded {
            version: 24,
            previous: Some(25)
        }
    );
    assert_eq!(
        bench.core.revert_catalogue_mod(&listed().key, &bench.game.folders()).unwrap(),
        (25, 24)
    );
    assert_eq!(bench.mods(), ["More Wonders (v 25)"]);
}

/// What an update means for saves is read from the mod: one that does not affect saved games
/// never breaks them, and files changed under an unchanged version number may.
#[test]
fn what_an_update_means_for_saves_is_read_from_the_mod() {
    let bench = Bench::new();
    bench.author_has(&listed().id, "Unit Scaling", 12, false, "scales of 12");
    bench.download(&listed().key).unwrap();
    bench.author_has(&listed().id, "Unit Scaling", 13, false, "scales of 13");
    assert!(matches!(
        bench.download(&listed().key).unwrap(),
        CatalogueOutcome::Updated {
            from: 12,
            to: 13,
            saves: SaveVerdict::Unaffected,
            ..
        }
    ));

    let bench = Bench::new();
    bench.author_has(&listed().id, "More Wonders", 24, true, "as first put up");
    bench.download(&listed().key).unwrap();
    bench.author_has(&listed().id, "More Wonders", 24, true, "changed without a new number");
    assert!(matches!(
        bench.download(&listed().key).unwrap(),
        CatalogueOutcome::Updated {
            from: 24,
            to: 24,
            saves: SaveVerdict::MayBreak,
            ..
        }
    ));
    // The same folder name both times: the old one is kept all the same.
    assert_eq!(
        bench.standing(&listed().key),
        CatalogueStanding::Downloaded {
            version: 24,
            previous: Some(24)
        }
    );
    bench.core.revert_catalogue_mod(&listed().key, &bench.game.folders()).unwrap();
    assert_eq!(
        bench.game.read("MODS/More Wonders (v 24)/SQL/Data.sql"),
        "as first put up"
    );
}

/// A mod of the catalogue the player put in MODS is the player's: never replaced.
#[test]
fn the_players_own_copy_of_a_mod_is_left_alone() {
    let bench = Bench::new();
    bench.game.plant(
        "MODS/My More Wonders/More Wonders.modinfo",
        &format!(
            "<Mod id=\"{}\" version=\"20\"><Properties><Name>More Wonders</Name></Properties></Mod>",
            listed().id
        ),
    );
    assert_eq!(
        bench.standing(&listed().key),
        CatalogueStanding::PlayersOwn { version: 20 }
    );
    bench.author_has(&listed().id, "More Wonders", 25, true, "wonders of 25");
    let error = bench.download(&listed().key).unwrap_err();
    assert!(
        error.user_message().contains("is in your MODS folder already"),
        "{}",
        error.user_message()
    );
    assert_eq!(bench.mods(), ["My More Wonders"]);
    assert!(bench.core.revert_catalogue_mod(&listed().key, &bench.game.folders()).is_err());
}

/// Clear stored data keeps what says a mod is the installer's, and the version before: a
/// mod downloaded here is still updated and taken back after it.
#[test]
fn clearing_the_installers_data_keeps_what_it_knows_of_the_mods() {
    let bench = Bench::new();
    bench.author_has(&listed().id, "More Wonders", 24, true, "wonders of 24");
    bench.download(&listed().key).unwrap();
    bench.author_has(&listed().id, "More Wonders", 25, true, "wonders of 25");
    bench.download(&listed().key).unwrap();

    civ5vp_core::AppDataStore::at(bench.game.work_dir()).clear().unwrap();

    assert_eq!(
        bench.standing(&listed().key),
        CatalogueStanding::Downloaded {
            version: 25,
            previous: Some(24)
        }
    );
    bench.core.revert_catalogue_mod(&listed().key, &bench.game.folders()).unwrap();
    assert_eq!(bench.mods(), ["More Wonders (v 24)"]);
}

/// A link that has come to hold another mod puts nothing into MODS.
#[test]
fn a_download_that_is_another_mod_is_refused() {
    let bench = Bench::new();
    bench.author_has(ANOTHER_MOD, "Unit Scaling", 12, false, "scales");
    let error = bench.download(&listed().key).unwrap_err();
    assert!(
        error.user_message().contains("is another mod"),
        "{}",
        error.user_message()
    );
    assert!(bench.mods().is_empty());
    assert_eq!(bench.standing(&listed().key), CatalogueStanding::NotDownloaded);
}

/// What the author has now: a mod of two database files that use nothing of each other, the
/// second holding `contents`.
fn author_has_two_parts(bench: &Bench, version: u32, contents: &str) {
    let folder = bench
        .game
        .work_dir()
        .join("the-authors")
        .join(format!("parts-{version}-{}", contents.len()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("A Mod.modinfo"),
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Mod id=\"{}\" version=\"{version}\">\n\
             \t<Properties>\n\t\t<Name>A Mod</Name>\n\
             \t\t<AffectsSavedGames>1</AffectsSavedGames>\n\t</Properties>\n\
             \t<Actions>\n\t\t<OnModActivated>\n\
             \t\t\t<UpdateDatabase>Costs.sql</UpdateDatabase>\n\
             \t\t\t<UpdateDatabase>Combat.sql</UpdateDatabase>\n\
             \t\t</OnModActivated>\n\t</Actions>\n</Mod>\n",
            listed().id
        ),
    )
    .unwrap();
    fs::write(folder.join("Costs.sql"), "UPDATE Units SET Cost = 40;").unwrap();
    fs::write(folder.join("Combat.sql"), contents).unwrap();
    *bench.offered.lock().unwrap() = folder;
}

/// A part left out (ADR-0029) is the player's choice, not a change of the mod: asked again
/// with nothing new at its author's the mod is still the newest, and a new version comes in
/// with the same part left out.
#[test]
fn parts_left_out_are_no_update_and_stay_out_through_one() {
    let bench = Bench::new();
    author_has_two_parts(&bench, 3, "UPDATE Units SET Combat = 9;");
    bench.download(&listed().key).unwrap();
    let in_mods = |version: u32| bench.game.game_root().join(format!("MODS/A Mod (v {version})"));
    civ5vp_core::set_mod_part(&in_mods(3), "Combat.sql", false).unwrap();

    assert!(matches!(
        bench.download(&listed().key).unwrap(),
        CatalogueOutcome::AlreadyNewest { version: 3, .. }
    ));
    let on = |version: u32| -> Vec<String> {
        civ5vp_core::mod_parts(&in_mods(version))
            .parts
            .into_iter()
            .filter(|part| part.on)
            .map(|part| part.file)
            .collect()
    };
    assert_eq!(on(3), ["Costs.sql"], "and the choice was not undone by asking");

    author_has_two_parts(&bench, 4, "UPDATE Units SET Combat = 10;");
    assert!(matches!(
        bench.download(&listed().key).unwrap(),
        CatalogueOutcome::Updated { from: 3, to: 4, .. }
    ));
    assert_eq!(on(4), ["Costs.sql"]);
    assert_eq!(
        fs::read_to_string(in_mods(4).join("Combat.sql")).unwrap(),
        "UPDATE Units SET Combat = 10;"
    );
}

/// Whether an author has another version is said without a download, from the mark kept with
/// the one in MODS - and not said at all where the place gives no mark.
#[test]
fn another_version_is_seen_from_its_mark_without_a_download() {
    use civ5vp_core::CatalogueUpdate;
    let bench = Bench::new();
    let key = listed().key;
    let update = || -> Vec<(String, CatalogueUpdate)> {
        bench.core.catalogue_updates(&bench.game.folders())
    };
    assert!(update().is_empty(), "nothing downloaded, nothing asked");

    bench.author_has(&listed().id, "More Wonders", 24, true, "wonders of 24");
    bench.download(&key).unwrap();
    assert_eq!(update(), [(key.clone(), CatalogueUpdate::Newest)]);

    bench.author_has(&listed().id, "More Wonders", 25, true, "wonders of 25");
    assert_eq!(update(), [(key.clone(), CatalogueUpdate::Available)]);
    bench.download(&key).unwrap();
    assert_eq!(update(), [(key.clone(), CatalogueUpdate::Newest)]);

    // The version before, put back, is not the newest - and is again once taken forward.
    bench.core.revert_catalogue_mod(&key, &bench.game.folders()).unwrap();
    assert_eq!(update(), [(key.clone(), CatalogueUpdate::Available)]);
    bench.core.revert_catalogue_mod(&key, &bench.game.folders()).unwrap();
    assert_eq!(update(), [(key.clone(), CatalogueUpdate::Newest)]);

    // A place that gives no mark: nothing is claimed either way.
    bench.marks.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(update(), [(key.clone(), CatalogueUpdate::Unknown)]);
    let other = Bench::new();
    other.marks.store(false, std::sync::atomic::Ordering::SeqCst);
    other.author_has(&listed().id, "More Wonders", 24, true, "wonders of 24");
    other.download(&key).unwrap();
    other.marks.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        other.core.catalogue_updates(&other.game.folders()),
        [(key.clone(), CatalogueUpdate::Unknown)],
        "a version downloaded without a mark has none to compare"
    );
    // Asked by hand, with nothing new: the mark of now is kept, and the next look knows.
    other.download(&key).unwrap();
    assert_eq!(
        other.core.catalogue_updates(&other.game.folders()),
        [(key, CatalogueUpdate::Newest)]
    );
}
