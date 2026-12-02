//! A bug report (ADR-0037): what Vox Populi's issue template asks for, gathered from the
//! player's game - and the game's logging, switched on and off as its DEVELOPMENT.md says.

mod support;

use std::fs;
use std::time::{Duration, SystemTime};

use civ5vp_core::{Core, ReportPart, bug_logging, crashes, set_bug_logging};
use support::{FixtureModpackAssembler, FixtureSourceProvider, GameFixture, MarkerToolchainRunner, miniature_repo};

fn core_over(game: &GameFixture) -> Core {
    Core::new(
        Box::new(FixtureSourceProvider::new(miniature_repo())),
        Box::new(MarkerToolchainRunner),
        Box::new(FixtureModpackAssembler::ignored()),
        game.work_dir(),
    )
}

/// `relative` dated `age` ago.
fn plant_aged(game: &GameFixture, relative: &str, age: Duration) {
    game.plant(relative, relative);
    let file = fs::File::options()
        .write(true)
        .open(game.game_root().join(relative))
        .unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

const HOUR: Duration = Duration::from_secs(3600);

/// Every log, the newest crash dumps and saves, the game's settings and the installer's record:
/// with a `report.txt` first that answers the template and says what is in the zip.
#[test]
fn a_report_holds_what_the_template_asks_for() {
    let game = GameFixture::new();
    game.plant("Logs/Lua.log", "lua");
    game.plant("Logs/VP64/vp64.log", "64");
    game.plant("config.ini", "LoggingEnabled = 1\n");
    for (dump, hours) in [("a.dmp", 40), ("b.dmp", 30), ("c.dmp", 20), ("d.dmp", 10)] {
        plant_aged(&game, &format!("crashlogs/{dump}"), HOUR * hours);
    }
    game.plant("crashlogs/crashes.log", "crash");
    for (save, hours) in [("old", 9), ("before", 2), ("last", 1)] {
        plant_aged(&game, &format!("ModdedSaves/single/auto/{save}.Civ5Save"), HOUR * hours);
    }
    fs::create_dir_all(game.game_root().join("MODS/Some Mod (v 3)")).unwrap();

    let parts = core_over(&game).bug_report(&game.folders(), "Made by a test.", None);
    let names: Vec<&str> = parts.iter().map(ReportPart::name).collect();

    assert_eq!(names[0], "report.txt");
    for expected in [
        "Logs/Lua.log",
        "Logs/VP64/vp64.log",
        "config.ini",
        "crashlogs/crashes.log",
        "crashlogs/d.dmp",
        "crashlogs/c.dmp",
        "crashlogs/b.dmp",
        "ModdedSaves/single/auto/last.Civ5Save",
        "ModdedSaves/single/auto/before.Civ5Save",
    ] {
        assert!(names.contains(&expected), "{expected} missing: {names:?}");
    }
    assert!(!names.contains(&"crashlogs/a.dmp"), "the three newest dumps only");
    assert!(!names.iter().any(|name| name.contains("old.Civ5Save")), "the two newest saves");
    let ReportPart::Text { text, .. } = &parts[0] else {
        panic!("report.txt is a text");
    };
    assert!(text.contains("Made by a test."));
    assert!(text.contains("Some Mod (v 3)"));
    assert!(text.contains("  crashlogs/d.dmp"), "it says what is in the zip");
    assert!(text.contains("https://github.com/LoneGazebo/Community-Patch-DLL/issues"));
}

/// The logging Vox Populi asks for: seven settings of `config.ini` to 1, in place, and an
/// autosave every turn; off puts the seven back to 0 and leaves the autosaves be.
#[test]
fn the_logging_for_a_report_is_switched_in_the_games_settings() {
    let game = GameFixture::new();
    assert_eq!(bug_logging(&game.folders()), None, "no config.ini yet");
    assert!(set_bug_logging(&game.folders(), true).is_err());

    game.plant(
        "config.ini",
        "; Enable the logging system\r\nLoggingEnabled = 0\r\nMessageLog = 0\r\nAILog = 0\r\n\
         Other = 7\r\n",
    );
    game.plant("UserSettings.ini", "[AutoSave]\r\nTurnsBetweenAutosave = 5\r\n");
    assert_eq!(bug_logging(&game.folders()), Some(false));

    set_bug_logging(&game.folders(), true).unwrap();
    assert_eq!(bug_logging(&game.folders()), Some(true));
    let config = game.read("config.ini");
    assert!(config.starts_with("; Enable the logging system\r\nLoggingEnabled = 1\r\n"));
    assert!(config.contains("Other = 7\r\n"));
    assert!(config.contains("PlayerAndCityAILogSplit = 1\r\n"), "added where missing");
    assert!(game.read("UserSettings.ini").contains("TurnsBetweenAutosave = 1\r\n"));

    set_bug_logging(&game.folders(), false).unwrap();
    assert_eq!(bug_logging(&game.folders()), Some(false));
    assert!(game.read("config.ini").contains("AILog = 0\r\n"));
    assert!(game.read("UserSettings.ini").contains("TurnsBetweenAutosave = 1\r\n"));
}

/// A recent crash is news until the player has been told of it; one from last week is not.
#[test]
fn a_crash_is_news_once() {
    let game = GameFixture::new();
    let core = core_over(&game);
    assert!(core.new_crash(&game.folders()).is_none());

    plant_aged(&game, "crashlogs/old.dmp", HOUR * 24 * 7);
    assert!(core.new_crash(&game.folders()).is_none(), "last week's");

    plant_aged(&game, "crashlogs/new.dmp", HOUR);
    let crash = core.new_crash(&game.folders()).unwrap();
    assert_eq!(crash.dump, "new.dmp");
    assert_eq!(crashes(&game.folders())[0].dump, "new.dmp");
    core.crash_noted(&crash.dump);
    assert!(core.new_crash(&game.folders()).is_none());
}
