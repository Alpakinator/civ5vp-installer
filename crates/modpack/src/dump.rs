//! The two Override dumps, byte for byte as `ModpackMaker.lua` writes them.
//!
//! The format is defined by that Lua (the in-game "Modpack Maker for VP"), not by us: the
//! game demonstrably loads its output, so this module reproduces it exactly rather than
//! emitting anything nicer. Its one structural habit matters everywhere: every
//! `Game.WriteMPMP(chunk)` call appends a newline after the chunk. [`MakerFile::chunk`]
//! models that call, so a chunk that itself ends in `\n` - the `<Table>` block, the
//! `<X><Delete/>` opener, the `</X>` closer, the gameplay `</GameData>\n` - is followed by
//! a blank line in the file, and a chunk that does not - `</Row>`, every localization line -
//! is not. Those blank lines are load-bearing for byte-compatibility; do not tidy them.
//!
//! Two escaping sets, also the Lua's: tags/attributes escape `& < > " '`, text between tags
//! escapes only `& < >`. Values are printed the way Lua's `tostring` prints them - integers
//! bare, REALs through `%.14g` - and a value that is NULL or an empty string is simply not
//! written (zeros are).
//!
//! The `<Table>` blocks follow the Maker as fixed on 2026-12-09 (Vox Populi branch
//! `modpack-maker-keep-constraints`): `unique="true"` for a column a unique index covers on its
//! own, and `reference="Table(Column)"` for a single-column foreign key.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Cursor, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use civ5vp_core::{BoundaryError, LocalizedText};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, MAIN_DB};

/// Both dumps open with this; `Game.WriteMPMP` supplies the newline after `<GameData>`.
const HEADER: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
                      <!-- This modpack is only compatible with the Community Patch DLL -->\n\
                      <GameData>";

/// Tables the game engine inserts into itself - the Lua dumps neither their schema nor
/// their rows, and neither do we.
const SKIPPED_TABLES: [&str; 7] = [
    "ApplicationInfo",
    "DownloadableContent",
    "MapScriptOptionPossibleValues",
    "MapScriptOptions",
    "MapScriptRequiredDLC",
    "MapScripts",
    "ScannedFiles",
];

/// Tables that exist in-game before any XML runs - their rows are dumped but their
/// `<Table>` declaration is not. The exact list from the Lua.
const SKIPPED_SCHEMAS: [&str; 21] = [
    "ArtDefine_LandmarkTypes",
    "ArtDefine_Landmarks",
    "ArtDefine_StrategicView",
    "ArtDefine_UnitInfoMemberInfos",
    "ArtDefine_UnitInfos",
    "ArtDefine_UnitMemberCombatWeapons",
    "ArtDefine_UnitMemberCombats",
    "ArtDefine_UnitMemberInfos",
    "Audio_2DSounds",
    "Audio_3DSounds",
    "Audio_ScriptTypes",
    "Audio_SoundLoadTypes",
    "Audio_SoundScapeElementScripts",
    "Audio_SoundScapeElements",
    "Audio_SoundScapes",
    "Audio_SoundTypes",
    "Audio_Sounds",
    "Audio_SpeakerChannels",
    "Map_Folders",
    "Map_Sizes",
    "Maps",
];

/// The Lua's `LANGUAGE_LIST`, in its exact order. Every language gets its element written,
/// with data or without.
pub(crate) const LANGUAGES: [&str; 10] = [
    "en_US",
    "DE_DE",
    "ES_ES",
    "FR_FR",
    "IT_IT",
    "JA_JP",
    "KO_KR",
    "PL_PL",
    "RU_RU",
    "ZH_HANT_HK",
];

/// Buffer size for writing the multi-megabyte XML dumps.
const DUMP_BUF_CAPACITY: usize = 512 * 1024;

fn dump_error(detail: String) -> BoundaryError {
    BoundaryError::new(
        "Could not write the modpack data. Check there is free disk space, then try again.",
        detail,
    )
}

/// List all gameplay tables eligible for dumping, in exact deterministic order.
pub(crate) fn gameplay_table_names(conn: &Connection) -> Result<Vec<String>, BoundaryError> {
    let all = table_names(conn).map_err(dump_error)?;
    Ok(all
        .into_iter()
        .filter(|t| !SKIPPED_TABLES.contains(&t.as_str()))
        .collect())
}

/// Reusable per-worker scratch buffers so dumping 800+ tables avoids thousands of tiny
/// per-column and per-table heap allocations.
struct DumpScratch {
    num_buf: String,
    tag_arena: Vec<u8>,
    tag_spans: Vec<(usize, usize, usize, usize)>,
}

