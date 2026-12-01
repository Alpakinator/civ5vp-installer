//! Whether the game built the same databases at its last two starts (a request from the
//! thread, 2026-12-01: if a corrupted cache is why a modpack is unstable, this shows it).
//!
//! The game writes `cache/Civ5CoreDatabase.db` and `cache/Civ5DebugDatabase.db` afresh at every
//! start. With the same install and the same mods loaded, two starts should leave the same
//! two files. So what a start left is noted - each file's checksum, and a digest of every
//! table in it - whenever the installer sees that the files are newer than the last note: when
//! the game closes, and when the installer opens. The two newest notes are kept, in the Core's
//! work directory, and Check holds the newer against the older.
//!
//! A start counts only for the install that is in the game now: an install clears the cache,
//! and a note older than the install's own record is of another install's databases.

use std::path::{Path, PathBuf};

use crate::claimed::GameFolders;
use crate::install::Core;

/// The two databases held against the start before, as the game names them in its cache.
pub const CHECKED_DATABASES: [&str; 2] = ["Civ5CoreDatabase.db", "Civ5DebugDatabase.db"];

const RECORD_FILE_NAME: &str = "cache-starts.txt";

/// How many starts the game's cache can be compared over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheStarts {
    /// The cache folder holds neither database: the game has not been started since the last
    /// install, which empties it - or never.
    NoCache,
    /// One start of this install is noted: nothing to hold it against yet.
    One,
    /// Two: the newest can be held against the one before.
    Two,
}

/// How one database stands against the same one from the start before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseVerdict {
    /// The same file, byte for byte.
    Same,
    /// Another file holding the same tables with the same rows.
    SameData,
    /// Not the same: the tables whose rows or shape differ, sorted - none named when the
    /// tables could not be read at one of the two starts.
    Different { tables: Vec<String> },
    /// It is not a database SQLite can read: why.
    Unreadable(String),
}

/// One database of [`CHECKED_DATABASES`] against the start before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseComparison {
    pub file: String,
    pub verdict: DatabaseVerdict,
}

/// What Check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheComparison {
    /// Fewer than two starts to compare: which.
    NotYet(CacheStarts),
    /// The newest start against the one before, one line a database.
    Compared(Vec<DatabaseComparison>),
}

impl CacheComparison {
    /// Both databases as they were the start before - the same data, at least.
    pub fn is_same(&self) -> bool {
        matches!(self, Self::Compared(files) if files.iter().all(|file| {
            matches!(file.verdict, DatabaseVerdict::Same | DatabaseVerdict::SameData)
        }))
    }
}

/// One database as a start left it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct FileNote {
    file: String,
    sha256: String,
    /// Each table's name and the digest of its shape and rows, sorted by name. Empty when the
    /// tables could not be read.
    tables: Vec<(String, String)>,
    unreadable: Option<String>,
}

/// What one start left: when, by the files' own times, and the files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct StartNote {
    /// Each file's length and time, in one line: another start writes another.
    stamp: String,
    /// The newest of the files' times, in nanoseconds since 1970.
    written: u128,
    files: Vec<FileNote>,
}

fn nanos(time: std::io::Result<std::time::SystemTime>) -> Option<u128> {
    time.ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|since| since.as_nanos())
}

/// The databases in `cache` now: their paths, the stamp of this start and when it wrote them.
/// `None` unless both are there.
fn in_the_cache(cache: &Path) -> Option<(Vec<PathBuf>, String, u128)> {
    let mut paths = Vec::new();
    let mut stamp = String::new();
    let mut written = 0;
    for name in CHECKED_DATABASES {
        let path = cache.join(name);
        let metadata = std::fs::metadata(&path).ok().filter(|metadata| metadata.len() > 0)?;
        let at = nanos(metadata.modified())?;
        stamp.push_str(&format!("{name}:{}:{at};", metadata.len()));
        written = written.max(at);
        paths.push(path);
    }
    Some((paths, stamp, written))
}

