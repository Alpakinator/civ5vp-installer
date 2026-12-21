//! A bug report (ADR-0037): everything an issue needs that lies on the player's machine,
//! gathered in one place - and the game's logging, which has to be on before the bug for the
//! logs to say anything.
//!
//! The Core decides what goes in and reads nothing but what it lists; the shell packs it. A
//! report has to fit GitHub, which takes no attached file over 25 MB, while a player's Logs
//! folder can hold far more: the owner's held 649 MB in 270 files (2026-12-21), most of it the
//! 64-bit patch's logs of earlier sessions, and two reports made from it, of 98 and 110 MB,
//! could not be attached. So what a report needs goes in first, a long log goes in as its start
//! and its end, the rest goes in newest first while there is room, and a zip that still comes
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
const LARGEST_FILE: u64 = 512 * 1024 * 1024;

/// How long a text may be and still go in whole, the longest first: a report takes the first
/// at which what it needs fits. A longer text keeps that many bytes, a quarter from its start
/// and three quarters from its end - the start shows what failed to load, the end the bug -
/// with a line between that says how much is left out. The longest keeps a test game's logs
/// whole with the logging for bug reports on: Lua.log was 0.5 to 5.8 MB and Database.log 55 to
/// 113 KB on the owner's machine (2026-12-21), while the 64-bit patch's render.log reached
/// 224 MB.
const KEEPS: [u64; 6] = [8 << 20, 4 << 20, 2 << 20, 1 << 20, 512 << 10, 256 << 10];
/// The least a long text keeps: a report whose needs do not fit at this cannot be made smaller.
const SMALLEST_KEEP: u64 = KEEPS[KEEPS.len() - 1];
/// What a text is expected to deflate to: a fifth. Measured on the owner's logs (2026-12-21):
/// render.log and shell_composite.log came out 8 to 9 times smaller, server.log and vpproxy.log
/// 5 to 6, the small logs and the `.tsv` tables 4 to 7.
const TEXT_SHRINKS: u64 = 5;
/// What another file is expected to deflate to: a third. A crash dump came out 9.6 times
/// smaller, the 64-bit patch's database snapshots 5.8, its `.bin` traces 3.3.
const OTHER_SHRINKS: u64 = 3;
/// What a zip member costs besides its data: two headers, and its name in each.
const MEMBER_COST: u64 = 256;
/// Kept for what is written after the files are chosen - `report.txt`, the Mods table - and the
/// zip's directory.
const TEXTS_ROOM: u64 = 64 * 1024;
/// How many times a report is made at most. The second time takes the first one's measure, so
/// a third is rare.
const ATTEMPTS: usize = 6;
/// How far before or after a cut a line end is looked for, to cut between lines.
const LINE_SEARCH: u64 = 64 * 1024;

/// Files that are text: a long one is cut to its start and end.
const TEXT_EXTENSIONS: [&str; 12] = [
    "log", "txt", "csv", "tsv", "ini", "xml", "lua", "sql", "cfg", "json", "html", "md",
];
/// Files already packed, which deflate gains nothing on: a save came out at 93 % of its size.
const PACKED_EXTENSIONS: [&str; 10] =
    ["civ5save", "zip", "7z", "gz", "png", "jpg", "jpeg", "dds", "ogg", "mp3"];

/// One thing in a report: a file as it lies, a long text file's start and end, or a text made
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

/// What the shell's packing of a report came to: the zip's size, measured on the disk once it
/// is written, and each part that could not be read, with why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Packed {
    pub size: u64,
    pub unreadable: Vec<String>,
}

/// A report made: how large it came out, and whether GitHub takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedReport {
    /// In bytes, measured on the disk.
    pub size: u64,
    /// Whether it is at most the limit it was made for. It is not only when what a report
    /// needs is larger than that by itself: it then holds nothing else, and has to be sent
    /// another way.
    pub fits: bool,
    /// Each part that could not be read, with why: a log the game holds open on Windows.
    pub unreadable: Vec<String>,
    /// How many times it was made: more than once when the first came out too large.
    pub attempts: usize,
}

/// Every file the game left behind for a crash, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    /// The dump's file name: what a crash already seen is remembered by.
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