impl DumpScratch {
    fn new() -> Self {
        Self {
            num_buf: String::with_capacity(64),
            tag_arena: Vec::with_capacity(16 * 1024),
            tag_spans: Vec::with_capacity(320),
        }
    }
}

/// Everything the merged gameplay database holds, formatted in parallel across CPU cores
/// from a read-only serialized copy of `main` and written in exact deterministic table order.
pub(crate) fn dump_gameplay_from_bytes(
    gameplay_bytes: &[u8],
    tables: &[String],
    path: &Path,
) -> Result<(), BoundaryError> {
    let worker_count = if tables.len() < 16 {
        1
    } else {
        std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(1, 5))
            .unwrap_or(1)
            .min(tables.len())
    };

    let io = |error: std::io::Error| dump_error(format!("write {}: {error}", path.display()));
    let file = File::create(path)
        .map_err(|error| dump_error(format!("create {}: {error}", path.display())))?;
    let mut writer = BufWriter::with_capacity(DUMP_BUF_CAPACITY, file);
    writer.write_all(HEADER.as_bytes()).map_err(io)?;
    writer.write_all(b"\n").map_err(io)?;

    if worker_count == 1 {
        let conn = open_readonly_memory(gameplay_bytes)?;
        let mut scratch = DumpScratch::new();
        let mut buf = Vec::with_capacity(256 * 1024);
        for table in tables {
            buf.clear();
            dump_one_table(&conn, table, &mut buf, &mut scratch)?;
            writer.write_all(&buf).map_err(io)?;
        }
    } else {
        type WorkerArena = (Vec<u8>, Vec<(usize, usize, usize)>);
        let next = AtomicUsize::new(0);
        let first_error: Mutex<Option<BoundaryError>> = Mutex::new(None);
        // Each worker writes into its own contiguous byte arena and records `(table_idx, start, end)`.
        // Eliminates 800+ per-table Mutexes and Vec allocations/reallocations.
        let worker_outputs: Vec<Mutex<WorkerArena>> = (0..worker_count)
            .map(|_| Mutex::new((Vec::new(), Vec::new())))
            .collect();

        std::thread::scope(|scope| {
            for output_slot in &worker_outputs {
                let next = &next;
                let first_error = &first_error;
                scope.spawn(move || {
                    let conn = match open_readonly_memory(gameplay_bytes) {
                        Ok(conn) => conn,
                        Err(err) => {
                            if let Ok(mut slot) = first_error.lock()
                                && slot.is_none()
                            {
                                *slot = Some(err);
                            }
                            return;
                        }
                    };
                    let mut scratch = DumpScratch::new();
                    let mut arena = Vec::with_capacity(4 * 1024 * 1024);
                    let mut spans = Vec::with_capacity(tables.len() / worker_count + 32);
                    loop {
                        let work = next.fetch_add(1, Ordering::Relaxed);
                        if work >= tables.len() {
                            break;
                        }
                        if first_error.lock().is_ok_and(|g| g.is_some()) {
                            break;
                        }
                        // Schedule in reverse alphabetical order so heavy late-alphabet tables
                        // (`Units`, `UnitPromotions`, `Traits`, `Technologies`) start first and
                        // avoid tail latency, while writing by `idx` preserves exact alphabetical order.
                        let idx = tables.len() - 1 - work;
                        let start = arena.len();
                        match dump_one_table(&conn, &tables[idx], &mut arena, &mut scratch) {
                            Ok(()) => {
                                spans.push((idx, start, arena.len()));
                            }
                            Err(err) => {
                                if let Ok(mut slot) = first_error.lock()
                                    && slot.is_none()
                                {
                                    *slot = Some(err);
                                }
                                break;
                            }
                        }
                    }
                    if let Ok(mut guard) = output_slot.lock() {
                        *guard = (arena, spans);
                    }
                });
            }
        });

        if let Ok(mut err) = first_error.lock()
            && let Some(err) = err.take()
        {
            return Err(err);
        }

        let arenas: Vec<WorkerArena> = worker_outputs
            .into_iter()
            .map(|m| m.into_inner().unwrap_or_default())
            .collect();
        let mut table_loc: Vec<(usize, usize, usize)> = vec![(0, 0, 0); tables.len()];
        for (worker_id, (_, spans)) in arenas.iter().enumerate() {
            for &(idx, start, end) in spans {
                table_loc[idx] = (worker_id, start, end);
            }
        }
        for &(worker_id, start, end) in &table_loc {
            writer
                .write_all(&arenas[worker_id].0[start..end])
                .map_err(io)?;
        }
    }

    writer.write_all(b"</GameData>\n\n").map_err(io)?;
    writer.flush().map_err(io)
}