fn record_text(notes: &[StartNote]) -> String {
    let mut text = String::new();
    for note in notes {
        text.push_str(&format!("start\t{}\t{}\n", note.written, note.stamp));
        for file in &note.files {
            text.push_str(&format!("file\t{}\t{}\n", file.sha256, file.file));
            if let Some(why) = &file.unreadable {
                text.push_str(&format!("unreadable\t{}\n", why.replace(['\r', '\n', '\t'], " ")));
            }
            for (table, digest) in &file.tables {
                text.push_str(&format!("table\t{digest}\t{table}\n"));
            }
        }
    }
    text
}

/// Read leniently: a line that is not understood is skipped, and a file that is not there
/// is no notes.
fn parse_record(text: &str) -> Vec<StartNote> {
    let mut notes: Vec<StartNote> = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (kind, first, second) = (parts.next(), parts.next(), parts.next());
        match (kind, first, second) {
            (Some("start"), Some(written), Some(stamp)) => notes.push(StartNote {
                stamp: stamp.to_owned(),
                written: written.parse().unwrap_or(0),
                files: Vec::new(),
            }),
            (Some("file"), Some(sha256), Some(file)) => {
                if let Some(note) = notes.last_mut() {
                    note.files.push(FileNote {
                        file: file.to_owned(),
                        sha256: sha256.to_owned(),
                        ..FileNote::default()
                    });
                }
            }
            (Some("unreadable"), Some(why), _) => {
                if let Some(file) = notes.last_mut().and_then(|note| note.files.last_mut()) {
                    file.unreadable = Some(why.to_owned());
                }
            }
            (Some("table"), Some(digest), Some(table)) => {
                if let Some(file) = notes.last_mut().and_then(|note| note.files.last_mut()) {
                    file.tables.push((table.to_owned(), digest.to_owned()));
                }
            }
            _ => {}
        }
    }
    notes
}

fn compare(newer: &FileNote, older: &FileNote) -> DatabaseVerdict {
    if let Some(why) = &newer.unreadable {
        return DatabaseVerdict::Unreadable(why.clone());
    }
    if newer.sha256 == older.sha256 {
        return DatabaseVerdict::Same;
    }
    if newer.tables.is_empty() || older.tables.is_empty() {
        return DatabaseVerdict::Different { tables: Vec::new() };
    }
    let digest_in = |note: &FileNote, table: &str| {
        note.tables
            .iter()
            .find(|(name, _)| name == table)
            .map(|(_, digest)| digest.clone())
    };
    let mut tables: Vec<String> = newer
        .tables
        .iter()
        .chain(&older.tables)
        .map(|(name, _)| name.clone())
        .filter(|name| digest_in(newer, name) != digest_in(older, name))
        .collect();
    tables.sort();
    tables.dedup();
    if tables.is_empty() {
        DatabaseVerdict::SameData
    } else {
        DatabaseVerdict::Different { tables }
    }
}

impl Core {
    fn cache_record(&self) -> PathBuf {
        self.work_dir.join(RECORD_FILE_NAME)
    }

    /// The notes of the starts that are of the install in the game now, newest first: at most
    /// two.
    fn starts_of_this_install(&self) -> Vec<StartNote> {
        let installed = nanos(
            std::fs::metadata(crate::deployed::record_path(&self.work_dir))
                .and_then(|metadata| metadata.modified()),
        );
        let text = std::fs::read_to_string(self.cache_record()).unwrap_or_default();
        parse_record(&text)
            .into_iter()
            .filter(|note| installed.is_none_or(|installed| note.written > installed))
            .collect()
    }

