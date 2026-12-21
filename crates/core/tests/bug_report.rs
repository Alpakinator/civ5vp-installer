//! A bug report (ADR-0037): what Vox Populi's issue template asks for, gathered from the
//! player's game - and the game's logging, switched on and off as its DEVELOPMENT.md says.

mod support;

use std::fs;
use std::time::{Duration, SystemTime};

use civ5vp_core::{
    BUG_REPORT_LIMIT, Core, Packed, PackedReport, ReportPart, bug_logging, crashes,
    set_bug_logging,
};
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

/// A report made with a packer that writes nothing: each zip it is handed measures what
/// `measure` says, given the parts and how many came before. What it was handed, each time.
fn made_with(
    game: &GameFixture,
    limit: u64,
    mut measure: impl FnMut(&[ReportPart], usize) -> Packed,
) -> (PackedReport, Vec<Vec<ReportPart>>) {
    let mut handed: Vec<Vec<ReportPart>> = Vec::new();
    let made = core_over(game)
        .pack_bug_report(&game.folders(), "Made by a test.", None, limit, &mut |parts| {
            let packed = measure(parts, handed.len());
            handed.push(parts.to_vec());
            Ok(packed)
        })
        .unwrap();
    (made, handed)
}

/// What a report holds when it is made for `limit` and the zip measures exactly that: the
/// report the Core plans at that budget, made once.
fn planned_at(game: &GameFixture, limit: u64) -> Vec<ReportPart> {
    let (made, mut handed) = made_with(game, limit, |_, _| Packed {
        size: limit,
        unreadable: Vec::new(),
    });
    assert_eq!(made.attempts, 1, "{made:?}");
    handed.pop().unwrap()
}

/// A packer that deflates nothing: the zip measures the bytes of its parts.
fn deflating_nothing(parts: &[ReportPart], _: usize) -> Packed {
    Packed {
        size: parts.iter().map(held).sum(),
        unreadable: Vec::new(),
    }
}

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
    // The crash records of the 64-bit patch, an older one and the newest.
    plant_aged(&game, "VP64/reports/20261201-170002/exe-crash.txt", HOUR * 30);
    plant_aged(&game, "VP64/reports/20261220-145011/exe-crash.txt", HOUR);
    game.plant("VP64/reports/20261220-145011/Lua.log.tail.txt", "lua tail");

    let parts = planned_at(&game, BUG_REPORT_LIMIT);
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
        "VP64/reports/20261220-145011/exe-crash.txt",
        "VP64/reports/20261220-145011/Lua.log.tail.txt",
        "VP64/reports/20261201-170002/exe-crash.txt",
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
    assert!(text.contains("https://github.com/VoxPopuliTeam/Vox-Populi/issues"));
    assert!(
        text.contains("https://github.com/Alpakinator/civ5vp-installer/issues"),
        "a problem with the launcher goes to the issues of the launcher"
    );
    assert!(text.starts_with("Vox Populi bug report\nAttach this zip to a new issue"), "{text}");
    assert!(!text.contains("left out"), "{text}");
}

/// A text file of `lines` lines, ending in `\r\n` as the logs of the game do on Windows; its
/// length.
fn plant_lines(game: &GameFixture, relative: &str, lines: usize) -> u64 {
    let text: String = (0..lines).map(|line| format!("line {line:07} of the log\r\n")).collect();
    game.plant(relative, &text);
    text.len() as u64
}

