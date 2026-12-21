//! A bug report (ADR-0037): everything an issue needs that lies on the player's machine,
//! gathered in one place - and the logging of the game, which has to be on before the bug for
//! the logs to say anything.
//!
//! The Core decides what goes in and reads nothing but what it lists; the shell packs it. A
//! report has to fit GitHub, which takes no attached file over 25 MB, while a player's Logs
//! folder can hold far more: the owner's held 649 MB in 270 files (2026-12-21), most of it logs
//! of earlier sessions of the 64-bit patch, and two reports made from it, of 98 and 110 MB,
//! could not be attached. So what a report needs goes in first, a long log goes in as its start
//! and its end, the rest goes in newest first where it still fits, and a zip that still comes
//! out too large is made again with less.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{
    BoundaryError, Core, Flavor, FortyThreeCivs, GameFolders, InstallMode, ModsTableRow,
    Patch64Choice,
};

/// Where Vox Populi takes bug reports: a bug in Vox Populi itself.
pub const VP_ISSUES_URL: &str = "https://github.com/VoxPopuliTeam/Vox-Populi/issues/new/choose";

/// Where the launcher takes them: a problem with installing, with building the modpack, or a
/// mod that behaves otherwise with the launcher than without it.
pub const LAUNCHER_ISSUES_URL: &str = "https://github.com/Alpakinator/civ5vp-installer/issues/new";

/// The most a report may weigh, in bytes. GitHub takes no attached file over 25 MB; a megabyte
/// under that leaves room, read as 25 000 000 bytes or as 26 214 400.
pub const BUG_REPORT_LIMIT: u64 = 24_000_000;

/// The settings of `config.ini` Vox Populi's DEVELOPMENT.md asks to be 1 for a bug report.
const LOGGING_SETTINGS: [&str; 7] = [
    "ValidateGameDatabase",
    "LoggingEnabled",
    "MessageLog",
    "AILog",
    "AIPerfLog",
    "BuilderAILog",
    "PlayerAndCityAILogSplit",
];

/// How many of the newest crash dumps go in: the crash being reported is the newest, and the
/// ones before it say whether it happens again.
const DUMPS_KEPT: usize = 3;
/// How many of the newest saves go in: the template asks for the one from the turn before.
const SAVES_KEPT: usize = 2;
/// How recent a crash must be to be mentioned without being asked: the one just now, not the
/// dumps of last year.
const CRASH_NOTED_FOR: std::time::Duration = std::time::Duration::from_secs(3 * 24 * 60 * 60);
/// The dump of the last crash the player was told of, in the App Data Store.
const CRASH_NOTED_FILE: &str = "crash-noted.txt";
/// A file larger than this that is not a text is left out and named: no report could hold it.
/// A text that large goes in cut, as every long one does.
const LARGEST_FILE: u64 = 500_000_000;

/// How long a text may be and still go in whole, the longest first: a report takes the first
/// at which what it needs fits. A longer text keeps that many bytes, a quarter from its start
/// and three quarters from its end - the start shows what failed to load, the end the bug -
/// with a line between that says how much is left out. The longest keeps the logs of a test
/// game whole with the logging for bug reports on: Lua.log was 0.5 to 5.8 MB and Database.log 55 to
/// 113 KB on the owner's machine (2026-12-21), while render.log of the 64-bit patch reached
/// 224 MB. In decimal megabytes, as GitHub counts its limit and as the page and `report.txt`
/// show sizes.
const KEEPS: [u64; 6] = [8_000_000, 4_000_000, 2_000_000, 1_000_000, 500_000, 250_000];
/// The least a long text keeps: a report whose needs do not fit at this cannot be made smaller.
const SMALLEST_KEEP: u64 = KEEPS[KEEPS.len() - 1];
/// The longest a text keeps: in a report for a file host, every one.
const LONGEST_KEEP: u64 = KEEPS[0];
/// The texts a bug is found in most often: they keep the longest cut at which what a report
/// needs fits with every other text at its shortest, and only then are the others let longer.
/// One cut for all let a long game with the AI logging on - 16 TacticalAILog files of 5.7 MiB
/// directly in Logs - cut a 5.2 MiB Lua.log to 2 MB while 9 of the 24 MB went unused (review,
/// 2026-12-21).
const KEY_TEXTS: [&str; 5] = [
    "Logs/Lua.log",
    "Logs/Database.log",
    "crashlogs/crashes.log",
    "crashlogs/CvAssert.log",
    "installer/installer.log",
];
/// What a text is expected to deflate to: a fifth. Measured on the owner's logs (2026-12-21):
/// render.log and shell_composite.log came out 8 to 9 times smaller, server.log and vpproxy.log
/// 5 to 6, the small logs and the `.tsv` tables 4 to 7.
const TEXT_SHRINKS: u64 = 5;
/// What another file is expected to deflate to: a third. A crash dump came out 9.6 times
/// smaller, the database snapshots of the 64-bit patch 5.8, its `.bin` traces 3.3.
const OTHER_SHRINKS: u64 = 3;
/// What a zip member costs besides its data: two headers, and its name in each.
const MEMBER_COST: u64 = 256;
/// Kept for what is written after the files are chosen - `report.txt`, the Mods table - and the
/// central directory of the zip.
const TEXTS_ROOM: u64 = 64 * 1024;
/// How many times a report is made smaller by its measure before it is made at its smallest at
/// once. The second time takes the measure of the first, so a third is rare.
const ATTEMPTS: usize = 6;
/// A zip that came out under this share of the limit, in percent, with a text cut short or a
/// piece left out, is made once more with more in it. The guesses above are cautious: on the
/// owner's Documents the first zip came out at 15.8 of the 24 MB with 13 pieces left out for
/// no room, among them a 23 MB log that cut to 8 MB would have cost about 1 MB (review,
/// 2026-12-21).
const GROW_BELOW: u64 = 85;
/// What a report aims at, in percent of the limit, when it is made again by its measure: the
/// files deflate about as well the next time, not exactly as well.
const AIM: u64 = 95;
/// How far before or after a cut a line end is looked for, to cut between lines.
const LINE_SEARCH: u64 = 64 * 1024;