    /// Note what the game's last start left in its cache, if that is not noted yet, and say
    /// how many starts of this install there are to compare. Reads the two databases when it
    /// notes them, and only then; never called while the game runs, which is writing them.
    pub fn note_game_cache(&self, folders: &GameFolders) -> CacheStarts {
        let Some((paths, stamp, written)) = folders.cache().and_then(|cache| in_the_cache(&cache))
        else {
            return CacheStarts::NoCache;
        };
        let text = std::fs::read_to_string(self.cache_record()).unwrap_or_default();
        let mut notes = parse_record(&text);
        if notes.first().is_none_or(|newest| newest.stamp != stamp) {
            let files = paths
                .iter()
                .zip(CHECKED_DATABASES)
                .map(|(path, name)| {
                    let (tables, unreadable) = match self.modpack_assembler.table_digests(path) {
                        Ok(tables) => (tables, None),
                        Err(error) => (Vec::new(), Some(error.detail().to_owned())),
                    };
                    FileNote {
                        file: name.to_owned(),
                        sha256: crate::sha256::sha256_hex_of_file(path).unwrap_or_default(),
                        tables,
                        unreadable,
                    }
                })
                .collect();
            notes.insert(
                0,
                StartNote {
                    stamp,
                    written,
                    files,
                },
            );
            notes.truncate(2);
            let _ = std::fs::create_dir_all(&self.work_dir);
            let _ = std::fs::write(self.cache_record(), record_text(&notes));
        }
        match self.starts_of_this_install().len() {
            0 | 1 => CacheStarts::One,
            _ => CacheStarts::Two,
        }
    }

    /// Hold what the game's last start left in its cache against the start before.
    pub fn compare_game_cache(&self, folders: &GameFolders) -> CacheComparison {
        let starts = self.note_game_cache(folders);
        let notes = self.starts_of_this_install();
        let (Some(newer), Some(older)) = (notes.first(), notes.get(1)) else {
            return CacheComparison::NotYet(starts);
        };
        CacheComparison::Compared(
            newer
                .files
                .iter()
                .map(|file| DatabaseComparison {
                    file: file.file.clone(),
                    verdict: older
                        .files
                        .iter()
                        .find(|other| other.file == file.file)
                        .map_or(DatabaseVerdict::Different { tables: Vec::new() }, |other| {
                            compare(file, other)
                        }),
                })
                .collect(),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn file(sha256: &str, tables: &[(&str, &str)]) -> FileNote {
        FileNote {
            file: "Civ5DebugDatabase.db".to_owned(),
            sha256: sha256.to_owned(),
            tables: tables
                .iter()
                .map(|(name, digest)| ((*name).to_owned(), (*digest).to_owned()))
                .collect(),
            unreadable: None,
        }
    }

    #[test]
    fn a_record_is_read_back_as_it_was_written() {
        let notes = vec![
            StartNote {
                stamp: "Civ5CoreDatabase.db:10:5;Civ5DebugDatabase.db:20:7;".to_owned(),
                written: 7,
                files: vec![file("aa", &[("Units", "11"), ("Unit Classes", "22")])],
            },
            StartNote {
                stamp: "older".to_owned(),
                written: 3,
                files: vec![FileNote {
                    unreadable: Some("not a database".to_owned()),
                    ..file("bb", &[])
                }],
            },
        ];
        assert_eq!(parse_record(&record_text(&notes)), notes);
        assert_eq!(parse_record("nonsense\nstart\n"), Vec::new());
    }

    #[test]
    fn two_notes_of_a_database_are_told_apart_by_file_then_by_table() {
        let older = file("aa", &[("Buildings", "1"), ("Units", "2")]);
        assert_eq!(compare(&file("aa", &[]), &older), DatabaseVerdict::Same);
        assert_eq!(
            compare(&file("bb", &[("Buildings", "1"), ("Units", "2")]), &older),
            DatabaseVerdict::SameData
        );
        assert_eq!(
            compare(
                &file("bb", &[("Buildings", "1"), ("Units", "9"), ("Policies", "3")]),
                &older
            ),
            DatabaseVerdict::Different {
                tables: vec!["Policies".to_owned(), "Units".to_owned()]
            }
        );
        // The tables not read at one of the starts: the files differ, and no table is named.
        assert_eq!(
            compare(&file("bb", &[]), &older),
            DatabaseVerdict::Different { tables: Vec::new() }
        );
        let broken = FileNote {
            unreadable: Some("file is not a database".to_owned()),
            ..file("cc", &[])
        };
        assert_eq!(
            compare(&broken, &older),
            DatabaseVerdict::Unreadable("file is not a database".to_owned())
        );
    }
}
