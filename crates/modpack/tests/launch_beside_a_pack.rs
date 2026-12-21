//! Play beside a deployed Modpack, through the Core, against the game's real mods database
//! (ADR-0021): only what the pack holds is unticked, in one transaction of a connection that
//! may write.

#[path = "../../core/tests/support/mod.rs"]
mod support;

use std::path::Path;

use civ5vp_core::{Core, LaunchList, ModpackAssembler};
use civ5vp_modpack::SqliteModpackAssembler;
use rusqlite::Connection;
use support::{FixtureSourceProvider, GameFixture, MarkerToolchainRunner};

const VP: &str = "8411a7a8-dad3-4622-a18e-fcc18324c799";
const A_MOD: &str = "aaaaaaaa-0000-0000-0000-000000000001";
const B_MOD: &str = "aaaaaaaa-0000-0000-0000-000000000002";
const MODS_DATABASE: &str = "cache/Civ5ModsDatabase.db";

fn miniature_repo() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/miniature-repo")
}

fn modinfo(id: &str, name: &str) -> String {
    format!(
        "<Mod id=\"{id}\" version=\"1\"><Properties><Name>{name}</Name></Properties>\
         <Files><File md5=\"ABC\" import=\"0\">{name}.lua</File></Files></Mod>"
    )
}

fn ticked_in_row_order(database: &Path) -> Vec<String> {
    let connection = Connection::open(database).unwrap();
    let mut statement = connection
        .prepare("SELECT ModID FROM Mods WHERE Enabled = 1 ORDER BY RowID")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// A game that crashed while writing its mods database leaves a journal, and only a connection
/// that may write rolls it back: Play beside a pack read the ticks first, read-only, which
/// failed on it with "attempt to write a readonly database" and kept the game from starting
/// (review, 2026-12-21). Now Play opens the file once, to be written, as Play through the Mods
/// menu does: the journal is rolled back, what the pack holds unticked, and the mods beside it
/// keep their ticks - put back in the order of their folders, A Mod before B Mod, though the
/// game had scanned A Mod again and appended it.
#[test]
fn play_beside_a_pack_rolls_back_the_journal_of_a_crashed_game() {
    let game = GameFixture::in_a_proton_prefix();
    game.plant(
        "DLC/VP_MODPACK/Mods/(2) Vox Populi/(2) Vox Populi.modinfo",
        &modinfo(VP, "(2) Vox Populi"),
    );
    // Vox Populi from an earlier install through the Mods menu, and the two mods beside it.
    for (id, name) in [(VP, "(2) Vox Populi"), (A_MOD, "A Mod"), (B_MOD, "B Mod")] {
        game.plant(&format!("MODS/{name}/{name}.modinfo"), &modinfo(id, name));
    }
    let folders = game.folders();
    let database = game.game_root().join(MODS_DATABASE);
    let assembler = SqliteModpackAssembler::new();
    // As the game leaves it after a start through 'Mods' with all three ticked.
    assembler
        .write_mod_ticks(
            &database,
            &civ5vp_core::registrations_for_every_mod(&folders, &LaunchList::of(&folders)),
        )
        .unwrap();
    // A Mod scanned again by the game after a change: appended, last.
    let connection = Connection::open(&database).unwrap();
    connection
        .execute("UPDATE Mods SET RowID = 100 WHERE ModID = ?1", [A_MOD])
        .unwrap();
    drop(connection);
    assert_eq!(ticked_in_row_order(&database), [VP, B_MOD, A_MOD]);

    // A writer stopped half-way: its journal and the file as it was at that moment, copied
    // while its transaction was open, put back after it ended - no lock held, the journal hot.
    // A writer that syncs gives its journal the header that makes it hot only when it starts
    // to change the file; one that does not sync gives it at once, so this one does not.
    let journal = database.with_file_name("Civ5ModsDatabase.db-journal");
    let crashed = tempfile::tempdir().unwrap();
    let writer = Connection::open(&database).unwrap();
    writer
        .execute_batch(
            "PRAGMA synchronous = OFF; BEGIN; UPDATE Mods SET Enabled = 0; \
             UPDATE ModProperties SET Value = '';",
        )
        .unwrap();
    std::fs::copy(&database, crashed.path().join("db")).unwrap();
    std::fs::copy(&journal, crashed.path().join("journal")).unwrap();
    drop(writer);
    std::fs::copy(crashed.path().join("db"), &database).unwrap();
    std::fs::copy(crashed.path().join("journal"), &journal).unwrap();
    // The read Play beside a pack made first, read-only.
    let refused = assembler.read_mod_ticks(&database).unwrap_err();
    assert!(
        refused.detail().contains("attempt to write a readonly database"),
        "{}",
        refused.detail()
    );

    let core = Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(SqliteModpackAssembler::new()),
        game.work_dir(),
    );
    let outcome = core
        .write_launch_ticks(&folders, &LaunchList::of(&folders), &[])
        .unwrap();

    assert_eq!(outcome.unticked, [VP]);
    assert!(!journal.exists(), "rolled back");
    assert_eq!(ticked_in_row_order(&database), [A_MOD, B_MOD]);
}