/// Files that are text: a long one is cut to its start and end.
const TEXT_EXTENSIONS: [&str; 12] = [
    "log", "txt", "csv", "tsv", "ini", "xml", "lua", "sql", "cfg", "json", "html", "md",
];
/// Files already packed, which deflate gains nothing on: a save came out at 93 % of its size.
const PACKED_EXTENSIONS: [&str; 10] =
    ["civ5save", "zip", "7z", "gz", "png", "jpg", "jpeg", "dds", "ogg", "mp3"];

/// One thing in a report: a file as it lies, the start and end of a long text file, or a text made
/// for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportPart {
    /// `name` is its place in the report, with `/` between folders.
    File { name: String, path: PathBuf },
    /// A text too long to go in whole: its bytes before `head`, then `note` on a line of its
    /// own, then its bytes from `tail` to `end`.
    Cut {
        name: String,
        path: PathBuf,
        head: u64,
        tail: u64,
        end: u64,
        note: String,
    },
    Text { name: String, text: String },
}

impl ReportPart {
    pub fn name(&self) -> &str {
        match self {
            Self::File { name, .. } | Self::Cut { name, .. } | Self::Text { name, .. } => name,
        }
    }
}

/// What packing a report in the shell came to: the size of the zip, measured on the disk once
/// it is written, and each part that could not be read, with why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Packed {
    pub size: u64,
    /// The name of each part that could not be read, and why: a log the game holds open on
    /// Windows, a file gone meanwhile.
    pub unreadable: Vec<(String, String)>,
}

/// A report made: how large it came out, and whether GitHub takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedReport {
    /// In bytes, measured on the disk.
    pub size: u64,
    /// Whether it is at most the limit it was made for. It is not only when what a report
    /// needs is larger than that by itself, at its shortest cut: it then holds only that, each
    /// long text at its longest cut, for a file host, and `report.txt` says so.
    pub fits: bool,
    /// Each part left out because it could not be read, and why; `report.txt` names them.
    pub unreadable: Vec<(String, String)>,
    /// How many times it was made: more than once when the first came out too large, much
    /// smaller than it could be, or with a part that could not be read.
    pub attempts: usize,
}

/// Every file the game left behind for a crash, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    /// The file name of the dump: what a crash already seen is remembered by.
    pub dump: String,
    pub when: SystemTime,
}

/// One file a report may hold.
struct Candidate {
    /// Its place in the report.
    name: String,
    path: PathBuf,
    size: u64,
}

/// Files that go in together or not at all: a log of an earlier session, or a run of the
/// 64-bit patch, whose logs say something only beside each other.
struct Unit {
    /// What `report.txt` calls it when it is left out: the file, or the folder of the run.
    label: String,
    files: Vec<Candidate>,
    /// When its newest file was written: the rest goes in newest first.
    newest: Option<SystemTime>,
}

/// Everything a report could hold, looked for once for every size it is made at.
struct Gathered {
    /// What the installer knows of the install, for `report.txt` under where the report goes.
    about: String,
    /// What a report needs, in the order it goes in: always in, a long text cut.
    needed: Vec<Candidate>,
    /// The texts made for the report: the Mods table.
    texts: Vec<ReportPart>,
    /// The rest, newest first: in while there is room.
    rest: Vec<Unit>,
    /// What no report could hold, named in `report.txt`.
    too_large: Vec<String>,
    /// What could not be read when a report was packed, with why, named in `report.txt`.
    unreadable: Vec<(String, String)>,
    documents_found: bool,
}

impl Gathered {
    /// Take out each file named in `unreadable` and remember why; whether any was there.
    fn leave_out(&mut self, unreadable: &[(String, String)]) -> bool {
        let before = self.files();
        for (name, reason) in unreadable {
            self.needed.retain(|file| file.name != *name);
            for unit in &mut self.rest {
                unit.files.retain(|file| file.name != *name);
            }
            self.unreadable.push((name.clone(), reason.clone()));
        }
        self.rest.retain(|unit| !unit.files.is_empty());
        self.files() < before
    }

    fn files(&self) -> usize {
        self.needed.len() + self.rest.iter().map(|unit| unit.files.len()).sum::<usize>()
    }
}

/// How much each text keeps at one budget: the key texts, and every other.
#[derive(Debug, Clone, Copy)]
struct Keeps {
    key: u64,
    other: u64,
}

impl Keeps {
    fn of(self, file: &Candidate) -> u64 {
        if is_key(&file.name) { self.key } else { self.other }
    }
}

/// What a report is made for: GitHub, under its limit, or a file host, when what a report
/// needs is too large for GitHub by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Destination {
    GitHub,
    FileHost,
}