/// A file `size` bytes long, dated `age` ago, that costs no disk: a line at its start and one at
/// its end, nothing written between.
fn plant_sparse(game: &GameFixture, relative: &str, size: u64, age: Duration) {
    use std::io::{Seek, SeekFrom, Write};
    game.plant(relative, &format!("start of {relative}\n"));
    let mut file = fs::File::options()
        .write(true)
        .open(game.game_root().join(relative))
        .unwrap();
    let end = format!("end of {relative}\n");
    file.set_len(size).unwrap();
    file.seek(SeekFrom::Start(size - end.len() as u64)).unwrap();
    file.write_all(end.as_bytes()).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

/// The bytes a part puts into the zip before it is deflated.
fn held(part: &ReportPart) -> u64 {
    match part {
        ReportPart::Text { text, .. } => text.len() as u64,
        ReportPart::File { path, .. } => fs::metadata(path).unwrap().len(),
        ReportPart::Cut {
            head,
            tail,
            end,
            note,
            ..
        } => head + note.len() as u64 + (end - tail),
    }
}

fn report_text(parts: &[ReportPart]) -> &str {
    match &parts[0] {
        ReportPart::Text { name, text } if name == "report.txt" => text,
        _ => panic!("report.txt first"),
    }
}

/// The Logs folder of a player of the 64-bit patch in small - on the owner's machine it held
/// 649 MB, and reports of 98 and 110 MB could not be attached on GitHub (2026-12-21): the
/// current logs of the game, logs of earlier sessions kept under a time stamp - one beside a
/// current log of the same size - and two runs of the patch.
fn a_crowded_logs_folder() -> GameFixture {
    let game = GameFixture::new();
    plant_lines(&game, "Logs/Lua.log", 2_000);
    game.plant("Logs/Database.log", "database");
    plant_sparse(&game, "Logs/net_message_debug.log", 20 << 20, HOUR);
    plant_sparse(&game, "Logs/net_message_debug.20261219-104759.log", 20 << 20, HOUR * 31);
    plant_sparse(&game, "Logs/shell_composite.20261220-092906.log", 100 << 10, HOUR * 2);
    plant_sparse(&game, "Logs/shell_composite.20261219-104759.log", 30 << 20, HOUR * 30);
    plant_sparse(&game, "Logs/VP64/run/20261219-105352-304-1/render.log", 40 << 20, HOUR * 29);
    plant_sparse(&game, "Logs/VP64/run/20261219-105352-304-1/server.log", 1 << 20, HOUR * 29);
    plant_sparse(&game, "Logs/VP64/run/20261220-214345-300-1/render.log", 30 << 20, HOUR);
    game.plant("Logs/VP64/run/20261220-214345-300-1/server.log", "server");
    game.plant("config.ini", "LoggingEnabled = 1\n");
    game.plant("VP64Options.ini", "[Renderer]\n");
    plant_sparse(&game, "ModdedSaves/single/auto/last.Civ5Save", 1 << 20, HOUR);
    game
}

/// What a report needs is in it, at any size: the current logs, the newest run of the patch,
/// the settings, the save, the Mods table.
fn assert_needs_are_in(parts: &[ReportPart]) {
    let names: Vec<&str> = parts.iter().map(ReportPart::name).collect();
    for needed in [
        "report.txt",
        "mods-table.txt",
        "Logs/Lua.log",
        "Logs/Database.log",
        "Logs/net_message_debug.log",
        "Logs/VP64/run/20261220-214345-300-1/render.log",
        "Logs/VP64/run/20261220-214345-300-1/server.log",
        "config.ini",
        "VP64Options.ini",
        "ModdedSaves/single/auto/last.Civ5Save",
    ] {
        assert!(names.contains(&needed), "{needed} missing: {names:?}");
    }
    for long in ["Logs/net_message_debug.log", "Logs/VP64/run/20261220-214345-300-1/render.log"] {
        let part = parts.iter().find(|part| part.name() == long).unwrap();
        assert!(matches!(part, ReportPart::Cut { .. }), "{long} is cut: {part:?}");
    }
    let lua = parts.iter().find(|part| part.name() == "Logs/Lua.log").unwrap();
    assert!(matches!(lua, ReportPart::File { .. }), "a short log goes in whole");
}

/// A report is measured once written, and one over the limit is made again with less until it
/// fits. The packer here deflates nothing, so the first one comes out far over: the last
/// still holds what a report needs, and says what it left out.
#[test]
fn a_report_too_large_is_made_again_until_it_fits_and_keeps_what_it_needs() {
    let game = a_crowded_logs_folder();
    let limit = 4 << 20;
    let (made, handed) = made_with(&game, limit, deflating_nothing);
    let sizes: Vec<u64> = handed.iter().map(|parts| parts.iter().map(held).sum()).collect();

    assert!(sizes[0] > limit, "the first is over: {sizes:?}");
    assert!(made.fits && made.size <= limit, "{made:?}");
    assert_eq!(made.size, *sizes.last().unwrap());
    assert_eq!(made.attempts, sizes.len());
    assert!(made.attempts > 1);
    let last = handed.last().unwrap();
    assert_needs_are_in(last);
    let text = report_text(last);
    let names: Vec<&str> = last.iter().map(ReportPart::name).collect();
    for rest in [
        "Logs/shell_composite.20261219-104759.log",
        "Logs/VP64/run/20261219-105352-304-1/",
    ] {
        if !names.iter().any(|name| name.starts_with(rest)) {
            assert!(text.contains(&format!("  left out: {rest} (")), "{rest} unlisted: {text}");
        }
    }
    assert!(text.contains("no room"), "{text}");
}

/// At one budget: what a report needs, then the rest newest first, each piece where it still
/// fits - a run of the patch whole or not at all - and what does not fit named in
/// `report.txt`. A log of an earlier session, its name dated between dots, is never among what
/// a report needs: the one beside the current `net_message_debug.log`, of the same size, is
/// left out while the current one goes in.
#[test]
fn the_rest_goes_in_newest_first_each_where_it_still_fits() {
    let game = a_crowded_logs_folder();
    let parts = planned_at(&game, 4 << 20);
    assert_needs_are_in(&parts);
    let names: Vec<&str> = parts.iter().map(ReportPart::name).collect();
    let text = report_text(&parts);
    let in_the_rest = [
        "Logs/shell_composite.20261220-092906.log",
        "Logs/VP64/run/20261219-105352-304-1/render.log",
        "Logs/VP64/run/20261219-105352-304-1/server.log",
    ];
    for rest in in_the_rest {
        assert!(names.contains(&rest), "{rest} missing: {names:?}");
    }
    let left_out: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("  left out: "))
        .collect();
    assert_eq!(
        left_out,
        [
            "Logs/shell_composite.20261219-104759.log (31.5 MB, no room)",
            "Logs/net_message_debug.20261219-104759.log (21.0 MB, no room)",
        ],
        "{text}"
    );
    for out in [
        "Logs/shell_composite.20261219-104759.log",
        "Logs/net_message_debug.20261219-104759.log",
    ] {
        assert!(!names.contains(&out), "{out} is in: {names:?}");
    }
    assert!(
        text.contains("then the other logs newest first, each where it still fits."),
        "{text}"
    );
}