pub(crate) fn open_readonly_memory(bytes: &[u8]) -> Result<Connection, BoundaryError> {
    let mut conn = Connection::open_in_memory()
        .map_err(|error| dump_error(format!("open in-memory reader: {error}")))?;
    if !bytes.is_empty() {
        conn.deserialize_read_exact(MAIN_DB, Cursor::new(bytes), bytes.len(), true)
            .map_err(|error| dump_error(format!("deserialize gameplay reader: {error}")))?;
    }
    Ok(conn)
}

fn dump_one_table(
    conn: &Connection,
    table: &str,
    buf: &mut Vec<u8>,
    scratch: &mut DumpScratch,
) -> Result<(), BoundaryError> {
    if !SKIPPED_SCHEMAS.contains(&table) {
        let columns = columns_of(conn, table, &mut scratch.num_buf).map_err(dump_error)?;
        let constraints = constraints_of(conn, table).map_err(dump_error)?;
        write_table_structure(table, &columns, &constraints, buf);
        buf.push(b'\n');
    }

    // chunk("\t<{table}>\n\t\t<Delete/>\n") appends "\n"
    buf.extend_from_slice(b"\t<");
    buf.extend_from_slice(table.as_bytes());
    buf.extend_from_slice(b">\n\t\t<Delete/>\n\n");

    dump_rows(conn, table, buf, scratch)?;

    // chunk("\t</{table}>\n") appends "\n"
    buf.extend_from_slice(b"\t</");
    buf.extend_from_slice(table.as_bytes());
    buf.extend_from_slice(b">\n\n");
    Ok(())
}

fn table_names(conn: &Connection) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM main.sqlite_master \
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .map_err(|error| format!("listing tables: {error}"))?;
    let names = stmt
        .query_map([], |row| row.get(0))
        .and_then(Iterator::collect)
        .map_err(|error| format!("listing tables: {error}"))?;
    Ok(names)
}

struct ColumnInfo {
    name: String,
    declared_type: String,
    notnull: i64,
    default: Option<String>,
    primary_key: i64,
}

fn columns_of(
    conn: &Connection,
    table: &str,
    scratch: &mut String,
) -> Result<Vec<ColumnInfo>, String> {
    let context = |error: rusqlite::Error| format!("reading the schema of {table}: {error}");
    let mut stmt = conn
        .prepare(&format!("PRAGMA main.table_info(\"{table}\")"))
        .map_err(context)?;
    let mut columns = Vec::new();
    let mut rows = stmt.query([]).map_err(context)?;
    while let Some(row) = rows.next().map_err(context)? {
        let default = match render_value_string(row.get_ref(4).map_err(context)?, scratch) {
            Ok(value) => value,
            Err(detail) => return Err(format!("default of a column of {table}: {detail}")),
        };
        columns.push(ColumnInfo {
            name: row.get(1).map_err(context)?,
            declared_type: row.get(2).map_err(context)?,
            notnull: row.get(3).map_err(context)?,
            default,
            primary_key: row.get(5).map_err(context)?,
        });
    }
    Ok(columns)
}

/// What the Lua reads besides `table_info`: the columns a unique index covers on their own,
/// and for each column the reference of its single-column foreign key (the lowest key id
/// when there are two).
struct Constraints {
    unique: BTreeSet<String>,
    references: BTreeMap<String, String>,
}

fn constraints_of(conn: &Connection, table: &str) -> Result<Constraints, String> {
    let context = |error: rusqlite::Error| format!("reading the constraints of {table}: {error}");

    let mut indexes = Vec::new();
    {
        let mut stmt = conn
            .prepare(&format!("PRAGMA main.index_list(\"{table}\")"))
            .map_err(context)?;
        let mut rows = stmt.query([]).map_err(context)?;
        while let Some(row) = rows.next().map_err(context)? {
            let is_unique: i64 = row.get(2).map_err(context)?;
            if is_unique == 1 {
                indexes.push(row.get::<_, String>(1).map_err(context)?);
            }
        }
    }
    let mut unique = BTreeSet::new();
    for index in indexes {
        let mut stmt = conn
            .prepare(&format!("PRAGMA main.index_info(\"{index}\")"))
            .map_err(context)?;
        let names: Vec<String> = stmt
            .query_map([], |row| row.get(2))
            .and_then(Iterator::collect)
            .map_err(context)?;
        if let [only] = names.as_slice() {
            unique.insert(only.clone());
        }
    }

    // key id -> (its column count, its column and reference when it names a parent column)
    let mut keys: BTreeMap<i64, (usize, Option<(String, String)>)> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(&format!("PRAGMA main.foreign_key_list(\"{table}\")"))
            .map_err(context)?;
        let mut rows = stmt.query([]).map_err(context)?;
        while let Some(row) = rows.next().map_err(context)? {
            let id: i64 = row.get(0).map_err(context)?;
            let parent: String = row.get(2).map_err(context)?;
            let from: String = row.get(3).map_err(context)?;
            let to: Option<String> = row.get(4).map_err(context)?;
            let key = keys.entry(id).or_insert((0, None));
            key.0 += 1;
            if let Some(to) = to {
                key.1 = Some((from, format!("{parent}({to})")));
            }
        }
    }
    let mut references = BTreeMap::new();
    for (count, reference) in keys.into_values() {
        if count == 1
            && let Some((column, reference)) = reference
        {
            references.entry(column).or_insert(reference);
        }
    }
    Ok(Constraints { unique, references })
}