/// A report at one budget: its parts, and what they are expected to deflate to.
struct Planned {
    parts: Vec<ReportPart>,
    expected: u64,
    /// Nothing is left to take out: only what a report needs, the long texts at their least.
    smallest: bool,
    /// A text was cut shorter than the longest cut, or a piece left out for no room: a zip
    /// that comes out well under the limit could hold more.
    short: bool,
}

impl Core {
    /// The newest crash of the game, when it is recent and the player has not been told of it.
    pub fn new_crash(&self, folders: &GameFolders) -> Option<Crash> {
        let newest = crashes(folders).into_iter().next()?;
        let recent = newest
            .when
            .elapsed()
            .map_or(true, |age| age <= CRASH_NOTED_FOR);
        let noted = std::fs::read_to_string(self.work_dir.join(CRASH_NOTED_FILE))
            .is_ok_and(|noted| noted.trim() == newest.dump);
        (recent && !noted).then_some(newest)
    }

    /// The player has been told of the crash with this dump - by a report made, or dismissed.
    pub fn crash_noted(&self, dump: &str) {
        let _ = std::fs::write(self.work_dir.join(CRASH_NOTED_FILE), dump);
    }

    /// Make a report with `pack`, which writes the parts it is given into one zip, replacing
    /// the one before, and measures it. `about` is the part of `report.txt` the shell knows -
    /// the version of the installer, the system - and `installer_log` the log of the installer.
    ///
    /// What a report needs is always in: `report.txt`, the Mods table of the mods database of
    /// the game, the current logs of the game (the files directly in Logs, not those of an
    /// earlier session kept under a time stamp), the newest run and the newest crash record of
    /// the 64-bit patch, `config.ini`, `UserSettings.ini`, `VP64Options.ini`, the crash logs
    /// and newest dumps, the newest saves, and the record and log of the installer. A long text
    /// among them is cut the less, the more room there is, the key texts first. The rest goes
    /// in newest first, each piece where it still fits.
    ///
    /// A zip over `limit` bytes is made again with less, by how far over it came, until it
    /// fits or holds only what a report needs at the shortest cut; one well under it, with
    /// something cut short or left out, once more with more, kept only if it still fits. When
    /// what a report needs does not fit by itself, the report holds only that at the longest
    /// cut, for a file host. A part that cannot be read is left out, the report made again
    /// without it, and `report.txt` says why.
    pub fn pack_bug_report(
        &self,
        folders: &GameFolders,
        about: &str,
        installer_log: Option<&Path>,
        limit: u64,
        pack: &mut dyn FnMut(&[ReportPart]) -> Result<Packed, String>,
    ) -> Result<PackedReport, String> {
        let mut gathered = self.gather(folders, about, installer_log);
        let mut budget = limit;
        let mut destination = Destination::GitHub;
        let mut attempts = 0;
        let mut shrunk = 0;
        // The budget of a zip that fit, while one with more in it is tried: made again when
        // that one comes out over the limit. Grown once at most.
        let mut fitted: Option<u64> = None;
        let mut grown = false;
        loop {
            attempts += 1;
            let planned = match destination {
                Destination::GitHub => plan(&gathered, budget),
                Destination::FileHost => for_file_host(&gathered),
            };
            let packed = pack(&planned.parts)?;
            // `report.txt` listed what could not be read: made again, it names it as left out.
            if !packed.unreadable.is_empty() && gathered.leave_out(&packed.unreadable) {
                continue;
            }
            let made = |fits: bool| PackedReport {
                size: packed.size,
                fits,
                unreadable: gathered
                    .unreadable
                    .iter()
                    .chain(
                        packed
                            .unreadable
                            .iter()
                            .filter(|part| !gathered.unreadable.contains(part)),
                    )
                    .cloned()
                    .collect(),
                attempts,
            };
            if destination == Destination::FileHost {
                return Ok(made(false));
            }
            if packed.size <= limit {
                let bigger = scaled(planned.expected, limit, packed.size);
                let room_left = packed.size < limit / 100 * GROW_BELOW;
                if planned.short && !grown && room_left && bigger > budget {
                    grown = true;
                    fitted = Some(budget);
                    budget = bigger;
                    continue;
                }
                return Ok(made(true));
            }
            if let Some(fit) = fitted.take() {
                // Grown too far: the zip that fit, made again.
                budget = fit;
                continue;
            }
            if planned.smallest {
                destination = Destination::FileHost;
                continue;
            }
            shrunk += 1;
            // What was expected, scaled by how far over the measure came out, and always less
            // than the time before; past the last attempt, the smallest at once, so that a zip
            // over the limit always holds only what a report needs.
            budget = if shrunk >= ATTEMPTS {
                0
            } else {
                scaled(planned.expected, limit, packed.size).min(budget / 100 * AIM)
            };
        }
    }

