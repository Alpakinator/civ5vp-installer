//! The sounds of a pack, in the files the game's audio system reads (ADR-0041).
//!
//! A mod's sounds are rows of `Audio_Sounds`, `Audio_2DSounds` and `Audio_3DSounds`, and the
//! game reads those tables into its audio system only when a mod asks for it
//! (`ReloadAudioSystem` in the modinfo), through the Mods menu. A pack activates no mod, so
//! its rows sit in the database unheard: in the real game a pack's Vox Populi Great Writer
//! quote and a mod's new sound both end in "Sound cannot be found" (2026-12-06). What the
//! audio system does read at every start is the XML of the game's own folders, by file name -
//! so the pack carries copies of the three audio files of Gods and Kings, as the game has
//! them, with every sound of the merged database added. The idea is Gedemon's MP Modpacks
//! Maker's; it wrote the database's sounds alone into those files, which drops the four that
//! only Gods and Kings declares (the Dromon's flame among them), so here the game's own
//! entries stay.
//!
//! Only the elements the game's own audio files use are written, each only where the row's
//! value differs from the column's default. Every sound is loaded `STREAMED`: the load type
//! a sound from a loose file gets in Gedemon's maker, and `DynamicResident` (Vox Populi's
//! event-choice sound) played that way in the real game too.

use std::collections::BTreeSet;

use civ5vp_core::{AudioOverrides, BoundaryError};
use rusqlite::Connection;
use rusqlite::types::ValueRef;

/// The three files: the game's file name, the element of its list, the element of one entry,
/// the element naming an entry, and the table whose rows it gets.
const FILES: [AudioFile; 3] = [
    AudioFile {
        name: "AudioDefinesExpansion1.xml",
        root: "AudioDefinesFile",
        list: "SoundDatas",
        entry: "SoundData",
        id: "SoundID",
        table: "Audio_Sounds",
    },
    AudioFile {
        name: "Audio2DScriptsExpansion1.xml",
        root: "Script2DFile",
        list: "Script2DSounds",
        entry: "Script2DSound",
        id: "ScriptID",
        table: "Audio_2DSounds",
    },
    AudioFile {
        name: "Audio3DScriptsExpansion1.xml",
        root: "Script3DFile",
        list: "Script3DSounds",
        entry: "Script3DSound",
        id: "ScriptID",
        table: "Audio_3DSounds",
    },
];

struct AudioFile {
    name: &'static str,
    root: &'static str,
    list: &'static str,
    entry: &'static str,
    id: &'static str,
    table: &'static str,
}

/// A script's columns and the elements the game's own script files write them as. Columns
/// the game's files never use are left out: what the audio system does with an element it
/// does not know is not known.
const SCRIPT_ELEMENTS: [(&str, &str); 24] = [
    ("SoundType", "SoundType"),
    ("MaxVolume", "iMaxVolume"),
    ("MinVolume", "iMinVolume"),
    ("Looping", "bLooping"),
    ("WetLevel", "fWetLevel"),
    ("StartFromRandomPosition", "bStartFromRandomPosition"),
    ("DontPlayMoreThan", "iDontPlayMoreThan"),
    ("OnlyTriggerOnUnitRuns", "bOnlyTriggerOnUnitRuns"),
    ("PercentChanceOfPlaying", "iPercentChanceOfPlaying"),
    ("DontTriggerDuplicates", "bDontTriggerDuplicates"),
    ("DontTriggerDuplicatesOnUnits", "bDontTriggerDuplicatesOnUnits"),
    ("MinTimeMustNotPlayAgain", "iMinTimeMustNotPlayAgain"),
    ("MaxTimeMustNotPlayAgain", "iMaxTimeMustNotPlayAgain"),
    ("IsMusic", "bIsMusic"),
    ("MinTimeDelay", "iMinTimeDelay"),
    ("MaxTimeDelay", "iMaxTimeDelay"),
    ("TaperSoundtrackVolume", "fTaperSoundtrackVolume"),
    ("PitchChangeDown", "iPitchChangeDown"),
    ("PitchChangeUp", "iPitchChangeUp"),
    ("Priority", "iPriority"),
    ("StartPosition", "StartPosition"),
    ("MinVelocity", "iMinVelocity"),
    ("MaxVelocity", "iMaxVelocity"),
    ("MinDistance", "fMinDistance"),
];

/// Written whatever their value, as every entry of the game's own files has them.
const ALWAYS: [&str; 3] = ["SoundType", "MaxVolume", "MinVolume"];

fn audio_error(detail: String) -> BoundaryError {
    BoundaryError::new(
        "Could not write the sounds of the modpack. Check there is free disk space, then try \
         again.",
        detail,
    )
}