/// The key logs keep their longest cut before the other texts are cut: a long game with the
/// AI logging on fills Logs with large tables (16 TacticalAILog files of 5.7 MiB in a review,
/// 2026-12-21), and those are cut while a Lua.log of 6 MB goes in whole.
#[test]
fn lua_log_stays_whole_while_large_ai_logs_are_cut() {
    let game = GameFixture::new();
    assert!(plant_lines(&game, "Logs/Lua.log", 240_000) > 5_800_000);
    for table in 0..16 {
        plant_sparse(&game, &format!("Logs/TacticalAILog_{table:02}.csv"), 5_976_883, HOUR);
    }
    for (save, hours) in [("before", 2), ("last", 1)] {
        let save = format!("ModdedSaves/single/auto/{save}.Civ5Save");
        plant_sparse(&game, &save, 5_000_000, HOUR * hours);
    }
    let parts = planned_at(&game, BUG_REPORT_LIMIT);
    let lua = parts.iter().find(|part| part.name() == "Logs/Lua.log").unwrap();
    assert!(matches!(lua, ReportPart::File { .. }), "Lua.log whole: {lua:?}");
    let table = parts.iter().find(|part| part.name() == "Logs/TacticalAILog_00.csv").unwrap();
    assert!(matches!(table, ReportPart::Cut { .. }), "the AI tables cut: {table:?}");
}