/// The `<Table name="…">` block, attribute for attribute in the Lua's order.
fn write_table_structure(
    table: &str,
    columns: &[ColumnInfo],
    constraints: &Constraints,
    buf: &mut Vec<u8>,
) {
    buf.extend_from_slice(b"\t<Table name=\"");
    buf.extend_from_slice(table.as_bytes());
    buf.extend_from_slice(b"\">\n");
    for column in columns {
        buf.extend_from_slice(b"\t\t<Column name=\"");
        buf.extend_from_slice(column.name.as_bytes());
        buf.extend_from_slice(b"\" type=\"");
        write_escaped_tag(buf, column.declared_type.as_bytes());
        buf.push(b'"');
        if column.primary_key > 0 {
            buf.extend_from_slice(b" primarykey=\"true\"");
        }
        if column.name == "ID" && column.primary_key > 0 {
            buf.extend_from_slice(b" autoincrement=\"true\"");
        }
        if (column.name == "Type" && column.primary_key > 0)
            || (column.primary_key == 0 && constraints.unique.contains(&column.name))
        {
            buf.extend_from_slice(b" unique=\"true\"");
        }
        if let Some(reference) = constraints.references.get(&column.name) {
            buf.extend_from_slice(b" reference=\"");
            write_escaped_tag(buf, reference.as_bytes());
            buf.push(b'"');
        }
        if column.notnull > 0 {
            buf.extend_from_slice(b" notnull=\"true\"");
        }
        let mut default = column.default.clone().unwrap_or_default().replace('\'', "");
        if column.declared_type == "boolean" {
            if default == "0" {
                default = "false".to_string();
            } else if default == "1" {
                default = "true".to_string();
            }
        }
        if !default.is_empty() && default != "NULL" {
            buf.extend_from_slice(b" default=\"");
            write_escaped_tag(buf, default.as_bytes());
            buf.push(b'"');
        }
        buf.extend_from_slice(b"/>\n");
    }
    buf.extend_from_slice(b"\t</Table>\n");
}

