//! The game's cache, one start against the start before (`cache_check`): what a start left
//! is noted once, the two newest notes are kept, and only starts of the install that is in
//! the game now are compared.
//!
//! The databases are faked as text and [`FixtureModpackAssembler`] has no SQLite engine, so
//! here two files are told apart byte for byte; the digests of their tables have their own
//! tests in the modpack crate.

mod support;

use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use civ5vp_core::{
    CHECKED_DATABASES, CacheComparison, CacheStarts, Core, DatabaseVerdict,
};
use support::{
    FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner,
    miniature_repo,
};

fn core(game: &GameFixture) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

/// A file written at `second`, counted from a fixed day.
fn written_at(path: &std::path::Path, contents: &str, second: u64) {
    fs::write(path, contents).unwrap();
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + second))
        .unwrap();
}

/// A start of the game: both databases written afresh.
fn start(game: &GameFixture, second: u64, core_db: &str, debug_db: &str) {
    for (name, contents) in CHECKED_DATABASES.iter().zip([core_db, debug_db]) {
        written_at(&game.game_root().join("cache").join(name), contents, second);
    }
}

fn verdicts(comparison: &CacheComparison) -> Vec<(String, DatabaseVerdict)> {
    match comparison {
        CacheComparison::Compared(files) => files
            .iter()
            .map(|file| (file.file.clone(), file.verdict.clone()))
            .collect(),
        CacheComparison::NotYet(starts) => panic!("not compared: {starts:?}"),
    }
}

#[test]
fn two_starts_of_one_install_are_compared_and_one_is_not() {
    let game = GameFixture::new();
    let core = core(&game);
    let folders = game.folders();

    assert_eq!(core.note_game_cache(&folders), CacheStarts::NoCache);
    assert_eq!(
        core.compare_game_cache(&folders),
        CacheComparison::NotYet(CacheStarts::NoCache)
    );

    start(&game, 10, "core", "debug");
    assert_eq!(core.note_game_cache(&folders), CacheStarts::One);
    // Looked at again, it is the same start: noted once.
    assert_eq!(core.note_game_cache(&folders), CacheStarts::One);
    assert_eq!(
        core.compare_game_cache(&folders),
        CacheComparison::NotYet(CacheStarts::One)
    );

    // The game started again and built the same two files.
    start(&game, 20, "core", "debug");
    assert_eq!(core.note_game_cache(&folders), CacheStarts::Two);
    let same = core.compare_game_cache(&folders);
    assert!(same.is_same());
    assert_eq!(
        verdicts(&same),
        [
            ("Civ5CoreDatabase.db".to_owned(), DatabaseVerdict::Same),
            ("Civ5DebugDatabase.db".to_owned(), DatabaseVerdict::Same),
        ]
    );

    // And again, one of them built differently: held against the start just before.
    start(&game, 30, "core", "debug, with something else in it");
    let differs = core.compare_game_cache(&folders);
    assert!(!differs.is_same());
    assert_eq!(
        verdicts(&differs),
        [
            ("Civ5CoreDatabase.db".to_owned(), DatabaseVerdict::Same),
            (
                "Civ5DebugDatabase.db".to_owned(),
                DatabaseVerdict::Different { tables: Vec::new() }
            ),
        ]
    );
    // A start more: the one before it is now the changed one, and they agree.
    start(&game, 40, "core", "debug, with something else in it");
    assert!(core.compare_game_cache(&folders).is_same());
}

/// An install changes what the game builds: starts from before it are not held against
/// starts after it.
#[test]
fn starts_from_before_the_install_are_not_compared() {
    let game = GameFixture::new();
    let core = core(&game);
    let folders = game.folders();
    start(&game, 10, "core", "debug");
    core.note_game_cache(&folders);
    start(&game, 20, "core", "debug");
    assert_eq!(core.note_game_cache(&folders), CacheStarts::Two);

    // An install at second 25: its record is written, and the cache emptied.
    written_at(&game.work_dir().join("deployed.txt"), "version = x\n", 25);
    for name in CHECKED_DATABASES {
        fs::remove_file(game.game_root().join("cache").join(name)).unwrap();
    }
    assert_eq!(core.note_game_cache(&folders), CacheStarts::NoCache);

    start(&game, 30, "core of the install", "debug of the install");
    assert_eq!(core.note_game_cache(&folders), CacheStarts::One);
    assert_eq!(
        core.compare_game_cache(&folders),
        CacheComparison::NotYet(CacheStarts::One)
    );
    start(&game, 40, "core of the install", "debug of the install");
    assert!(core.compare_game_cache(&folders).is_same());
}

/// An empty file where a database should be is no cache: the game has not built it.
#[test]
fn an_empty_database_file_is_no_cache() {
    let game = GameFixture::new();
    let core = core(&game);
    start(&game, 10, "core", "");
    assert_eq!(core.note_game_cache(&game.folders()), CacheStarts::NoCache);
}