/// Files that go in together or not at all: an earlier session's log, or a run of the 64-bit
/// patch, whose logs say something only beside each other.
struct Unit {
    /// What `report.txt` calls it when it is left out: the file, or the run's folder.
    label: String,
    files: Vec<Candidate>,
    /// When its newest file was written: the rest goes in newest first.
    newest: Option<SystemTime>,
}

/// Everything a report could hold, looked for once for every size it is made at.
struct Gathered {
    /// `report.txt` up to its list of what is in the zip.
    header: String,
    /// What a report needs, in the order it goes in: always in, a long text cut.
    needed: Vec<Candidate>,
    /// The texts made for the report: the Mods table.
    texts: Vec<ReportPart>,
    /// The rest, newest first: in while there is room.
    rest: Vec<Unit>,
    /// What no report could hold, named in `report.txt`.
    too_large: Vec<String>,
    documents_found: bool,
}

/// A report at one budget: its parts, and what they are expected to deflate to.
struct Planned {
    parts: Vec<ReportPart>,
    expected: u64,
    /// Nothing is left to take out: only what a report needs, the long texts at their least.
    smallest: bool,
}

impl Core {
    /// The game's newest crash, when it is recent and the player has not been told of it.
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

    /// What a report holds when it is to deflate to about `budget` bytes, `report.txt` first.
    /// `about` is the shell's part of it - the installer's version, the system - and
    /// `installer_log` its log.
    ///
    /// What a report needs is always in: `report.txt`, the Mods table of the game's mods
    /// database, the game's current logs (the files directly in Logs, not an earlier session's
    /// kept under a time stamp), the newest run of the 64-bit patch, `config.ini`,
    /// `UserSettings.ini`, `VP64Options.ini`, the crash logs and newest dumps, the newest saves,
    /// and the installer's record and log. A long text among them is cut the less, the more
    /// room there is. The rest goes in newest first, each piece where it still fits.
    pub fn bug_report(
        &self,
        folders: &GameFolders,
        about: &str,
        installer_log: Option<&Path>,
        budget: u64,
    ) -> Vec<ReportPart> {
        plan(&self.gather(folders, about, installer_log), budget).parts
    }

    /// Make a report with `pack`, which writes the parts it is given into one zip, replacing
    /// the one before, and measures it. One that comes out over `limit` bytes is made again
    /// with less - by the first one's measure of how well the files deflate - until it fits,
    /// or holds only what a report needs.
    pub fn pack_bug_report(
        &self,
        folders: &GameFolders,
        about: &str,
        installer_log: Option<&Path>,
        limit: u64,
        pack: &mut dyn FnMut(&[ReportPart]) -> Result<Packed, String>,
    ) -> Result<PackedReport, String> {
        let gathered = self.gather(folders, about, installer_log);
        let mut budget = limit;
        let mut attempts = 0;
        loop {
            attempts += 1;
            let planned = plan(&gathered, budget);
            let packed = pack(&planned.parts)?;
            if packed.size <= limit || planned.smallest || attempts >= ATTEMPTS {
                return Ok(PackedReport {
                    size: packed.size,
                    fits: packed.size <= limit,
                    unreadable: packed.unreadable,
                    attempts,
                });
            }
            // What was expected, scaled by how far over the measure came out, and a little
            // under that: the files deflate about as well the next time.
            let scaled = u128::from(planned.expected) * u128::from(limit) * 95
                / (u128::from(packed.size) * 100);
            budget = u64::try_from(scaled)
                .unwrap_or(u64::MAX)
                .min(budget / 100 * 95);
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
            let newest_run = newest_run(&run_folder);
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
            header: self.report_text(folders, about),
            needed,
            texts,
            rest,
            too_large,
            documents_found: documents.is_some(),
        }
    }
}