fn dump_rows(
    conn: &Connection,
    table: &str,
    buf: &mut Vec<u8>,
    scratch: &mut DumpScratch,
) -> Result<(), BoundaryError> {
    let context = |error: rusqlite::Error| dump_error(format!("reading {table}: {error}"));

    let mut stmt = conn
        .prepare(&format!("SELECT * FROM main.\"{table}\""))
        .map_err(context)?;

    // Pre-build open/close tags into the worker's flat tag arena (zero per-column heap allocations).
    scratch.tag_arena.clear();
    scratch.tag_spans.clear();
    for col in stmt.column_names() {
        let open_start = scratch.tag_arena.len();
        scratch.tag_arena.extend_from_slice(b"\t\t\t<");
        scratch.tag_arena.extend_from_slice(col.as_bytes());
        scratch.tag_arena.push(b'>');
        let open_end = scratch.tag_arena.len();
        scratch.tag_arena.extend_from_slice(b"</");
        scratch.tag_arena.extend_from_slice(col.as_bytes());
        scratch.tag_arena.extend_from_slice(b">\n");
        let close_end = scratch.tag_arena.len();
        scratch
            .tag_spans
            .push((open_start, open_end, open_end, close_end));
    }

    let mut rows = stmt.query([]).map_err(context)?;
    while let Some(row) = rows.next().map_err(context)? {
        buf.extend_from_slice(b"\t\t<Row>\n");
        for (index, &(os, oe, cs, ce)) in scratch.tag_spans.iter().enumerate() {
            match row.get_ref(index).map_err(context)? {
                ValueRef::Null => {}
                ValueRef::Integer(n) => {
                    buf.extend_from_slice(&scratch.tag_arena[os..oe]);
                    write_i64(buf, n);
                    buf.extend_from_slice(&scratch.tag_arena[cs..ce]);
                }
                ValueRef::Real(r) => {
                    buf.extend_from_slice(&scratch.tag_arena[os..oe]);
                    write_lua_number(buf, r, &mut scratch.num_buf);
                    buf.extend_from_slice(&scratch.tag_arena[cs..ce]);
                }
                ValueRef::Text(bytes) => {
                    if !bytes.is_empty() {
                        if let Err(error) = std::str::from_utf8(bytes) {
                            let col_name =
                                std::str::from_utf8(&scratch.tag_arena[os + 4..oe - 1])
                                    .unwrap_or("?");
                            return Err(dump_error(format!(
                                "{table}.{col_name}: text value is not valid UTF-8: {error}",
                            )));
                        }
                        buf.extend_from_slice(&scratch.tag_arena[os..oe]);
                        write_escaped_text(buf, bytes);
                        buf.extend_from_slice(&scratch.tag_arena[cs..ce]);
                    }
                }
                ValueRef::Blob(_) => {
                    let col_name =
                        std::str::from_utf8(&scratch.tag_arena[os + 4..oe - 1]).unwrap_or("?");
                    return Err(dump_error(format!(
                        "{table}.{col_name}: a BLOB value cannot be dumped as GameData XML",
                    )));
                }
            }
        }
        buf.extend_from_slice(b"\t\t</Row>\n");
    }
    Ok(())
}