    /// Every file a report could hold, and the texts made for it.
    fn gather(
        &self,
        folders: &GameFolders,
        about: &str,
        installer_log: Option<&Path>,
    ) -> Gathered {
        let mut needed = Vec::new();
        let mut rest: Vec<Unit> = Vec::new();
        let mut too_large = Vec::new();
        let mut texts = Vec::new();
        let mut file = |name: String, path: PathBuf, into: &mut Vec<Candidate>| {
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_file() && meta.len() > LARGEST_FILE && !is_text(&name) => {
                    too_large.push(format!("{name} ({}, too large)", megabytes(meta.len())));
                }
                Ok(meta) if meta.is_file() => into.push(Candidate {
                    name,
                    path,
                    size: meta.len(),
                }),
                _ => {}
            }
        };
        let documents = folders.documents_root().map(Path::to_path_buf);
        if let Some(documents) = &documents {
            let logs = documents.join("Logs");
            let run_folder = logs.join("VP64").join("run");
            let newest_run = newest_folder(&run_folder);
            let mut runs: Vec<(String, Vec<Candidate>)> = Vec::new();
            for path in files_under(&logs) {
                let Ok(inner) = path.strip_prefix(documents) else {
                    continue;
                };
                let name = slashed(inner);
                let run = path
                    .strip_prefix(&run_folder)
                    .ok()
                    .and_then(|within| within.components().next())
                    .filter(|_| path.parent() != Some(run_folder.as_path()))
                    .map(|stamp| stamp.as_os_str().to_string_lossy().into_owned());
                match run {
                    Some(stamp) if Some(&stamp) == newest_run.as_ref() => {
                        file(name, path, &mut needed);
                    }
                    Some(stamp) => {
                        let mut files = Vec::new();
                        file(name, path, &mut files);
                        match runs.iter_mut().find(|(seen, _)| *seen == stamp) {
                            Some((_, run)) => run.extend(files),
                            None => runs.push((stamp, files)),
                        }
                    }
                    None if path.parent() == Some(logs.as_path()) && !rotated(&name) => {
                        file(name, path, &mut needed);
                    }
                    None => {
                        let mut files = Vec::new();
                        file(name.clone(), path, &mut files);
                        if !files.is_empty() {
                            rest.push(unit(name, files));
                        }
                    }
                }
            }
            for (stamp, files) in runs {
                if !files.is_empty() {
                    rest.push(unit(format!("Logs/VP64/run/{stamp}/"), files));
                }
            }
            // The 64-bit patch writes what it saw of a crash to a folder of its own,
            // `VP64/reports/<stamp>/`: the record of the crash itself (`exe-crash.txt`), what
            // the player was shown, and the last 64 KB of each log. On the owner's machine the
            // crash of 2026-12-20 14:50 left no dump in crashlogs, only this (2026-12-21).
            let reports = documents.join("VP64").join("reports");
            let newest_report = newest_folder(&reports);
            for folder in folders_in(&reports) {
                let stamp = folder.file_name().map(|name| name.to_string_lossy().into_owned());
                let mut files = Vec::new();
                for path in files_under(&folder) {
                    if let Ok(inner) = path.strip_prefix(documents) {
                        file(slashed(inner), path.clone(), &mut files);
                    }
                }
                match stamp {
                    Some(stamp) if Some(&stamp) == newest_report.as_ref() => needed.extend(files),
                    Some(stamp) if !files.is_empty() => {
                        rest.push(unit(format!("VP64/reports/{stamp}/"), files));
                    }
                    _ => {}
                }
            }
            for name in ["config.ini", "UserSettings.ini", crate::OPTIONS_FILE_NAME] {
                file(name.to_owned(), documents.join(name), &mut needed);
            }
            let mut saves: Vec<(SystemTime, PathBuf)> = ["ModdedSaves", "Saves"]
                .iter()
                .flat_map(|folder| files_under(&documents.join(folder)))
                .filter(|path| has_extension(path, "civ5save"))
                .filter_map(|path| Some((modified(&path)?, path)))
                .collect();
            saves.sort_by_key(|save| std::cmp::Reverse(save.0));
            for (_, path) in saves.into_iter().take(SAVES_KEPT) {
                let Ok(inner) = path.strip_prefix(documents) else {
                    continue;
                };
                file(slashed(inner), path.clone(), &mut needed);
            }
            if let Some(database) = crate::launch::mods_database(folders) {
                let table = if database.is_file() {
                    self.modpack_assembler.mods_table(&database)
                } else {
                    Ok(None)
                };
                texts.push(ReportPart::Text {
                    name: "mods-table.txt".to_owned(),
                    text: mods_table_text(database.is_file(), table),
                });
            }
        }
        let crashlogs = folders.game_root.join("crashlogs");
        for name in ["crashes.log", "CvAssert.log"] {
            file(format!("crashlogs/{name}"), crashlogs.join(name), &mut needed);
        }
        for crash in crashes(folders).into_iter().take(DUMPS_KEPT) {
            file(
                format!("crashlogs/{}", crash.dump),
                crashlogs.join(&crash.dump),
                &mut needed,
            );
        }
        let record = crate::deployed::record_path(&self.work_dir);
        file("installer/installed.txt".to_owned(), record, &mut needed);
        if let Some(log) = installer_log {
            file("installer/installer.log".to_owned(), log.to_path_buf(), &mut needed);
        }
        rest.sort_by(|a, b| b.newest.cmp(&a.newest).then_with(|| a.label.cmp(&b.label)));
        Gathered {
            about: self.report_text(folders, about),
            needed,
            texts,
            rest,
            too_large,
            unreadable: Vec::new(),
            documents_found: documents.is_some(),
        }
    }
}

/// `expected` scaled by how far `measured` came from `limit`, aiming a little under it.
fn scaled(expected: u64, limit: u64, measured: u64) -> u64 {
    let scaled = u128::from(expected) * u128::from(limit) * u128::from(AIM)
        / (u128::from(measured.max(1)) * 100);
    u64::try_from(scaled).unwrap_or(u64::MAX)
}