/// The guesses of how well files deflate are cautious, so a zip well under the limit with
/// something left out is made once more with more in it - kept when it still fits, and when it
/// comes out over, the one that fit is made again.
#[test]
fn a_report_well_under_the_limit_is_made_once_more_with_more() {
    let game = a_crowded_logs_folder();
    let limit = 4 << 20;
    let measured = |sizes: [u64; 3]| {
        move |_: &[ReportPart], before: usize| Packed {
            size: sizes[before],
            unreadable: Vec::new(),
        }
    };

    let (made, handed) = made_with(&game, limit, measured([limit / 4, limit / 10 * 9, 0]));
    assert_eq!((made.attempts, made.size, made.fits), (2, limit / 10 * 9, true), "{made:?}");
    let bytes = |parts: &[ReportPart]| parts.iter().map(held).sum::<u64>();
    assert!(bytes(&handed[1]) > bytes(&handed[0]), "the second holds more");
    assert!(report_text(&handed[0]).contains("left out"));
    assert!(
        !report_text(&handed[1]).contains("left out"),
        "{}",
        report_text(&handed[1])
    );

    let (made, handed) = made_with(&game, limit, measured([limit / 2, limit + 1, limit / 2]));
    assert_eq!((made.attempts, made.size, made.fits), (3, limit / 2, true), "{made:?}");
    assert_eq!(handed[2], handed[0], "the one that fit, made again");
}

/// A part that cannot be read - a log the game holds open on Windows - is left out, and the
/// report made again without it says so: `report.txt` lists it as left out, with why.
#[test]
fn a_part_that_cannot_be_read_is_named_as_left_out() {
    let game = a_crowded_logs_folder();
    let limit = 4 << 20;
    let (made, handed) = made_with(&game, limit, |_, before| Packed {
        size: limit / 10 * 9,
        unreadable: if before == 0 {
            vec![("Logs/Database.log".to_owned(), "Permission denied".to_owned())]
        } else {
            Vec::new()
        },
    });
    assert_eq!(made.attempts, 2, "{made:?}");
    let unreadable = [("Logs/Database.log".to_owned(), "Permission denied".to_owned())];
    assert_eq!(made.unreadable, unreadable);
    assert!(handed[0].iter().any(|part| part.name() == "Logs/Database.log"));
    assert!(!handed[1].iter().any(|part| part.name() == "Logs/Database.log"));
    let text = report_text(&handed[1]);
    assert!(
        text.contains("  left out: Logs/Database.log (could not be read: Permission denied)\n"),
        "{text}"
    );
    assert!(!text.contains("  Logs/Database.log\n"), "not said to be in: {text}");
}

/// What a report needs larger than the limit by itself, even with every text at its shortest:
/// the report goes to a file host, so it holds only what a report needs, each long text at its
/// longest cut, and `report.txt` says so and how to send it.
#[test]
fn a_report_whose_needs_are_too_large_is_made_for_a_file_host() {
    let game = GameFixture::new();
    plant_sparse(&game, "Logs/Lua.log", 10_000_000, HOUR);
    for (save, hours) in [("before", 2), ("last", 1)] {
        let save = format!("ModdedSaves/single/auto/{save}.Civ5Save");
        plant_sparse(&game, &save, 3 << 20, HOUR * hours);
    }
    plant_sparse(&game, "Logs/shell_composite.20261219-104759.log", 1 << 20, HOUR * 30);
    plant_aged(&game, "VP64/reports/20261201-170002/exe-crash.txt", HOUR * 30);
    plant_aged(&game, "VP64/reports/20261220-145011/exe-crash.txt", HOUR);
    let limit = 4 << 20;
    let (made, handed) = made_with(&game, limit, deflating_nothing);

    assert!(!made.fits && made.size > limit, "{made:?}");
    assert_eq!(made.attempts, 2, "the first at its smallest already, then for a file host");
    let last = handed.last().unwrap();
    let names: Vec<&str> = last.iter().map(ReportPart::name).collect();
    assert_eq!(
        names,
        [
            "report.txt",
            "mods-table.txt",
            "Logs/Lua.log",
            "VP64/reports/20261220-145011/exe-crash.txt",
            "ModdedSaves/single/auto/last.Civ5Save",
            "ModdedSaves/single/auto/before.Civ5Save",
        ]
    );
    let Some(ReportPart::Cut { head, tail, end, .. }) =
        last.iter().find(|part| part.name() == "Logs/Lua.log")
    else {
        panic!("Lua.log is cut: {last:?}");
    };
    assert_eq!((*head, end - tail), (2_000_000, 6_000_000), "the longest cut");
    let text = report_text(last);
    assert!(text.contains("This zip is too large to attach on GitHub"), "{text}");
    assert!(text.contains("upload this zip to a file host"), "{text}");
    assert!(
        text.contains(
            "(Made for a file host: what a bug report needs did not fit in 24.0 MB even with \
             every long log cut to 250 KB, so this zip holds only that, each long log cut to \
             8.0 MB at most.)"
        ),
        "{text}"
    );
    assert!(!text.contains("Attach this zip"), "{text}");
    for out in [
        "  left out: Logs/shell_composite.20261219-104759.log (1.1 MB, only what a bug report \
         needs went in)",
        "  left out: VP64/reports/20261201-170002/ (0.1 MB, only what a bug report needs went in)",
    ] {
        assert!(text.contains(out), "{out}: {text}");
    }
}