/// Everything the merged localization database holds for the ten game languages, formatted
/// in parallel across CPU cores from a read-only serialized copy of `localization` and written
/// in exact deterministic `LANGUAGES` order. While streaming each table, also collects any
/// tags in `wanted_tags` so `added_texts` needs no second scan of the merged database.
pub(crate) fn dump_text_from_bytes(
    text_bytes: &[u8],
    path: &Path,
    wanted_tags: &[String],
) -> Result<Vec<LocalizedText>, BoundaryError> {
    let io = |error: std::io::Error| dump_error(format!("write {}: {error}", path.display()));
    let file = File::create(path)
        .map_err(|error| dump_error(format!("create {}: {error}", path.display())))?;
    let mut writer = BufWriter::with_capacity(DUMP_BUF_CAPACITY, file);
    let wanted: BTreeSet<&str> = wanted_tags.iter().map(String::as_str).collect();

    let worker_count = if text_bytes.len() < 1024 * 1024 {
        1
    } else {
        std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(1, 4))
            .unwrap_or(1)
            .min(LANGUAGES.len())
    };

    if worker_count == 1 {
        let conn = open_readonly_memory(text_bytes)?;
        let mut buf = Vec::with_capacity(256 * 1024);
        let mut scratch = String::with_capacity(64);
        let mut collected = Vec::new();

        buf.extend_from_slice(HEADER.as_bytes());
        buf.push(b'\n');

        for language in LANGUAGES {
            let table = format!("Language_{language}");
            buf.extend_from_slice(b"\t<");
            buf.extend_from_slice(table.as_bytes());
            buf.extend_from_slice(b">\n");

            if table_exists(&conn, &table).map_err(dump_error)? {
                let mut lang_found: BTreeMap<String, String> = BTreeMap::new();
                dump_language(
                    &conn,
                    &table,
                    &mut buf,
                    Some((&mut writer, path)),
                    &mut scratch,
                    &wanted,
                    &mut lang_found,
                )?;
                for (tag, text) in lang_found {
                    collected.push(LocalizedText {
                        language: language.to_owned(),
                        tag,
                        text,
                    });
                }
            }

            buf.extend_from_slice(b"\t</");
            buf.extend_from_slice(table.as_bytes());
            buf.extend_from_slice(b">\n");
            if buf.len() >= 192 * 1024 {
                writer.write_all(&buf).map_err(io)?;
                buf.clear();
            }
        }

        buf.extend_from_slice(b"</GameData>\n");
        writer.write_all(&buf).map_err(io)?;
        writer.flush().map_err(io)?;
        return Ok(collected);
    }

    type LangOutput = (Vec<u8>, Vec<LocalizedText>);
    let next = AtomicUsize::new(0);
    let first_error: Mutex<Option<BoundaryError>> = Mutex::new(None);
    let outputs: Vec<Mutex<LangOutput>> = (0..LANGUAGES.len())
        .map(|_| Mutex::new((Vec::new(), Vec::new())))
        .collect();

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let next = &next;
            let first_error = &first_error;
            let outputs = &outputs;
            let wanted = &wanted;
            scope.spawn(move || {
                let conn = match open_readonly_memory(text_bytes) {
                    Ok(conn) => conn,
                    Err(err) => {
                        if let Ok(mut slot) = first_error.lock()
                            && slot.is_none()
                        {
                            *slot = Some(err);
                        }
                        return;
                    }
                };
                let mut scratch = String::with_capacity(64);
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= LANGUAGES.len() {
                        break;
                    }
                    if first_error.lock().is_ok_and(|g| g.is_some()) {
                        break;
                    }
                    let language = LANGUAGES[idx];
                    let table = format!("Language_{language}");
                    let mut buf = Vec::with_capacity(if idx == 0 {
                        12 * 1024 * 1024
                    } else {
                        6 * 1024 * 1024
                    });
                    buf.extend_from_slice(b"\t<");
                    buf.extend_from_slice(table.as_bytes());
                    buf.extend_from_slice(b">\n");

                    let mut lang_collected = Vec::new();
                    let exists = match table_exists(&conn, &table).map_err(dump_error) {
                        Ok(exists) => exists,
                        Err(err) => {
                            if let Ok(mut slot) = first_error.lock()
                                && slot.is_none()
                            {
                                *slot = Some(err);
                            }
                            break;
                        }
                    };
                    if exists {
                        let mut lang_found: BTreeMap<String, String> = BTreeMap::new();
                        if let Err(err) = dump_language::<File>(
                            &conn,
                            &table,
                            &mut buf,
                            None,
                            &mut scratch,
                            wanted,
                            &mut lang_found,
                        ) {
                            if let Ok(mut slot) = first_error.lock()
                                && slot.is_none()
                            {
                                *slot = Some(err);
                            }
                            break;
                        }
                        for (tag, text) in lang_found {
                            lang_collected.push(LocalizedText {
                                language: language.to_owned(),
                                tag,
                                text,
                            });
                        }
                    }

                    buf.extend_from_slice(b"\t</");
                    buf.extend_from_slice(table.as_bytes());
                    buf.extend_from_slice(b">\n");

                    if let Ok(mut guard) = outputs[idx].lock() {
                        *guard = (buf, lang_collected);
                    }
                }
            });
        }
    });

    if let Ok(mut err) = first_error.lock()
        && let Some(err) = err.take()
    {
        return Err(err);
    }

    writer.write_all(HEADER.as_bytes()).map_err(io)?;
    writer.write_all(b"\n").map_err(io)?;
    let mut collected = Vec::new();
    for slot in outputs {
        let (buf, lang_collected) = slot.into_inner().unwrap_or_default();
        writer.write_all(&buf).map_err(io)?;
        collected.extend(lang_collected);
    }
    writer.write_all(b"</GameData>\n").map_err(io)?;
    writer.flush().map_err(io)?;
    Ok(collected)
}

pub(crate) fn table_exists(conn: &Connection, table: &str) -> Result<bool, String> {
    table_exists_in(conn, "main", table)
}

pub(crate) fn localization_table_exists(conn: &Connection, table: &str) -> Result<bool, String> {
    table_exists_in(conn, "localization", table)
}

fn table_exists_in(conn: &Connection, schema: &str, table: &str) -> Result<bool, String> {
    let sql = format!(
        "SELECT COUNT(*) FROM {schema}.sqlite_master WHERE type IN ('table', 'view') AND name = ?1 COLLATE NOCASE"
    );
    let count: i64 = conn
        .prepare_cached(&sql)
        .and_then(|mut stmt| stmt.query_row([table], |row| row.get(0)))
        .map_err(|error| format!("looking for {table}: {error}"))?;
    Ok(count > 0)
}