/// What `gathered` comes to at `budget`: what a report needs, the key texts cut at the longest
/// length at which all of it fits with the other texts at their shortest, then the other texts
/// at the longest at which it still does - at the least, when none does - then each of the
/// rest, newest first, that still fits.
fn plan(gathered: &Gathered, budget: u64) -> Planned {
    let room = budget.saturating_sub(TEXTS_ROOM);
    let needs = |keeps: Keeps| -> u64 {
        gathered.needed.iter().map(|file| expected(file, keeps.of(file))).sum()
    };
    let key = KEEPS
        .into_iter()
        .find(|&key| needs(Keeps { key, other: SMALLEST_KEEP }) <= room)
        .unwrap_or(SMALLEST_KEEP);
    let other = KEEPS
        .into_iter()
        .filter(|&other| other <= key)
        .find(|&other| needs(Keeps { key, other }) <= room)
        .unwrap_or(SMALLEST_KEEP);
    let keeps = Keeps { key, other };
    let mut used = needs(keeps);
    let mut taken = Vec::new();
    let mut no_room = Vec::new();
    for unit in &gathered.rest {
        let cost: u64 = unit.files.iter().map(|file| expected(file, keeps.of(file))).sum();
        if used + cost <= room {
            used += cost;
            taken.push(unit);
        } else {
            no_room.push(unit);
        }
    }
    let short = !no_room.is_empty()
        || gathered
            .needed
            .iter()
            .chain(taken.iter().flat_map(|unit| &unit.files))
            .any(|file| {
                let keep = keeps.of(file);
                is_text(&file.name) && file.size > keep && keep < LONGEST_KEEP
            });
    let (parts, texts) = assemble(gathered, keeps, &taken, &no_room, Destination::GitHub);
    Planned {
        parts,
        expected: used + texts,
        smallest: key == SMALLEST_KEEP && other == SMALLEST_KEEP && taken.is_empty(),
        short,
    }
}

/// What a report needs, every text at the longest cut, and nothing else: the report for a file
/// host, made when that does not fit the limit even at the shortest cut. It goes the long way
/// anyway, where the limit of GitHub does not hold, so it carries as much of the logs as a
/// report for GitHub would at its most.
fn for_file_host(gathered: &Gathered) -> Planned {
    let keeps = Keeps {
        key: LONGEST_KEEP,
        other: LONGEST_KEEP,
    };
    let left: Vec<&Unit> = gathered.rest.iter().collect();
    let (parts, _) = assemble(gathered, keeps, &[], &left, Destination::FileHost);
    Planned {
        parts,
        expected: 0,
        smallest: true,
        short: false,
    }
}

/// The parts of a report: `report.txt`, which says where the report goes and what is in it and
/// what not, the texts made for it, what a report needs, and the pieces of the rest `taken`;
/// and what the texts are expected to deflate to.
fn assemble(
    gathered: &Gathered,
    keeps: Keeps,
    taken: &[&Unit],
    left: &[&Unit],
    destination: Destination,
) -> (Vec<ReportPart>, u64) {
    let files: Vec<ReportPart> = gathered
        .needed
        .iter()
        .chain(taken.iter().flat_map(|unit| &unit.files))
        .map(|file| part(file, keeps.of(file)))
        .collect();

    let mut text = where_it_goes(destination);
    text.push_str(&gathered.about);
    text.push_str("\nIn this zip:\n");
    for part in gathered.texts.iter().chain(&files) {
        match part {
            ReportPart::Cut {
                name,
                head,
                tail,
                end,
                ..
            } => text.push_str(&format!(
                "  {name} - cut to its first {} and its last {} of {}\n",
                megabytes(*head),
                megabytes(end - tail),
                megabytes(*end)
            )),
            _ => text.push_str(&format!("  {}\n", part.name())),
        }
    }
    if !gathered.documents_found {
        text.push_str(
            "  (The Civilization 5 Documents folder was not found, so there are no logs \
             or saves.)\n",
        );
    }
    let why_left = match destination {
        Destination::GitHub => "no room",
        Destination::FileHost => "only what a bug report needs went in",
    };
    if destination == Destination::FileHost {
        text.push_str(&format!(
            "  (Made for a file host: what a bug report needs did not fit in {} even with every \
             long log cut to {} KB, so this zip holds only that, each long log cut to {} at \
             most.)\n",
            megabytes(BUG_REPORT_LIMIT),
            // In kilobytes: rounded up to a tenth of a megabyte it would read 0.3.
            SMALLEST_KEEP / 1000,
            megabytes(LONGEST_KEEP)
        ));
    } else if !left.is_empty() {
        text.push_str(
            "  (What a bug report needs went in first, then the other logs newest first, each \
             where it still fits.)\n",
        );
    }
    for skipped in &gathered.too_large {
        text.push_str(&format!("  left out: {skipped}\n"));
    }
    for unit in left {
        let size = unit.files.iter().map(|file| file.size).sum();
        text.push_str(&match unit.files.len() {
            1 => format!("  left out: {} ({}, {why_left})\n", unit.label, megabytes(size)),
            count => format!(
                "  left out: {} ({count} files, {}, {why_left})\n",
                unit.label,
                megabytes(size)
            ),
        });
    }
    for (name, reason) in &gathered.unreadable {
        text.push_str(&format!("  left out: {name} (could not be read: {reason})\n"));
    }

    let mut parts = vec![ReportPart::Text {
        name: "report.txt".to_owned(),
        text,
    }];
    parts.extend(gathered.texts.iter().cloned());
    let texts: u64 = parts
        .iter()
        .map(|part| match part {
            ReportPart::Text { text, .. } => MEMBER_COST + text.len() as u64 / TEXT_SHRINKS,
            _ => 0,
        })
        .sum();
    parts.extend(files);
    (parts, texts)
}