/// Pre-read audio table entries from an already-open gameplay database connection so writing
/// the XML override files can run off-thread without opening a separate SQLite connection.
pub(crate) struct PreparedAudio {
    files: Vec<(&'static AudioFile, Vec<Entry>)>,
}

pub(crate) fn read_entries(conn: &Connection) -> Result<PreparedAudio, BoundaryError> {
    let mut files = Vec::with_capacity(FILES.len());
    for file in &FILES {
        let found = entries(conn, file).map_err(audio_error)?;
        if !found.is_empty() {
            files.push((file, found));
        }
    }
    Ok(PreparedAudio { files })
}

/// Write the pack's copies of the game's audio files into `overrides.out_dir`: one for each
/// table the merged database holds sounds in, none where it holds none.
pub(crate) fn write_prepared(
    prepared: &PreparedAudio,
    overrides: &AudioOverrides,
) -> Result<(), BoundaryError> {
    for (file, entries) in &prepared.files {
        let game_file = overrides.game_files.join(file.name);
        // Gods and Kings' file as the game has it; a game without it gets the sounds alone.
        let own = match std::fs::read(&game_file) {
            Ok(bytes) => String::from_utf8_lossy(&bytes)
                .trim_start_matches('\u{feff}')
                .to_owned(),
            Err(_) => format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<{root}>\n\t<{list}>\n\t</{list}>\n</{root}>\n",
                root = file.root,
                list = file.list
            ),
        };
        let text = with_entries(&own, file, entries).ok_or_else(|| {
            audio_error(format!("{} has no </{}>", game_file.display(), file.list))
        })?;
        let out = overrides.out_dir.join(file.name);
        std::fs::write(&out, text)
            .map_err(|error| audio_error(format!("write {}: {error}", out.display())))?;
    }
    Ok(())
}

/// One entry: its name, and its element as written.
struct Entry {
    id: String,
    xml: String,
}

/// `own` with every entry it has of the same name as one of `entries` taken out - a mod's
/// sound takes the place of the game's, as its row does in the database - and `entries` added
/// at the end of the list.
fn with_entries(own: &str, file: &AudioFile, entries: &[Entry]) -> Option<String> {
    let replaced: BTreeSet<String> = entries.iter().map(|entry| entry.id.to_lowercase()).collect();
    let open = format!("<{}>", file.entry);
    let close = format!("</{}>", file.entry);
    let open_id = format!("<{}>", file.id);
    let mut kept = String::with_capacity(own.len());
    let mut rest = own;
    while let Some(start) = rest.find(&open) {
        let Some(length) = rest[start..].find(&close) else {
            break;
        };
        let end = start + length + close.len();
        let block = &rest[start..end];
        let id = element_text(block, &open_id).map(str::to_lowercase);
        if id.is_some_and(|id| replaced.contains(&id)) {
            // Its line goes with it: what led up to it, back to the line's start.
            let before = rest[..start].trim_end_matches([' ', '\t']);
            kept.push_str(before);
            rest = rest[end..].trim_start_matches([' ', '\t', '\r']);
            rest = rest.strip_prefix('\n').unwrap_or(rest);
        } else {
            kept.push_str(&rest[..end]);
            rest = &rest[end..];
        }
    }
    kept.push_str(rest);
    let list_close = format!("</{}>", file.list);
    let at = kept.rfind(&list_close)?;
    let line_start = kept[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let mut text = String::with_capacity(kept.len() + entries.len() * 256);
    text.push_str(&kept[..line_start]);
    for entry in entries {
        text.push_str(&entry.xml);
    }
    text.push_str(&kept[line_start..]);
    Some(text)
}

/// The text after `open_tag` (e.g. `<SoundID>`) in `block`, trimmed.
fn element_text<'a>(block: &'a str, open_tag: &str) -> Option<&'a str> {
    let start = block.find(open_tag)? + open_tag.len();
    let length = block[start..].find('<')?;
    Some(block[start..start + length].trim())
}

/// The entries of `file` for every row of its table, in the order the rows were added.
fn entries(conn: &Connection, file: &AudioFile) -> Result<Vec<Entry>, String> {
    if !crate::dump::table_exists(conn, file.table)? {
        return Ok(Vec::new());
    }
    if file.table == "Audio_Sounds" {
        sound_entries(conn)
    } else {
        script_entries(conn, file)
    }
}