#[allow(clippy::too_many_arguments)]
fn dump_language<W: Write>(
    conn: &Connection,
    table: &str,
    buf: &mut Vec<u8>,
    mut sink: Option<(&mut W, &Path)>,
    scratch: &mut String,
    wanted: &BTreeSet<&str>,
    lang_found: &mut BTreeMap<String, String>,
) -> Result<(), BoundaryError> {
    let context = |error: rusqlite::Error| dump_error(format!("reading {table}: {error}"));

    let mut stmt = conn
        .prepare(&format!("SELECT * FROM main.\"{table}\""))
        .map_err(context)?;
    let names: Vec<String> = stmt
        .column_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    let position = |name: &str| names.iter().position(|column| column == name);
    let tag_at = position("Tag");
    let text_at = position("Text");
    let parts: [(Option<usize>, &[u8], &[u8]); 3] = [
        (text_at, b"\t\t\t<Text>\n\t\t\t\t", b"\n\t\t\t</Text>\n"),
        (position("Gender"), b"\t\t\t<Gender>\n\t\t\t\t", b"\n\t\t\t</Gender>\n"),
        (
            position("Plurality"),
            b"\t\t\t<Plurality>\n\t\t\t\t",
            b"\n\t\t\t</Plurality>\n",
        ),
    ];

    let mut rows = stmt.query([]).map_err(context)?;
    while let Some(row) = rows.next().map_err(context)? {
        buf.extend_from_slice(b"\t\t<Replace Tag=\"");
        let mut matched_tag: Option<String> = None;
        if let Some(idx) = tag_at {
            match row.get_ref(idx).map_err(context)? {
                ValueRef::Null => {}
                ValueRef::Integer(n) => {
                    let start = buf.len();
                    write_i64(buf, n);
                    if !wanted.is_empty()
                        && let Ok(s) = std::str::from_utf8(&buf[start..])
                        && wanted.contains(s)
                    {
                        matched_tag = Some(s.to_owned());
                    }
                }
                ValueRef::Real(r) => {
                    let start = buf.len();
                    write_lua_number(buf, r, scratch);
                    if !wanted.is_empty()
                        && let Ok(s) = std::str::from_utf8(&buf[start..])
                        && wanted.contains(s)
                    {
                        matched_tag = Some(s.to_owned());
                    }
                }
                ValueRef::Text(bytes) => {
                    let text = std::str::from_utf8(bytes)
                        .map_err(|error| dump_error(format!("{table}: text value is not valid UTF-8: {error}")))?;
                    if !wanted.is_empty() && wanted.contains(text) {
                        matched_tag = Some(text.to_owned());
                    }
                    write_escaped_tag(buf, bytes);
                }
                ValueRef::Blob(_) => {
                    return Err(dump_error(format!(
                        "{table}: a BLOB value cannot be dumped as GameData XML"
                    )));
                }
            }
        }
        buf.extend_from_slice(b"\">\n");

        if let Some(tag) = matched_tag
            && !lang_found.contains_key(&tag)
            && let Some(idx) = text_at
            && let Ok(Some(text_val)) = row.get::<_, Option<String>>(idx)
        {
            lang_found.insert(tag, text_val);
        }

        for (index, open, close) in parts {
            let Some(idx) = index else {
                continue;
            };
            match row.get_ref(idx).map_err(context)? {
                ValueRef::Null => {}
                ValueRef::Integer(n) => {
                    buf.extend_from_slice(open);
                    write_i64(buf, n);
                    buf.extend_from_slice(close);
                }
                ValueRef::Real(r) => {
                    buf.extend_from_slice(open);
                    write_lua_number(buf, r, scratch);
                    buf.extend_from_slice(close);
                }
                ValueRef::Text(bytes) => {
                    if let Err(error) = std::str::from_utf8(bytes) {
                        return Err(dump_error(format!(
                            "{table}: text value is not valid UTF-8: {error}"
                        )));
                    }
                    buf.extend_from_slice(open);
                    write_escaped_text(buf, bytes);
                    buf.extend_from_slice(close);
                }
                ValueRef::Blob(_) => {
                    return Err(dump_error(format!(
                        "{table}: a BLOB value cannot be dumped as GameData XML"
                    )));
                }
            }
        }
        buf.extend_from_slice(b"\t\t</Replace>\n");

        if buf.len() >= 192 * 1024
            && let Some((writer, path)) = sink.as_mut()
        {
            writer
                .write_all(buf)
                .map_err(|error| dump_error(format!("write {}: {error}", path.display())))?;
            buf.clear();
        }
    }
    Ok(())
}