/// What `gathered` comes to at `budget`: what a report needs, its long texts cut at the longest
/// length at which all of it fits - at the least, when none does - then each of the rest, newest
/// first, that still fits.
fn plan(gathered: &Gathered, budget: u64) -> Planned {
    let room = budget.saturating_sub(TEXTS_ROOM);
    let needs = |keep: u64| -> u64 {
        gathered.needed.iter().map(|file| expected(file, keep)).sum()
    };
    let keep = KEEPS
        .into_iter()
        .find(|&keep| needs(keep) <= room)
        .unwrap_or(SMALLEST_KEEP);
    let mut used = needs(keep);
    let mut taken = Vec::new();
    let mut no_room = Vec::new();
    for unit in &gathered.rest {
        let cost: u64 = unit.files.iter().map(|file| expected(file, keep)).sum();
        if used + cost <= room {
            used += cost;
            taken.push(unit);
        } else {
            let size = unit.files.iter().map(|file| file.size).sum();
            no_room.push(match unit.files.len() {
                1 => format!("{} ({}, no room)", unit.label, megabytes(size)),
                count => format!("{} ({count} files, {}, no room)", unit.label, megabytes(size)),
            });
        }
    }
    let files: Vec<ReportPart> = gathered
        .needed
        .iter()
        .chain(taken.iter().flat_map(|unit| &unit.files))
        .map(|file| part(file, keep))
        .collect();

    let mut text = gathered.header.clone();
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
    if !no_room.is_empty() {
        text.push_str(
            "  (What a bug report needs went in first, then the other logs newest first while \
             the report stayed small enough to attach on GitHub.)\n",
        );
    }
    for skipped in gathered.too_large.iter().chain(&no_room) {
        text.push_str(&format!("  left out: {skipped}\n"));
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
    Planned {
        parts,
        expected: used + texts,
        smallest: keep == SMALLEST_KEEP && taken.is_empty(),
    }
}

/// `file` as it goes in at `keep`: whole, or a long text's start and end.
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

/// What `file` is expected to deflate to at `keep`, its member's headers with it.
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
/// says how much is left out - in the file's own line endings.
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
            "{lead}[Vox Populi Launcher: {} bytes left out here, to keep the bug report small \
             enough to attach on GitHub. Above is the start of the file, below its end.]{ending}",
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

/// Whether a log directly in Logs is an earlier session's, put aside under a name with the time
/// in it: the 64-bit patch keeps each session's `shell_composite.log` as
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

/// The 64-bit patch's newest run in `run_folder`: the folder whose name sorts last, since each
/// is named by the time the run began (`20261220-214345-300-1`).
fn newest_run(run_folder: &Path) -> Option<String> {
    std::fs::read_dir(run_folder)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .max()
}

fn unit(label: String, files: Vec<Candidate>) -> Unit {
    let newest = files.iter().filter_map(|file| modified(&file.path)).max();
    Unit {
        label,
        files,
        newest,
    }
}

/// A size as a report says it: megabytes to one decimal.
fn megabytes(bytes: u64) -> String {
    let tenths = (u128::from(bytes) * 10 + (1 << 19)) >> 20;
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// The Mods table as `mods-table.txt` shows it, one row a line, or why it is not there.
fn mods_table_text(
    exists: bool,
    table: Result<Option<Vec<ModsTableRow>>, BoundaryError>,
) -> String {
    let mut text = String::from(
        "The Mods table of the game's mods database, cache/Civ5ModsDatabase.db, as it was when \
         this report was made.\nEnabled 1 is a mod ticked in the Mods menu. The game reads the \
         ticked mods' files in RowID order, and of two files with one name it uses the later \
         mod's.\n\n",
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
        Err(error) => text.push_str(&format!(
            "It could not be read: {} ({})\n",
            error.message(),
            error.detail()
        )),
    }
    text
}

/// The folder of a mod's `.modinfo` as the game wrote its path, from inside MODS where it is in
/// MODS: `Quest Log (v 2.9)`, `Assets\DLC\DLC_01\Scenarios\Mongol Scenario`.
fn folder_of(modinfo: &str) -> &str {
    let folder = modinfo.rsplit_once('\\').map_or("", |(folder, _)| folder);
    match folder.to_ascii_lowercase().find("\\mods\\") {
        Some(at) => folder.get(at + "\\mods\\".len()..).unwrap_or(folder),
        None => folder,
    }
}

impl Core {
    /// Where the report goes, the template's first three answers in its own words, and the
    /// rest of what the installer knows about the install.
    fn report_text(&self, folders: &GameFolders, about: &str) -> String {
        let mut text = format!(
            "Vox Populi bug report\n\
             Attach this zip to a new issue, and describe there what happened and how to make \
             it happen again:\n\
             - a problem with the launcher - installing, building the modpack, or mods that \
             behave otherwise than without the launcher - at\n  {LAUNCHER_ISSUES_URL}\n\
             - a bug in Vox Populi itself at\n  {VP_ISSUES_URL}\n\n"
        );
        text.push_str(about.trim_end());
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