/// A long log goes in as its start - where the load errors are - and its end - where the bug
/// is - each to a whole line, with a line between them in the line endings of the log that
/// says how many bytes are left out; `report.txt` says it was cut.
#[test]
fn a_long_log_is_cut_to_its_start_and_its_end() {
    let game = GameFixture::new();
    let lines = 400_000;
    let length = plant_lines(&game, "Logs/Lua.log", lines);
    assert!(length > 8_000_000);
    let parts = planned_at(&game, BUG_REPORT_LIMIT);
    let Some(ReportPart::Cut {
        path,
        head,
        tail,
        end,
        note,
        ..
    }) = parts.iter().find(|part| part.name() == "Logs/Lua.log")
    else {
        panic!("Lua.log is cut: {parts:?}");
    };
    assert_eq!(*end, length);
    assert!(*head <= 2_000_000 && *head > 2_000_000 - 64, "{head}");
    assert!(end - tail <= 6_000_000 && end - tail > 6_000_000 - 64, "{tail}");
    let bytes = fs::read(path).unwrap();
    let mut kept = bytes[..*head as usize].to_vec();
    kept.extend_from_slice(note.as_bytes());
    kept.extend_from_slice(&bytes[*tail as usize..*end as usize]);
    let kept = String::from_utf8(kept).unwrap();
    assert!(kept.starts_with("line 0000000 of the log\r\n"));
    assert!(kept.ends_with(&format!("line {:07} of the log\r\n", lines - 1)));
    assert!(note.contains(&format!("{} bytes left out", tail - head)), "{note}");
    assert!(note.ends_with("]\r\n") && !note.starts_with('\r'), "{note:?}");
    for line in kept.split("\r\n").filter(|line| !line.is_empty()) {
        assert!(line.starts_with("line ") || line.starts_with("[Vox Populi Launcher: "), "{line}");
    }
    let text = report_text(&parts);
    assert!(
        text.contains("  Logs/Lua.log - cut to its first 2.0 MB and its last 6.0 MB of 10.0 MB"),
        "{text}"
    );
}

/// The logs of a test game with the logging for bug reports on go in whole: Lua.log was at most
/// 5.8 MB, Database.log 113 KB on the owner's machine (2026-12-21).
#[test]
fn the_logs_of_a_game_with_logging_on_go_in_whole() {
    let game = GameFixture::new();
    assert!(plant_lines(&game, "Logs/Lua.log", 240_000) > 5_800_000);
    assert!(plant_lines(&game, "Logs/Database.log", 4_700) > 113_000);
    let parts = planned_at(&game, BUG_REPORT_LIMIT);
    for log in ["Logs/Lua.log", "Logs/Database.log"] {
        let part = parts.iter().find(|part| part.name() == log).unwrap();
        assert!(matches!(part, ReportPart::File { .. }), "{log} whole: {part:?}");
    }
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