fn sound_entries(conn: &Connection) -> Result<Vec<Entry>, String> {
    let mut statement = conn
        .prepare(
            "SELECT SoundID, FileName, OnlyLoadOneVariationEachTime, DontCache \
             FROM Audio_Sounds ORDER BY rowid",
        )
        .map_err(|error| format!("read Audio_Sounds: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })
        .map_err(|error| format!("read Audio_Sounds: {error}"))?;
    let mut entries = Vec::new();
    for row in rows {
        let (id, file_name, one_variation, dont_cache) =
            row.map_err(|error| format!("read Audio_Sounds: {error}"))?;
        let (Some(id), Some(file_name)) = (id, file_name) else {
            continue;
        };
        let mut xml = format!(
            "\t\t<SoundData>\n\t\t\t<SoundID>{}</SoundID>\n\t\t\t<Filename>{}</Filename>\n\
             \t\t\t<LoadType>STREAMED</LoadType>\n",
            escape(&id),
            escape(&file_name)
        );
        if one_variation.unwrap_or(0) != 0 {
            xml.push_str("\t\t\t<bOnlyLoadOneVariationEachTime>1</bOnlyLoadOneVariationEachTime>\n");
        }
        if dont_cache.unwrap_or(0) != 0 {
            xml.push_str("\t\t\t<bDontCache>1</bDontCache>\n");
        }
        xml.push_str("\t\t</SoundData>\n");
        entries.push(Entry { id, xml });
    }
    Ok(entries)
}

/// A column of a script table: its name, its declared type and its default, as written.
struct Column {
    name: String,
    kind: String,
    default: Option<String>,
}

fn script_entries(conn: &Connection, file: &AudioFile) -> Result<Vec<Entry>, String> {
    let read = |error: rusqlite::Error| format!("read {}: {error}", file.table);
    let mut columns = Vec::new();
    {
        let mut statement = conn
            .prepare(&format!("PRAGMA table_info({})", file.table))
            .map_err(read)?;
        let rows = statement
            .query_map([], |row| {
                Ok(Column {
                    name: row.get(1)?,
                    kind: row.get::<_, String>(2)?.to_uppercase(),
                    default: row.get(4)?,
                })
            })
            .map_err(read)?;
        for column in rows {
            columns.push(column.map_err(read)?);
        }
    }
    let position = |name: &str| columns.iter().position(|column| column.name == name);
    let (Some(script), Some(sound)) = (position("ScriptID"), position("SoundID")) else {
        return Ok(Vec::new());
    };
    let dont_play = position("DontPlay");
    let mut statement = conn
        .prepare(&format!("SELECT * FROM {} ORDER BY rowid", file.table))
        .map_err(read)?;
    let mut rows = statement.query([]).map_err(read)?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next().map_err(read)? {
        let text = |index: usize| -> Option<String> { value_text(row.get_ref(index).ok()?) };
        let (Some(id), Some(sound_id)) = (text(script), text(sound)) else {
            continue;
        };
        // A script the mod says never to play is left out, as the game would not play it.
        if dont_play.and_then(text).is_some_and(|value| value != "0") {
            continue;
        }
        let mut xml = format!(
            "\t\t<{entry}>\n\t\t\t<ScriptID>{}</ScriptID>\n\t\t\t<SoundID>{}</SoundID>\n",
            escape(&id),
            escape(&sound_id),
            entry = file.entry
        );
        for (column_name, element) in SCRIPT_ELEMENTS {
            let Some(index) = position(column_name) else {
                continue;
            };
            let Some(value) = text(index) else {
                continue;
            };
            let column = &columns[index];
            if !ALWAYS.contains(&column_name) && is_default(&value, column) {
                continue;
            }
            xml.push_str(&format!("\t\t\t<{element}>{}</{element}>\n", escape(&value)));
        }
        xml.push_str(&format!("\t\t</{}>\n", file.entry));
        entries.push(Entry { id, xml });
    }
    Ok(entries)
}

/// A value as the XML holds it: integers bare, reals in their shortest form, text as it is.
/// `None` for NULL and for an empty text, which the game's files never write.
fn value_text(value: ValueRef<'_>) -> Option<String> {
    match value {
        ValueRef::Null => None,
        ValueRef::Integer(number) => Some(number.to_string()),
        ValueRef::Real(number) => Some(number.to_string()),
        ValueRef::Text(text) | ValueRef::Blob(text) => {
            let text = String::from_utf8_lossy(text).trim().to_owned();
            (!text.is_empty()).then_some(text)
        }
    }
}

/// Whether `value` is what `column` holds when a row does not say.
fn is_default(value: &str, column: &Column) -> bool {
    let Some(default) = &column.default else {
        return false;
    };
    let default = default.trim().trim_matches('\'');
    match column.kind.as_str() {
        "REAL" | "FLOAT" => match (value.parse::<f64>(), default.parse::<f64>()) {
            (Ok(value), Ok(default)) => value == default,
            _ => false,
        },
        "INTEGER" | "BOOLEAN" => match (value.parse::<i64>(), default.parse::<i64>()) {
            (Ok(value), Ok(default)) => value == default,
            _ => value.eq_ignore_ascii_case(default),
        },
        _ => value == default,
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