/// Fast zero-allocation decimal i64 formatter.
#[inline]
fn write_i64(buf: &mut Vec<u8>, value: i64) {
    if value < 0 {
        buf.push(b'-');
    }
    let mut n = value.unsigned_abs();
    let mut digits = [0u8; 20];
    let mut pos = digits.len();
    loop {
        pos -= 1;
        digits[pos] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    buf.extend_from_slice(&digits[pos..]);
}

fn render_value_string(value: ValueRef<'_>, scratch: &mut String) -> Result<Option<String>, String> {
    match value {
        ValueRef::Null => Ok(None),
        ValueRef::Integer(value) => Ok(Some(value.to_string())),
        ValueRef::Real(value) => {
            let mut out = Vec::with_capacity(24);
            write_lua_number(&mut out, value, scratch);
            Ok(Some(String::from_utf8(out).unwrap_or_default()))
        }
        ValueRef::Text(bytes) => std::str::from_utf8(bytes)
            .map(|text| Some(text.to_string()))
            .map_err(|error| format!("text value is not valid UTF-8: {error}")),
        ValueRef::Blob(_) => Err("a BLOB value cannot be dumped as GameData XML".to_string()),
    }
}

/// C's `%.14g`, which is what Lua 5.1's `tostring` uses for numbers: at most 14 significant
/// digits, trailing zeros dropped, scientific notation outside 1e-4..1e14.
fn write_lua_number(buf: &mut Vec<u8>, value: f64, scratch: &mut String) {
    if value == 0.0 {
        buf.extend_from_slice(if value.is_sign_negative() { b"-0" } else { b"0" });
        return;
    }
    if value.is_nan() {
        buf.extend_from_slice(b"nan");
        return;
    }
    if value.is_infinite() {
        buf.extend_from_slice(if value < 0.0 { b"-inf" } else { b"inf" });
        return;
    }

    scratch.clear();
    let _ = write!(scratch, "{value:.13e}");
    let Some((mantissa, exp_str)) = scratch.split_once('e') else {
        buf.extend_from_slice(scratch.as_bytes());
        return;
    };
    let Ok(exponent) = exp_str.parse::<i32>() else {
        buf.extend_from_slice(scratch.as_bytes());
        return;
    };

    if !(-4..14).contains(&exponent) {
        let mantissa = trim_fraction_slice(mantissa);
        buf.extend_from_slice(mantissa.as_bytes());
        buf.push(b'e');
        buf.push(if exponent < 0 { b'-' } else { b'+' });
        let abs = exponent.unsigned_abs();
        if abs < 10 {
            buf.push(b'0');
            buf.push(b'0' + abs as u8);
        } else {
            write_i64(buf, i64::from(abs));
        }
    } else {
        let precision = usize::try_from(13 - exponent).unwrap_or(0);
        scratch.clear();
        let _ = write!(scratch, "{value:.precision$}");
        buf.extend_from_slice(trim_fraction_slice(scratch).as_bytes());
    }
}

/// Drop trailing zeros of a decimal fraction, and the point itself if nothing survives.
#[inline]
fn trim_fraction_slice(number: &str) -> &str {
    if !number.contains('.') {
        return number;
    }
    number.trim_end_matches('0').trim_end_matches('.')
}

/// The Lua's `EscapeXmlTags`: everything going inside a tag or attribute.
#[inline]
fn write_escaped_tag(buf: &mut Vec<u8>, bytes: &[u8]) {
    let mut last = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let repl: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&quot;",
            b'\'' => b"&apos;",
            _ => continue,
        };
        buf.extend_from_slice(&bytes[last..i]);
        buf.extend_from_slice(repl);
        last = i + 1;
    }
    buf.extend_from_slice(&bytes[last..]);
}

/// The Lua's `EscapeXml`: text between tags escapes only the three that break parsing.
#[inline]
fn write_escaped_text(buf: &mut Vec<u8>, bytes: &[u8]) {
    let mut last = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let repl: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            _ => continue,
        };
        buf.extend_from_slice(&bytes[last..i]);
        buf.extend_from_slice(repl);
        last = i + 1;
    }
    buf.extend_from_slice(&bytes[last..]);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::write_lua_number;

    fn lua_number(value: f64) -> String {
        let mut buf = Vec::new();
        let mut scratch = String::new();
        write_lua_number(&mut buf, value, &mut scratch);
        String::from_utf8(buf).unwrap()
    }

    /// Lua 5.1's `tostring` is `%.14g`; these are the renderings the game's own dump shows.
    #[test]
    fn reals_print_the_way_lua_tostring_prints_them() {
        assert_eq!(lua_number(0.5), "0.5");
        assert_eq!(lua_number(1.0), "1");
        assert_eq!(lua_number(-2.25), "-2.25");
        assert_eq!(lua_number(0.0), "0");
        assert_eq!(lua_number(100.0), "100");
        assert_eq!(lua_number(0.1), "0.1");
        assert_eq!(lua_number(1.0 / 3.0), "0.33333333333333");
        assert_eq!(lua_number(1e-5), "1e-05");
        assert_eq!(lua_number(1e20), "1e+20");
        assert_eq!(lua_number(0.0001), "0.0001");
        assert_eq!(lua_number(123456789012345.0), "1.2345678901234e+14");
    }
}