/// The top of `report.txt`: where the report goes, and for a file host, how.
fn where_it_goes(destination: Destination) -> String {
    let places = format!(
        "- a problem with the launcher - installing, building the modpack, or mods that behave \
         otherwise than without the launcher - at\n  {LAUNCHER_ISSUES_URL}\n\
         - a bug in Vox Populi itself at\n  {VP_ISSUES_URL}\n"
    );
    match destination {
        Destination::GitHub => format!(
            "Vox Populi bug report\n\
             Attach this zip to a new issue, and describe there what happened and how to make \
             it happen again:\n{places}\n"
        ),
        Destination::FileHost => format!(
            "Vox Populi bug report\n\
             This zip is too large to attach on GitHub: what a bug report needs is over {} by \
             itself. Make a new issue without it, and describe there what happened and how to \
             make it happen again:\n{places}\
             Then upload this zip to a file host such as Google Drive or Dropbox, and send its \
             link in a private message on the CivFanatics forums to the developer who \
             answers.\n\n",
            megabytes(BUG_REPORT_LIMIT)
        ),
    }
}

/// `file` as it goes in at `keep`: whole, or the start and end of a long text.
fn part(file: &Candidate, keep: u64) -> ReportPart {
    if is_text(&file.name) && file.size > keep {
        cut(file, keep)
    } else {
        ReportPart::File {
            name: file.name.clone(),
            path: file.path.clone(),
        }
    }
}

/// What `file` is expected to deflate to at `keep`, with the headers of its member.
fn expected(file: &Candidate, keep: u64) -> u64 {
    MEMBER_COST
        + if is_text(&file.name) {
            file.size.min(keep) / TEXT_SHRINKS
        } else if PACKED_EXTENSIONS
            .iter()
            .any(|extension| has_extension(Path::new(&file.name), extension))
        {
            file.size
        } else {
            file.size / OTHER_SHRINKS
        }
}

/// A long text cut to `keep` bytes: its first quarter and its last three quarters, each ending
/// or starting between two lines where a line ends near the cut, and a line between them that
/// says how much is left out - in the line endings of the file.
fn cut(file: &Candidate, keep: u64) -> ReportPart {
    let wanted_head = keep / 4;
    let wanted_tail = file.size.saturating_sub(keep - wanted_head);
    let (head, ending, between_lines) = match line_end_before(&file.path, wanted_head) {
        Some((head, ending)) => (head, ending, true),
        None => (wanted_head, "\n", false),
    };
    let tail = line_start_after(&file.path, wanted_tail)
        .filter(|&tail| tail < file.size)
        .unwrap_or(wanted_tail);
    let lead = if between_lines { "" } else { ending };
    ReportPart::Cut {
        name: file.name.clone(),
        path: file.path.clone(),
        head,
        tail,
        end: file.size,
        note: format!(
            "{lead}[Vox Populi Launcher: {} bytes left out here, to keep the bug report small. \
             Above is the start of the file, below its end.]{ending}",
            tail - head
        ),
    }
}

/// Just after the last line end at or before `at`, and the line ending it is.
fn line_end_before(path: &Path, at: u64) -> Option<(u64, &'static str)> {
    let from = at.saturating_sub(LINE_SEARCH);
    let window = read_at(path, from, at - from)?;
    let found = window.iter().rposition(|&byte| byte == b'\n')?;
    let crlf = found
        .checked_sub(1)
        .and_then(|before| window.get(before))
        .is_some_and(|&byte| byte == b'\r');
    Some((from + found as u64 + 1, if crlf { "\r\n" } else { "\n" }))
}

/// Just after the first line end at or after `at`: the start of the next whole line.
fn line_start_after(path: &Path, at: u64) -> Option<u64> {
    let window = read_at(path, at, LINE_SEARCH)?;
    let found = window.iter().position(|&byte| byte == b'\n')?;
    Some(at + found as u64 + 1)
}

fn read_at(path: &Path, from: u64, length: u64) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut window = Vec::new();
    file.take(length).read_to_end(&mut window).ok()?;
    Some(window)
}

fn is_text(name: &str) -> bool {
    TEXT_EXTENSIONS
        .iter()
        .any(|extension| has_extension(Path::new(name), extension))
}

fn is_key(name: &str) -> bool {
    KEY_TEXTS.iter().any(|key| key.eq_ignore_ascii_case(name))
}

/// Whether a log directly in Logs is one of an earlier session, put aside under a name with the
/// time in it: the 64-bit patch keeps the `shell_composite.log` of each session as
/// `shell_composite.20261219-104759.log`. A part of the name between dots that is a date - at
/// least eight digits, with `-` or `_` between them - marks one.
fn rotated(name: &str) -> bool {
    let mut parts: Vec<&str> = name.rsplit('/').next().unwrap_or(name).split('.').skip(1).collect();
    parts.pop();
    parts.iter().any(|part| {
        part.chars()
            .all(|letter| letter.is_ascii_digit() || letter == '-' || letter == '_')
            && part.chars().filter(char::is_ascii_digit).count() >= 8
    })
}

/// The newest folder in `folder`, of the runs or the crash records of the 64-bit patch: the
/// one whose name sorts last, since each is named by the time it began
/// (`20261220-214345-300-1`, `20261220-145011`).
fn newest_folder(folder: &Path) -> Option<String> {
    folders_in(folder)
        .iter()
        .filter_map(|inner| inner.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .max()
}

fn folders_in(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

fn unit(label: String, files: Vec<Candidate>) -> Unit {
    let newest = files.iter().filter_map(|file| modified(&file.path)).max();
    Unit {
        label,
        files,
        newest,
    }
}

/// A size as a report and the page say it: decimal megabytes, as GitHub counts its limit, to
/// one decimal, rounded up - a report a byte over the limit never reads as the limit itself.
pub fn megabytes(bytes: u64) -> String {
    let tenths = bytes.div_ceil(100_000);
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// The Mods table as `mods-table.txt` shows it, one row a line, or why it is not there.
fn mods_table_text(
    exists: bool,
    table: Result<Option<Vec<ModsTableRow>>, BoundaryError>,
) -> String {
    let mut text = String::from(
        "The Mods table in the mods database of the game, cache/Civ5ModsDatabase.db, as it \
         was when this report was made.\nEnabled 1 is a mod ticked in the Mods menu. The game \
         reads the files of the ticked mods in RowID order, and of two files with one name it \
         uses the one from the later mod.\n\n",
    );
    match table {
        Ok(Some(rows)) => {
            text.push_str(&format!(
                "{:<6} {:<7} {:<7} {:<36}  {}\n",
                "RowID", "Enabled", "Version", "ModID", "Name - folder"
            ));
            for row in rows {
                let folder = row
                    .modinfo
                    .as_deref()
                    .map(|modinfo| format!(" - {}", folder_of(modinfo)))
                    .unwrap_or_default();
                text.push_str(&format!(
                    "{:<6} {:<7} {:<7} {:<36}  {}{folder}\n",
                    row.row_id,
                    row.enabled.map_or_else(|| "-".to_owned(), |enabled| enabled.to_string()),
                    row.version.as_deref().unwrap_or("-"),
                    row.id,
                    row.name.as_deref().unwrap_or("(no name)"),
                ));
            }
        }
        Ok(None) if exists => text.push_str("It cannot be read here.\n"),
        Ok(None) => text.push_str("There is no such file: the game writes it when it starts.\n"),
        Err(error) => text.push_str(&format!("It could not be read: {}\n", error.detail())),
    }
    text
}

/// The folder of the `.modinfo` of a mod as the game wrote its path, from inside MODS where it
/// is in MODS: `Quest Log (v 2.9)`, `Assets\DLC\DLC_01\Scenarios\Mongol Scenario`.
fn folder_of(modinfo: &str) -> &str {
    let folder = modinfo.rsplit_once('\\').map_or("", |(folder, _)| folder);
    match folder.to_ascii_lowercase().find("\\mods\\") {
        Some(at) => folder.get(at + "\\mods\\".len()..).unwrap_or(folder),
        None => folder,
    }
}

impl Core {
    /// The first three answers of the template in its own words, and the rest of what the
    /// installer knows about the install.
    fn report_text(&self, folders: &GameFolders, about: &str) -> String {
        let mut text = about.trim_end().to_owned();
        text.push_str("\n\n");
        match crate::deployed::recorded(&self.work_dir, folders) {
            Some(installed) => {
                let community = installed.flavor.includes_community_patch();
                text.push_str(&format!(
                    "1. Mod version: {}\n",
                    if community {
                        installed.source.version_label()
                    } else {
                        "none (no Community Patch)".to_owned()
                    }
                ));
                text.push_str(&format!(
                    "2. Installed Components: {}\n",
                    components(installed.flavor, installed.forty_three_civs)
                ));
                text.push_str(&format!(
                    "   Installed as: {}\n",
                    match installed.install_mode {
                        InstallMode::Mods => "mods, ticked in the Mods menu",
                        InstallMode::Modpack => "a modpack, loaded at startup",
                    }
                ));
                text.push_str(&format!(
                    "   64-bit patch: {}\n",
                    match crate::deployed::patch64_on_disk(folders) {
                        Patch64Choice::ThirtyTwoBit => "no (32-bit)".to_owned(),
                        Patch64Choice::SixtyFourBit { release } if release.is_empty() =>
                            "yes".to_owned(),
                        Patch64Choice::SixtyFourBit { release } => format!("yes, {release}"),
                    }
                ));
                text.push_str(&format!(
                    "   LuaJIT: {}\n",
                    if installed.luajit == crate::LuaJitEngine::LuaJit { "yes" } else { "no" }
                ));
                if installed.install_mode == InstallMode::Modpack
                    && !installed.extra_mods.is_empty()
                {
                    text.push_str("   Other mods in the modpack:\n");
                    for name in &installed.extra_mods {
                        text.push_str(&format!("     {name}\n"));
                    }
                }
            }
            None => text.push_str(
                "1. Mod version: not installed by the launcher, or the record is gone\n",
            ),
        }
        text.push_str("3. Additional mods (the MODS folder):\n");
        let mut names: Vec<String> = std::fs::read_dir(&folders.mods)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.path().is_dir())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    // Hidden folders are no mods: a tool's, the system's.
                    .filter(|name| !name.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        names.sort_by_key(|name| name.to_lowercase());
        if names.is_empty() {
            text.push_str("   none\n");
        }
        for name in names {
            text.push_str(&format!("   {name}\n"));
        }
        text.push_str(&format!(
            "\nLogging for bug reports: {}\n",
            match bug_logging(folders) {
                Some(true) => "on",
                Some(false) => "off - the logs may not show the bug",
                None => "unknown (no config.ini)",
            }
        ));
        text
    }
}

/// The template's "Installed Components", word for word.
fn components(flavor: Flavor, forty_three: FortyThreeCivs) -> String {
    let base = match flavor {
        Flavor::VoxPopuli {
            eui: crate::Eui::Enabled,
        } => "Vox Populi with EUI",
        Flavor::VoxPopuli {
            eui: crate::Eui::Disabled,
        } => "Vox Populi Non-EUI",
        Flavor::CommunityPatch => "Community Patch only",
        Flavor::OwnModsOnly => return "none - only other mods, in a modpack".to_owned(),
    };
    if forty_three == FortyThreeCivs::Enabled {
        format!("{base} (43 Civ version)")
    } else {
        base.to_owned()
    }
}

/// The game's crash dumps in `crashlogs`, newest first.
pub fn crashes(folders: &GameFolders) -> Vec<Crash> {
    let mut found: Vec<Crash> = std::fs::read_dir(folders.game_root.join("crashlogs"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| has_extension(path, "dmp"))
                .filter_map(|path| {
                    Some(Crash {
                        dump: path.file_name()?.to_string_lossy().into_owned(),
                        when: modified(&path)?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort_by_key(|crash| std::cmp::Reverse(crash.when));
    found
}

/// Whether the game logs as Vox Populi asks for a bug report: every one of its settings 1.
/// `None` without a `config.ini` - the game writes it the first time it runs.
pub fn bug_logging(folders: &GameFolders) -> Option<bool> {
    let text = std::fs::read_to_string(folders.documents_root()?.join("config.ini")).ok()?;
    Some(
        LOGGING_SETTINGS
            .iter()
            .all(|setting| setting_value(&text, setting).as_deref() == Some("1")),
    )
}

/// Turn the logging for bug reports on or off; on also autosaves every turn, so there is
/// always a save from the turn before. Off leaves the autosaves as they are: they are the
/// player's choice in the game's options as much as ours. Not while the game runs, which
/// writes its settings back when it closes.
pub fn set_bug_logging(folders: &GameFolders, on: bool) -> Result<(), String> {
    let documents = folders
        .documents_root()
        .ok_or("The Civilization 5 Documents folder was not found.")?;
    let config = documents.join("config.ini");
    let text = std::fs::read_to_string(&config)
        .map_err(|_| "Start the game once first: it writes its settings the first time.")?;
    let value = if on { "1" } else { "0" };
    let mut changed = text;
    for setting in LOGGING_SETTINGS {
        changed = with_setting(&changed, setting, value);
    }
    write_through(&config, &changed)?;
    if on {
        let user = documents.join("UserSettings.ini");
        if let Ok(text) = std::fs::read_to_string(&user) {
            write_through(&user, &with_setting(&text, "TurnsBetweenAutosave", "1"))?;
        }
    }
    Ok(())
}

fn write_through(path: &Path, text: &str) -> Result<(), String> {
    let partial = path.with_extension("ini.partial");
    std::fs::write(&partial, text)
        .and_then(|()| std::fs::rename(&partial, path))
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
}

/// The value of `name = value` in an ini text, the first line that sets it.
pub(crate) fn setting_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == name).then(|| value.trim().to_owned())
    })
}

/// The ini text with `name` set to `value`: every line that sets it, in place, its line endings
/// as they were; appended when no line does.
fn with_setting(text: &str, name: &str, value: &str) -> String {
    let crlf = text.contains("\r\n");
    let mut found = false;
    let mut out: Vec<String> = text
        .split('\n')
        .map(|line| {
            let bare = line.strip_suffix('\r').unwrap_or(line);
            match bare.split_once('=') {
                Some((key, _)) if key.trim() == name && !bare.trim_start().starts_with(';') => {
                    found = true;
                    let ending = if line.ends_with('\r') { "\r" } else { "" };
                    format!("{name} = {value}{ending}")
                }
                _ => line.to_owned(),
            }
        })
        .collect();
    if !found {
        if out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        out.push(format!("{name} = {value}{}", if crlf { "\r" } else { "" }));
        out.push(String::new());
    }
    out.join("\n")
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

fn slashed(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every file under `folder`, in name order, folders after the files beside them.
fn files_under(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|path| path.is_dir());
    let mut all = files;
    for inner in folders {
        all.extend(files_under(&inner));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_changed_in_place_and_added_when_missing() {
        let text = "; Enable AI logging\r\nAILog = 0\r\n;AILog = 0\r\nOther = 3\r\n";
        let changed = with_setting(text, "AILog", "1");
        assert_eq!(changed, "; Enable AI logging\r\nAILog = 1\r\n;AILog = 0\r\nOther = 3\r\n");
        let added = with_setting("A = 1\n", "B", "1");
        assert_eq!(added, "A = 1\nB = 1\n");
        assert_eq!(setting_value(&changed, "AILog").as_deref(), Some("1"));
    }

    #[test]
    fn the_components_are_said_as_the_template_says_them() {
        assert_eq!(
            components(
                Flavor::VoxPopuli {
                    eui: crate::Eui::Enabled
                },
                FortyThreeCivs::Enabled
            ),
            "Vox Populi with EUI (43 Civ version)"
        );
        assert_eq!(
            components(Flavor::CommunityPatch, FortyThreeCivs::Disabled),
            "Community Patch only"
        );
    }
}
