//! The patch's one switch, written here rather than run: what `vp64helper.exe on` and `off`
//! do to the game's `config.ini`, the patch's `VP64Options.ini` and the proxy's `vpproxy.ini`
//! (ADR-0022). The installer starts no program it does not bring (rule 5), and the helper is
//! a Windows program; on Linux it would need wine.
//!
//! Written from the helper's documented contract and the formats of its files, so that each
//! side reads what the other writes: the patch's own off switch, and its in-game "Remove 64bit
//! patch", put back what this module switched on, and the other way round.
//!
//! The three files:
//!
//! - **`config.ini`**, the game's. "Our keys" in its `[DisableSystems]` section are set to `1`
//!   while the patch is on (the game then leaves the world's drawing to the patch's 64-bit
//!   server). The player's own values are kept in `vp64-config-side.ini` beside it; only the
//!   value bytes of our keys change, every other byte of the file is kept.
//! - **`VP64Options.ini`**, the patch's. The switch owns one line of it, `[Renderer]
//!   ServerRenderer = 1`; the file as it was before is kept, as hexadecimal bytes, in
//!   `vp64-options-side.ini`.
//! - **`vpproxy.ini`**, beside the proxy: `mode=on` or `mode=off`, and `failed=1` after the
//!   patch failed at a start and switched itself off.
//!
//! Every file is written whole through a temporary `.vp64tmp` beside it and a rename, so it is
//! there entire or not changed.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Which state a file of the switch is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchState {
    /// The player's own values, no side file.
    Off,
    /// The patch's values, and a side file holding the player's.
    On,
    /// Anything between.
    Partial,
    /// `config.ini` cannot be read, or has no `[DisableSystems]` section (the game writes it at
    /// its first start).
    NoFile,
}

/// What a step of the switch did, for the log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SwitchReport {
    /// Keys written, or named as the helper names them (`kept:Key`, `left:Key`).
    pub keys: Vec<String>,
    /// One line when something was left as it is, and why.
    pub note: Option<String>,
}

/// Why a step of the switch changed nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SwitchError {
    /// A sentence a player can act on.
    pub message: String,
    /// The detail, for the log.
    pub detail: String,
}

/// How `vpproxy.ini` says the proxy starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProxyMode {
    /// `mode=on` and no `failed=`.
    On,
    /// `mode=off`: the player's off switch.
    Off,
    /// `failed=1`: the patch failed at a start and switched itself off.
    Failed,
}

// ---- shared ------------------------------------------------------------------------------

/// The keys of `config.ini` the switch sets: a release that carries `vp64-package.json` names
/// them there ([`super::Patch64Package::switch`]), and [`Self::default`] is what every release
/// before that sets. Whichever release is in the game says which keys its switch goes off by
/// (ADR-0048).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64SwitchKeys {
    /// The section they are in: `DisableSystems`.
    pub section: String,
    /// The keys the patch sets to 1, in the order the helper lists them.
    pub ours: Vec<String>,
    /// Keys an earlier build of the patch set and this one does not. A side file such a build
    /// wrote still names them; both directions of the switch put them back where `config.ini`
    /// still holds the patch's 1. Never written as ours.
    pub former: Vec<String>,
    /// Of `ours`, those the game's own `config.ini` already ships at 1: a 1 there says nothing
    /// about the patch.
    pub stock_on: Vec<String>,
}

impl Default for Patch64SwitchKeys {
    fn default() -> Self {
        let owned = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect();
        Self {
            section: "DisableSystems".to_owned(),
            ours: owned(&[
                "OverlayDebug",
                "Decal",
                "Forest",
                "FOW",
                "FluidFOW",
                "DistanceFog",
                "YieldIcons",
                "ColorKeyEdit",
            ]),
            former: owned(&[
                "Waves",
                "Minimap",
                "MovementPath",
                "Particle",
                "Combat",
                "Projectile",
            ]),
            stock_on: owned(&["OverlayDebug", "ColorKeyEdit"]),
        }
    }
}

impl Patch64SwitchKeys {
    /// Every key the config.ini routine knows: ours first, then the former ones.
    fn all(&self) -> impl Iterator<Item = &str> {
        self.ours.iter().chain(&self.former).map(String::as_str)
    }

    fn name(&self, index: usize) -> &str {
        self.all().nth(index).unwrap_or("")
    }

    fn count(&self) -> usize {
        self.ours.len() + self.former.len()
    }
}

const OUR_VALUE: &[u8] = b"1";
const ABSENT: &[u8] = b"<absent>";
const CONFIG_SIDE_FILE_NAME: &str = "vp64-config-side.ini";
const CONFIG_SIDE_MAGIC: &[u8] = b"[PlayerValues]";
const OPTIONS_SIDE_FILE_NAME: &str = "vp64-options-side.ini";
const OPTIONS_SIDE_MAGIC: &[u8] = b"[OptionsBefore]";
const RENDERER_KEY: &str = "ServerRenderer";
const RENDERER_SECTION: &str = "Renderer";
const RENDERER_LINE: &[u8] = b"ServerRenderer = 1";
/// The patch does not read a larger options file.
const OPTIONS_MAX_BYTES: usize = 64 * 1024;
const CONFIG_MAX_BYTES: u64 = 64 * 1024 * 1024;

pub(super) fn error(message: impl Into<String>, detail: impl Into<String>) -> SwitchError {
    SwitchError {
        message: message.into(),
        detail: detail.into(),
    }
}

pub(super) fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn join_note(note: &mut Option<String>, more: Option<String>) {
    if let Some(more) = more {
        *note = Some(match note.take() {
            Some(first) => format!("{first}; {more}"),
            None => more,
        });
    }
}

pub(super) fn beside(path: &Path, name: &str) -> PathBuf {
    path.with_file_name(name)
}

pub(super) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn config_side_path(config_ini: &Path) -> PathBuf {
    beside(config_ini, CONFIG_SIDE_FILE_NAME)
}

fn options_side_path(options_ini: &Path) -> PathBuf {
    beside(options_ini, OPTIONS_SIDE_FILE_NAME)
}

/// A whole file; `Ok(None)` when it is not there.
pub(super) fn read_file(path: &Path, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() > limit => {
            return Err(std::io::Error::other(format!(
                "larger than {limit} bytes ({} bytes)",
                meta.len()
            )));
        }
        Ok(_) => {}
        Err(cause) if cause.kind() == ErrorKind::NotFound => return Ok(None),
        Err(cause) => return Err(cause),
    }
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(cause) if cause.kind() == ErrorKind::NotFound => Ok(None),
        Err(cause) => Err(cause),
    }
}

pub(super) fn read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly())
}

/// Write `bytes` to `path` through `path.vp64tmp` and a rename. A read-only target is refused
/// before anything is written.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if read_only(path) {
        return Err(format!("the file is read-only: {}", path.display()));
    }
    let temporary = with_suffix(path, ".vp64tmp");
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temporary)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    written.map_err(|cause| {
        let _ = std::fs::remove_file(&temporary);
        format!("cannot write {}: {cause}", path.display())
    })
}

pub(super) fn remove_if_present(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(cause) if cause.kind() == ErrorKind::NotFound => Ok(()),
        Err(cause) => Err(format!("cannot remove {}: {cause}", path.display())),
    }
}

/// Move a side file that cannot be used out of the way, kept for a report: the helper's `on`
/// would refuse it.
pub(super) fn move_aside(side: &Path) -> String {
    let aside = with_suffix(side, ".unusable");
    match std::fs::rename(side, &aside) {
        Ok(()) => format!("the side file moved to {}", aside.display()),
        Err(cause) => format!("the side file could not be moved aside: {cause}"),
    }
}

/// One line of a text: `[begin, end)` without its line end, `[end, next)` the line end.
#[derive(Debug, Clone, Copy)]
pub(super) struct Line {
    pub(super) begin: usize,
    pub(super) end: usize,
    next: usize,
}

/// Lines ending in `\n`, a `\r` before it belonging to the line end.
pub(super) fn lines_lf(text: &[u8]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let line = match text[at..].iter().position(|&byte| byte == b'\n') {
            Some(offset) => {
                let newline = at + offset;
                let end = if newline > at && text[newline - 1] == b'\r' {
                    newline - 1
                } else {
                    newline
                };
                Line {
                    begin: at,
                    end,
                    next: newline + 1,
                }
            }
            None => Line {
                begin: at,
                end: text.len(),
                next: text.len(),
            },
        };
        at = line.next;
        lines.push(line);
    }
    lines
}

/// Lines ending in `\n`, `\r\n` or `\r`, as the patch's options parser reads them.
fn lines_any(text: &[u8]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let mut end = at;
        while end < text.len() && text[end] != b'\n' && text[end] != b'\r' {
            end += 1;
        }
        let next = if end == text.len() {
            end
        } else if text[end] == b'\r' && text.get(end + 1) == Some(&b'\n') {
            end + 2
        } else {
            end + 1
        };
        lines.push(Line {
            begin: at,
            end,
            next,
        });
        at = next;
    }
    lines
}

fn is_space(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// `[begin, end)` with spaces and tabs trimmed from both ends.
pub(super) fn trimmed(text: &[u8], mut begin: usize, mut end: usize) -> (usize, usize) {
    while begin < end && is_space(text[begin]) {
        begin += 1;
    }
    while end > begin && is_space(text[end - 1]) {
        end -= 1;
    }
    (begin, end)
}

pub(super) fn bom_length(text: &[u8]) -> usize {
    if text.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    }
}

pub(super) fn is_utf16(text: &[u8]) -> bool {
    text.starts_with(&[0xFF, 0xFE]) || text.starts_with(&[0xFE, 0xFF])
}

/// The line end a new line is written with: the file's first one, `\r\n` when it has none.
fn first_line_end_lf(text: &[u8]) -> &'static [u8] {
    match text.iter().position(|&byte| byte == b'\n') {
        Some(at) if at > 0 && text[at - 1] == b'\r' => b"\r\n",
        Some(_) => b"\n",
        None => b"\r\n",
    }
}

fn first_line_end_any(text: &[u8]) -> &'static [u8] {
    match text.iter().position(|&byte| byte == b'\n' || byte == b'\r') {
        Some(at) if text[at] == b'\n' => b"\n",
        Some(at) if text.get(at + 1) == Some(&b'\n') => b"\r\n",
        Some(_) => b"\r",
        None => b"\r\n",
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Lowercase hex only, as the helper writes it.
fn unhex(text: &[u8]) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    text.chunks_exact(2)
        .map(|pair| Some(digit(pair[0])? * 16 + digit(pair[1])?))
        .collect()
}

// ---- config.ini --------------------------------------------------------------------------

/// Where one of the known keys is in `[DisableSystems]`.
#[derive(Debug, Clone)]
struct KeyPlace {
    line: usize,
    value_begin: usize,
    value_end: usize,
    value: Vec<u8>,
}

struct ConfigText {
    text: Vec<u8>,
    lines: Vec<Line>,
    section_header: usize,
    section_end: usize,
    line_end: &'static [u8],
    /// Indexed as [`Patch64SwitchKeys::all`].
    keys: Vec<Option<KeyPlace>>,
    /// Our keys found more than once in the section.
    repeated: Vec<String>,
}

impl ConfigText {
    fn holds_ours(&self, index: usize) -> bool {
        self.keys[index]
            .as_ref()
            .is_some_and(|place| place.value == OUR_VALUE)
    }

    /// The key's value as the side file records it.
    fn recorded_value(&self, index: usize) -> Vec<u8> {
        self.keys[index]
            .as_ref()
            .map_or_else(|| ABSENT.to_vec(), |place| place.value.clone())
    }
}

enum ConfigProblem {
    Missing,
    Unreadable(String),
    NotText(&'static str),
    NoSection,
}

fn read_config(path: &Path, known_keys: &Patch64SwitchKeys) -> Result<ConfigText, ConfigProblem> {
    let text = match read_file(path, CONFIG_MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(ConfigProblem::Missing),
        Err(cause) => return Err(ConfigProblem::Unreadable(cause.to_string())),
    };
    if is_utf16(&text) {
        return Err(ConfigProblem::NotText("it is saved as UTF-16"));
    }
    if text.contains(&0) {
        return Err(ConfigProblem::NotText("it holds NUL bytes"));
    }
    let bom = bom_length(&text);
    let lines = lines_lf(&text);
    let line_end = first_line_end_lf(&text);
    let mut section: Option<(usize, usize)> = None;
    for (index, line) in lines.iter().enumerate() {
        let begin = if index == 0 {
            line.begin + bom
        } else {
            line.begin
        };
        let (begin, end) = trimmed(&text, begin.min(line.end), line.end);
        if end - begin < 2 || text[begin] != b'[' || text[end - 1] != b']' {
            continue;
        }
        let name = &text[begin + 1..end - 1];
        match section {
            None if name.eq_ignore_ascii_case(known_keys.section.as_bytes()) => {
                section = Some((index, lines.len()))
            }
            Some((header, end_line)) if end_line == lines.len() && index > header => {
                section = Some((header, index));
            }
            _ => {}
        }
    }
    let Some((section_header, section_end)) = section else {
        return Err(ConfigProblem::NoSection);
    };
    let mut keys: Vec<Option<KeyPlace>> = vec![None; known_keys.count()];
    let mut repeated = Vec::new();
    for (index, line) in lines
        .iter()
        .enumerate()
        .take(section_end)
        .skip(section_header + 1)
    {
        let (begin, end) = trimmed(&text, line.begin, line.end);
        if begin == end || text[begin] == b';' || text[begin] == b'#' {
            continue;
        }
        let Some(equals) = text[begin..end].iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let equals = begin + equals;
        let (key_begin, key_end) = trimmed(&text, begin, equals);
        let (value_begin, value_end) = trimmed(&text, equals + 1, end);
        let name = &text[key_begin..key_end];
        let Some(known) = known_keys
            .all()
            .position(|key| name.eq_ignore_ascii_case(key.as_bytes()))
        else {
            continue;
        };
        if keys[known].is_some() {
            if known < known_keys.ours.len() {
                repeated.push(known_keys.name(known).to_owned());
            }
            continue;
        }
        keys[known] = Some(KeyPlace {
            line: index,
            value_begin,
            value_end,
            value: text[value_begin..value_end].to_vec(),
        });
    }
    Ok(ConfigText {
        text,
        lines,
        section_header,
        section_end,
        line_end,
        keys,
        repeated,
    })
}

fn config_problem(problem: ConfigProblem, path: &Path) -> SwitchError {
    match problem {
        ConfigProblem::Missing => error(
            "Start Civilization V once, so that it writes its config.ini, then install \
             again.",
            format!(
                "no config.ini at {} (start the game once so that it writes one)",
                path.display()
            ),
        ),
        ConfigProblem::NoSection => error(
            "Start Civilization V once, so that it writes its config.ini, then install \
             again.",
            format!(
                "config.ini has no [DisableSystems] section: {} (start the game once so that it \
                 writes one)",
                path.display()
            ),
        ),
        ConfigProblem::Unreadable(cause) => error(
            "The config.ini file cannot be read. Close any program that has it open, then \
             install again.",
            format!("config.ini: {cause}: {}", path.display()),
        ),
        ConfigProblem::NotText(why) => error(
            "The config.ini file is not plain text, so the 64-bit patch cannot change it. Delete \
             it and start the game once to write a new one.",
            format!("config.ini: {why}: {}", path.display()),
        ),
    }
}

fn repeated_key(config: &ConfigText, path: &Path) -> Option<SwitchError> {
    config.repeated.first().map(|key| {
        error(
            format!(
                "The config.ini file has {key} more than once under [DisableSystems]. Remove \
                 the extra line, then install again."
            ),
            format!(
                "config.ini has key {key} more than once in [DisableSystems]; nothing changed: {}",
                path.display()
            ),
        )
    })
}

enum SideProblem {
    Missing,
    Unusable(String),
}

/// The most keys a side file can add by naming them.
const SIDE_KEYS: usize = 32;

/// `keys`, and as further former keys those only the side file `side` names. The release that
/// wrote it may have set a key `keys` does not know, and its own list is gone once another
/// installer has replaced the pack; the file then says by itself what goes back. One that names
/// more than [`SIDE_KEYS`] such keys adds none, and is unusable as any with a key not known.
fn with_recorded_keys(keys: &Patch64SwitchKeys, side: &Path) -> Patch64SwitchKeys {
    let mut known = keys.clone();
    let Ok(Some(text)) = read_file(side, CONFIG_MAX_BYTES) else {
        return known;
    };
    for line in lines_lf(&text) {
        let line = &text[line.begin..line.end];
        let Some(equals) = line.iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let key = &line[..equals];
        if !is_key_name(key) || known.all().any(|name| name.as_bytes().eq_ignore_ascii_case(key)) {
            continue;
        }
        if known.former.len() == keys.former.len() + SIDE_KEYS {
            return keys.clone();
        }
        known.former.push(lossy(key));
    }
    known
}

fn is_key_name(name: &[u8]) -> bool {
    name.first().is_some_and(u8::is_ascii_alphabetic)
        && name.len() <= 64
        && name.iter().all(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The player's values, indexed as [`Patch64SwitchKeys::all`]: every one of ours, and a former key where an
/// older build recorded one.
fn read_config_side(
    path: &Path,
    keys: &Patch64SwitchKeys,
) -> Result<Vec<Option<Vec<u8>>>, SideProblem> {
    let text = match read_file(path, CONFIG_MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(SideProblem::Missing),
        Err(cause) => return Err(SideProblem::Unusable(cause.to_string())),
    };
    let mut values: Vec<Option<Vec<u8>>> = vec![None; keys.count()];
    let mut magic = false;
    for (number, line) in lines_lf(&text).iter().enumerate() {
        let line_text = &text[line.begin..line.end];
        if line_text.is_empty() || line_text[0] == b';' {
            continue;
        }
        if line_text == CONFIG_SIDE_MAGIC {
            magic = true;
            continue;
        }
        let equals = line_text.iter().position(|&byte| byte == b'=');
        let (Some(equals), true) = (equals, magic) else {
            return Err(SideProblem::Unusable(format!(
                "side file line {} not understood",
                number + 1
            )));
        };
        let (key, value) = (&line_text[..equals], &line_text[equals + 1..]);
        let known = keys.all().position(|name| name.as_bytes() == key);
        match known {
            Some(index)
                if values[index].is_none() && !value.is_empty() && !value.contains(&b'\r') =>
            {
                values[index] = Some(value.to_vec());
            }
            _ => {
                return Err(SideProblem::Unusable(format!(
                    "side file line {}: unknown, repeated or empty key {}",
                    number + 1,
                    lossy(key)
                )));
            }
        }
    }
    if let Some(missing) = (0..keys.ours.len()).find(|&index| values[index].is_none()) {
        return Err(SideProblem::Unusable(format!(
            "side file without key {}",
            keys.name(missing)
        )));
    }
    Ok(values)
}

fn config_side_text(values: &[Option<Vec<u8>>], keys: &Patch64SwitchKeys) -> Vec<u8> {
    let mut text = b"; vp64-config-side.ini: the values of the player for the config.ini keys the Vox \
Populi 64-bit\r\n; patch sets while it is on. Written by the Civ 5 VP Installer, the patch's \
switch; read by \"vp64helper off\".\r\n; Do not edit. <absent> = the key was not in config.ini.\r\n"
        .to_vec();
    text.extend_from_slice(CONFIG_SIDE_MAGIC);
    text.extend_from_slice(b"\r\n");
    for (index, value) in values.iter().enumerate() {
        // Every one of ours; a former key only while an older build's record of it lives.
        let Some(value) = value else { continue };
        text.extend_from_slice(keys.name(index).as_bytes());
        text.push(b'=');
        text.extend_from_slice(value);
        text.extend_from_slice(b"\r\n");
    }
    text
}

/// An edit of one known key's line.
#[derive(Clone)]
enum Edit {
    Keep,
    /// Its value bytes replaced.
    Set(Vec<u8>),
    /// Its line, with the line end, removed.
    Remove,
    /// A `Key = value` line added at the end of the section.
    Add(Vec<u8>),
}

fn apply(config: &ConfigText, edits: &[Edit], keys: &Patch64SwitchKeys) -> Vec<u8> {
    let text = &config.text;
    let mut appended = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        if let Edit::Add(value) = edit {
            appended.extend_from_slice(keys.name(index).as_bytes());
            appended.extend_from_slice(b" = ");
            appended.extend_from_slice(value);
            appended.extend_from_slice(config.line_end);
        }
    }
    // Added lines go after the section's last line that is not blank.
    let mut last_written = config.section_header;
    for index in config.section_header + 1..config.section_end {
        let line = config.lines[index];
        let (begin, end) = trimmed(text, line.begin, line.end);
        if begin < end {
            last_written = index;
        }
    }
    let mut out = Vec::with_capacity(text.len() + appended.len());
    for (index, line) in config.lines.iter().enumerate() {
        let known = config
            .keys
            .iter()
            .position(|place| place.as_ref().is_some_and(|place| place.line == index));
        let edit = known.map_or(&Edit::Keep, |known| &edits[known]);
        match (edit, known.and_then(|known| config.keys[known].as_ref())) {
            (Edit::Remove, Some(_)) => {}
            (Edit::Set(value), Some(place)) => {
                out.extend_from_slice(&text[line.begin..place.value_begin]);
                out.extend_from_slice(value);
                out.extend_from_slice(&text[place.value_end..line.next]);
            }
            _ => out.extend_from_slice(&text[line.begin..line.next]),
        }
        if index == last_written && !appended.is_empty() {
            if line.next == line.end {
                out.extend_from_slice(config.line_end);
            }
            out.extend_from_slice(&appended);
        }
    }
    out
}

/// Put each former key an older build switched off back to its recorded value, where
/// `config.ini` still holds the patch's 1.
fn restore_former(
    config: &ConfigText,
    recorded: &[Option<Vec<u8>>],
    edits: &mut [Edit],
    written: &mut Vec<String>,
    keys: &Patch64SwitchKeys,
) -> bool {
    let mut any = false;
    for index in keys.ours.len()..keys.count() {
        let Some(value) = &recorded[index] else {
            continue;
        };
        if value.as_slice() == OUR_VALUE || !config.holds_ours(index) {
            continue;
        }
        edits[index] = if value.as_slice() == ABSENT {
            Edit::Remove
        } else {
            Edit::Set(value.clone())
        };
        written.push(format!("former:{}", keys.name(index)));
        any = true;
    }
    any
}

fn read_only_config(path: &Path) -> SwitchError {
    error(
        "The config.ini file is read-only. Allow writing to it in its Properties, then install \
         again.",
        format!(
            "config.ini is read-only: {}; nothing changed",
            path.display()
        ),
    )
}

pub(crate) fn config_on(
    config_ini: &Path,
    keys: &Patch64SwitchKeys,
) -> Result<SwitchReport, SwitchError> {
    let side = config_side_path(config_ini);
    let keys = &with_recorded_keys(keys, &side);
    let config =
        read_config(config_ini, keys).map_err(|problem| config_problem(problem, config_ini))?;
    if let Some(refusal) = repeated_key(&config, config_ini) {
        return Err(refusal);
    }
    let (mut recorded, side_existed) = match read_config_side(&side, keys) {
        Ok(values) => (values, true),
        Err(SideProblem::Missing) => (vec![None; keys.count()], false),
        Err(SideProblem::Unusable(why)) => {
            return Err(error(
                "The 64-bit patch keeps a copy of your game settings in vp64-config-side.ini, \
                 beside config.ini, and that file is damaged. Delete it, then install again.",
                format!(
                    "the side file {} cannot be used ({why}); nothing changed",
                    side.display()
                ),
            ));
        }
    };
    // The player's value of each key: today's, unless it holds ours already and the side file
    // says what it was - a key at 1 without a record is the player's own 1.
    let mut side_changed = !side_existed;
    for (index, player) in recorded.iter_mut().enumerate().take(keys.ours.len()) {
        if side_existed && config.holds_ours(index) {
            continue;
        }
        // An empty value (`Decal =`) reads as 0 to the game, and is recorded as 0: the record
        // cannot hold an empty one, and one it cannot read back loses all eight.
        let value = match config.recorded_value(index) {
            value if value.is_empty() => b"0".to_vec(),
            value => value,
        };
        if player.as_ref() != Some(&value) {
            *player = Some(value);
            side_changed = true;
        }
    }
    let mut edits = vec![Edit::Keep; keys.count()];
    let mut report = SwitchReport::default();
    for (index, edit) in edits.iter_mut().enumerate().take(keys.ours.len()) {
        if config.holds_ours(index) {
            continue;
        }
        *edit = if config.keys[index].is_some() {
            Edit::Set(OUR_VALUE.to_vec())
        } else {
            Edit::Add(OUR_VALUE.to_vec())
        };
        report.keys.push(keys.name(index).to_owned());
    }
    let mut change = !report.keys.is_empty();
    if side_existed && restore_former(&config, &recorded, &mut edits, &mut report.keys, keys) {
        change = true;
    }
    if change && read_only(config_ini) {
        return Err(read_only_config(config_ini));
    }
    if side_changed {
        write_atomic(&side, &config_side_text(&recorded, keys)).map_err(|why| {
            error(
                "The 64-bit patch could not save a copy of your game settings beside config.ini. \
                 Check that the folder is not read-only, then press 'Install again' under \
                 'More options'.",
                format!("cannot write the side file: {why}; nothing changed"),
            )
        })?;
    }
    if change && let Err(why) = write_atomic(config_ini, &apply(&config, &edits, keys)) {
        if !side_existed {
            let _ = std::fs::remove_file(&side);
        }
        return Err(error(
            "The config.ini file could not be written. Close any program that has it open, then \
             install again.",
            format!(
                "cannot write config.ini: {why}{}",
                if side_existed {
                    ""
                } else {
                    "; the side file was removed again"
                }
            ),
        ));
    }
    Ok(report)
}

pub(crate) fn config_off(
    config_ini: &Path,
    keys: &Patch64SwitchKeys,
) -> Result<SwitchReport, SwitchError> {
    let side = config_side_path(config_ini);
    let keys = &with_recorded_keys(keys, &side);
    let config =
        read_config(config_ini, keys).map_err(|problem| config_problem(problem, config_ini))?;
    if let Some(refusal) = repeated_key(&config, config_ini) {
        return Err(refusal);
    }
    let recorded = match read_config_side(&side, keys) {
        Ok(values) => values,
        Err(problem) => {
            // No record of the player's values: a key at 1 may be their own, which only the
            // record could tell from the patch's, so nothing is written.
            let mut report = SwitchReport::default();
            let mut left = Vec::new();
            for (index, key) in keys.ours.iter().enumerate() {
                if config.holds_ours(index) && !keys.stock_on.contains(key) {
                    report.keys.push(format!("left:{key}"));
                    left.push(key.as_str());
                }
            }
            let mut note = match problem {
                SideProblem::Missing => format!(
                    "no side file {}: config.ini left as it is, no key written",
                    side.display()
                ),
                SideProblem::Unusable(why) => format!(
                    "side file {} unusable ({why}): config.ini left as it is, no key written; {}",
                    side.display(),
                    move_aside(&side)
                ),
            };
            if !left.is_empty() {
                note.push_str(&format!(
                    "; keys at 1 left as they are: {} (the values of the player, or the patch's if \
                     its side file was lost)",
                    left.join(",")
                ));
            }
            report.note = Some(note);
            return Ok(report);
        }
    };
    let mut edits = vec![Edit::Keep; keys.count()];
    let mut report = SwitchReport::default();
    for (index, key) in keys.ours.iter().enumerate() {
        let player = recorded[index].clone().unwrap_or_else(|| ABSENT.to_vec());
        if !config.holds_ours(index) {
            if player != config.recorded_value(index) {
                report.keys.push(format!("kept:{key}"));
            }
            continue;
        }
        if player.as_slice() == OUR_VALUE {
            continue;
        }
        edits[index] = if player.as_slice() == ABSENT {
            Edit::Remove
        } else {
            Edit::Set(player)
        };
        report.keys.push(key.clone());
    }
    let changed_keys = edits.iter().any(|edit| !matches!(edit, Edit::Keep));
    let former = restore_former(&config, &recorded, &mut edits, &mut report.keys, keys);
    if (changed_keys || former)
        && let Err(why) = write_atomic(config_ini, &apply(&config, &edits, keys))
    {
        return Err(error(
            "Your game settings could not be put back into config.ini. Close any program that has \
             it open, check that it is not read-only, then try again.",
            format!("cannot write config.ini: {why}; the side file is kept"),
        ));
    }
    remove_if_present(&side).map_err(|why| {
        error(
            "Your game settings are back in config.ini, but the copy the 64-bit patch kept could \
             not be removed. Delete vp64-config-side.ini beside config.ini.",
            format!("config.ini restored, but the side file cannot be removed: {why}"),
        )
    })?;
    Ok(report)
}

pub(crate) fn config_status(config_ini: &Path, keys: &Patch64SwitchKeys) -> SwitchState {
    let side = config_side_path(config_ini);
    let keys = &with_recorded_keys(keys, &side);
    let Ok(config) = read_config(config_ini, keys) else {
        return SwitchState::NoFile;
    };
    let ours = (0..keys.ours.len())
        .filter(|&index| config.holds_ours(index))
        .count();
    match read_config_side(&side, keys) {
        Err(SideProblem::Unusable(_)) => SwitchState::Partial,
        // No record: the switch is off. Every key at 1 without one is the patch's settings put
        // there by hand.
        Err(SideProblem::Missing) if ours == keys.ours.len() => SwitchState::Partial,
        Err(SideProblem::Missing) => SwitchState::Off,
        Ok(recorded) => {
            let former_pending = (keys.ours.len()..keys.count()).any(|index| {
                recorded[index]
                    .as_ref()
                    .is_some_and(|value| value.as_slice() != OUR_VALUE)
                    && config.holds_ours(index)
            });
            if ours == keys.ours.len() && config.repeated.is_empty() && !former_pending {
                SwitchState::On
            } else {
                SwitchState::Partial
            }
        }
    }
}

// ---- VP64Options.ini ---------------------------------------------------------------------

/// What the patch's options parser reads from a text for one key.
struct OptionScan {
    lines: Vec<Line>,
    bom: usize,
    line_end: &'static [u8],
    /// The last `Key = ...` line, in any section: the one the parser obeys.
    deciding: Option<usize>,
    /// The deciding line's value, after an inline comment is cut and one pair of quotes taken
    /// off (the quotes kept in `raw`).
    raw: Vec<u8>,
    unquoted: Vec<u8>,
    /// The last commented default line `; Key = <whole number>`, nothing after it.
    commented: Option<usize>,
    /// The first `[section]` header.
    section: Option<usize>,
}

impl OptionScan {
    fn begin(&self, index: usize) -> usize {
        let line = self.lines[index];
        if index == 0 {
            (line.begin + self.bom).min(line.end)
        } else {
            line.begin
        }
    }
}

fn is_whole_number(text: &[u8]) -> bool {
    let digits = text
        .strip_prefix(b"+")
        .or_else(|| text.strip_prefix(b"-"))
        .unwrap_or(text);
    !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
}

/// An optional sign and one to nine digits, as the patch's parser takes a whole number.
fn parse_whole(text: &[u8]) -> Option<i32> {
    let (negative, digits) = match text.first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() || digits.len() > 9 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value = digits
        .iter()
        .fold(0_i32, |value, digit| value * 10 + i32::from(digit - b'0'));
    Some(if negative { -value } else { value })
}

fn scan_options(text: &[u8], key: &str, section: &str) -> OptionScan {
    let mut scan = OptionScan {
        lines: lines_any(text),
        bom: bom_length(text),
        line_end: first_line_end_any(text),
        deciding: None,
        raw: Vec::new(),
        unquoted: Vec::new(),
        commented: None,
        section: None,
    };
    let key = key.as_bytes();
    for index in 0..scan.lines.len() {
        let (begin, end) = trimmed(text, scan.begin(index), scan.lines[index].end);
        if begin == end {
            continue;
        }
        let line = &text[begin..end];
        if line[0] == b';' || line[0] == b'#' {
            // Only the commented default line the patch itself writes counts.
            let (after, _) = trimmed(text, begin + 1, end);
            let rest = &text[after..end];
            if rest.len() >= key.len() && rest[..key.len()].eq_ignore_ascii_case(key) {
                let (equals, _) = trimmed(text, after + key.len(), end);
                if text.get(equals) == Some(&b'=') && equals < end {
                    let (value, _) = trimmed(text, equals + 1, end);
                    if is_whole_number(&text[value..end]) {
                        scan.commented = Some(index);
                    }
                }
            }
            continue;
        }
        if line[0] == b'[' {
            if line.len() >= 2 && line[line.len() - 1] == b']' {
                let (name_begin, name_end) = trimmed(text, begin + 1, end - 1);
                if scan.section.is_none()
                    && text[name_begin..name_end].eq_ignore_ascii_case(section.as_bytes())
                {
                    scan.section = Some(index);
                }
            }
            continue;
        }
        let Some(equals) = line.iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let (key_begin, key_end) = trimmed(text, begin, begin + equals);
        if !text[key_begin..key_end].eq_ignore_ascii_case(key) {
            continue;
        }
        let (value_begin, mut value_end) = trimmed(text, begin + equals + 1, end);
        let quoted_text = text.get(value_begin) == Some(&b'"');
        let closing = quoted_text
            .then(|| {
                text[value_begin + 1..value_end]
                    .iter()
                    .position(|&byte| byte == b'"')
                    .map(|at| value_begin + 1 + at)
            })
            .flatten();
        if let Some(closing) = closing {
            // A quoted text: its inside as written, spaces included; a comment may follow.
            scan.raw = text[value_begin..=closing].to_vec();
            scan.unquoted = text[value_begin + 1..closing].to_vec();
        } else {
            // An inline comment starts at `;` or `#` at the value's start or after a space.
            if let Some(comment) = (value_begin..value_end).find(|&at| {
                (text[at] == b';' || text[at] == b'#')
                    && (at == value_begin || is_space(text[at - 1]))
            }) {
                value_end = trimmed(text, value_begin, comment).1;
            }
            scan.raw = text[value_begin..value_end].to_vec();
            scan.unquoted = scan.raw.clone();
        }
        scan.deciding = Some(index);
    }
    scan
}

/// The whole-number value a scan decides: in range, else the default.
fn decided_value(scan: &OptionScan, min: i32, max: i32, default: i32) -> i32 {
    if scan.deciding.is_none() {
        return default;
    }
    let raw = &scan.raw;
    let inner = if raw.len() >= 2 && raw[0] == b'"' && raw[raw.len() - 1] == b'"' {
        let (begin, end) = trimmed(raw, 1, raw.len() - 1);
        &raw[begin..end]
    } else {
        raw.as_slice()
    };
    parse_whole(inner)
        .filter(|value| (min..=max).contains(value))
        .unwrap_or(default)
}

pub(crate) fn option_value(text: &str, key: &str, min: i32, max: i32, default: i32) -> (i32, bool) {
    let scan = scan_options(text.as_bytes(), key, "");
    (
        decided_value(&scan, min, max, default),
        scan.deciding.is_some(),
    )
}

pub(crate) fn text_option_value(text: &str, key: &str) -> Option<String> {
    let scan = scan_options(text.as_bytes(), key, "");
    scan.deciding.map(|_| lossy(&scan.unquoted))
}

enum OptionsProblem {
    Unreadable(String),
}

/// The options file: `Ok(None)` when there is none.
fn read_options(path: &Path) -> Result<Option<Vec<u8>>, OptionsProblem> {
    let text = match read_file(path, OPTIONS_MAX_BYTES as u64) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(cause) => {
            return Err(OptionsProblem::Unreadable(format!(
                "VP64Options.ini cannot be read or is larger than 64 KB (the patch does not read \
                 such a file): {cause}: {}",
                path.display()
            )));
        }
    };
    if is_utf16(&text) {
        return Err(OptionsProblem::Unreadable(format!(
            "VP64Options.ini is saved as UTF-16 (\"Unicode\"): {}",
            path.display()
        )));
    }
    if text.contains(&0) {
        return Err(OptionsProblem::Unreadable(format!(
            "VP64Options.ini holds NUL bytes; not a text file: {}",
            path.display()
        )));
    }
    Ok(Some(text))
}

fn options_problem(problem: OptionsProblem, then: &str) -> SwitchError {
    let OptionsProblem::Unreadable(detail) = problem;
    error(
        "The VP64Options.ini file cannot be edited. Save it as plain text (UTF-8 or ANSI) under \
         64 KB, or delete it to go back to the default options of the 64-bit patch.",
        format!("{detail}; {then}"),
    )
}

fn read_only_options(path: &Path, then: &str) -> SwitchError {
    error(
        "The VP64Options.ini file is read-only. Allow writing to it in its Properties, then try \
         again.",
        format!("VP64Options.ini is read-only: {}; {then}", path.display()),
    )
}

/// `text` with `line` placed for `key` by the patch's rules: over the deciding line, else over
/// the commented default line, else after the first `[section]`, else at the end under a new
/// `[section]`. Also returns the line replaced, when one was.
fn place_line(text: &[u8], scan: &OptionScan, section: &str, line: &[u8]) -> (Vec<u8>, Vec<u8>) {
    if let Some(index) = scan.deciding.or(scan.commented) {
        let (begin, end) = (scan.begin(index), scan.lines[index].end);
        let mut out = text[..begin].to_vec();
        out.extend_from_slice(line);
        out.extend_from_slice(&text[end..]);
        return (out, text[begin..end].to_vec());
    }
    let mut out;
    if let Some(index) = scan.section {
        let header = scan.lines[index];
        out = text[..header.next].to_vec();
        if header.next == header.end {
            out.extend_from_slice(scan.line_end);
        }
        out.extend_from_slice(line);
        out.extend_from_slice(scan.line_end);
        out.extend_from_slice(&text[header.next..]);
    } else {
        out = text.to_vec();
        if out
            .last()
            .is_some_and(|&byte| byte != b'\n' && byte != b'\r')
        {
            out.extend_from_slice(scan.line_end);
        }
        out.push(b'[');
        out.extend_from_slice(section.as_bytes());
        out.push(b']');
        out.extend_from_slice(scan.line_end);
        out.extend_from_slice(line);
        out.extend_from_slice(scan.line_end);
    }
    (out, Vec::new())
}

fn new_options_file(section: &str, line: &[u8]) -> Vec<u8> {
    let mut out =
        b"; VP64Options.ini - options of the Vox Populi 64-bit patch (written by the Civ 5 VP \
Installer; every option is\r\n; described in OPTIONS.md, shipped with the patch).\r\n\r\n["
            .to_vec();
    out.extend_from_slice(section.as_bytes());
    out.extend_from_slice(b"]\r\n");
    out.extend_from_slice(line);
    out.extend_from_slice(b"\r\n");
    out
}

/// The lines a new options file of an install begins with: those of the patch's own installer,
/// with this one named as the writer, and the release's own `head` under it where it has one.
fn release_options_header(label: &str, head: &[String]) -> Vec<u8> {
    let mut header = format!(
        "; VP64Options.ini - options of the Vox Populi 64-bit patch, written by the Civ 5 VP \
         Installer ({label}).\r\n"
    );
    if head.is_empty() {
        header.push_str(
            "; Every option is described in OPTIONS.md, shipped with the patch. Delete this file \
             to get the full\r\n; file with every option at the next start (this also drops the \
             settings the installer made).\r\n",
        );
    }
    for line in head {
        header.push_str(line);
        header.push_str("\r\n");
    }
    header.into_bytes()
}

/// `text` with `line` placed for its key as the patch's own installer does: over the deciding
/// or the commented default line, else as the last line of `[section]`, else at the end under a
/// new `[section]` with an empty line before it.
fn place_release_line(text: &[u8], scan: &OptionScan, section: &str, line: &[u8]) -> Vec<u8> {
    if scan.deciding.or(scan.commented).is_some() {
        return place_line(text, scan, section, line).0;
    }
    let blank = |index: usize| {
        let (begin, end) = trimmed(text, scan.begin(index), scan.lines[index].end);
        begin == end
    };
    let Some(header) = scan.section else {
        let mut out = text.to_vec();
        if out
            .last()
            .is_some_and(|&byte| byte != b'\n' && byte != b'\r')
        {
            out.extend_from_slice(scan.line_end);
        }
        let last = scan.lines.len().checked_sub(1);
        if last.is_some_and(|last| !blank(last)) {
            out.extend_from_slice(scan.line_end);
        }
        return place_line(&out, scan, section, line).0;
    };
    let is_header = |index: usize| {
        let (begin, end) = trimmed(text, scan.begin(index), scan.lines[index].end);
        end - begin >= 2 && text[begin] == b'[' && text[end - 1] == b']'
    };
    let last = (header + 1..scan.lines.len())
        .take_while(|&index| !is_header(index))
        .filter(|&index| !blank(index))
        .last()
        .unwrap_or(header);
    let after = scan.lines[last];
    let mut out = text[..after.next].to_vec();
    if after.next == after.end {
        out.extend_from_slice(scan.line_end);
    }
    out.extend_from_slice(line);
    out.extend_from_slice(scan.line_end);
    out.extend_from_slice(&text[after.next..]);
    out
}

/// The record the ServerRenderer half keeps of the options file.
struct OptionsSide {
    existed: bool,
    before: Vec<u8>,
    after: Vec<u8>,
    /// The line `on` replaced, without its line end; empty when it added one.
    replaced: Vec<u8>,
}

fn options_side_text(side: &OptionsSide) -> Vec<u8> {
    format!(
        "; vp64-options-side.ini: VP64Options.ini as it was before the patch's switch set \
         [Renderer] ServerRenderer = 1.\r\n; Written by the Civ 5 VP Installer, the patch's switch; \
         read by \"vp64helper off\".\r\n; Do not edit. The files are written as hexadecimal \
         bytes.\r\n[OptionsBefore]\r\nexisted={}\r\nbefore={}\r\nafter={}\r\nreplaced={}\r\n",
        if side.existed { "1" } else { "0" },
        hex(&side.before),
        hex(&side.after),
        hex(&side.replaced)
    )
    .into_bytes()
}

fn read_options_side(path: &Path) -> Result<OptionsSide, SideProblem> {
    let text = match read_file(path, CONFIG_MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(SideProblem::Missing),
        Err(cause) => return Err(SideProblem::Unusable(cause.to_string())),
    };
    const NAMES: [&[u8]; 4] = [b"existed", b"before", b"after", b"replaced"];
    let mut values: [Option<Vec<u8>>; 4] = [None, None, None, None];
    let mut magic = false;
    for (number, line) in lines_lf(&text).iter().enumerate() {
        let line_text = &text[line.begin..line.end];
        if line_text.is_empty() || line_text[0] == b';' {
            continue;
        }
        if line_text == OPTIONS_SIDE_MAGIC && !magic {
            magic = true;
            continue;
        }
        let field = line_text
            .iter()
            .position(|&byte| byte == b'=')
            .filter(|_| magic)
            .and_then(|equals| {
                NAMES
                    .iter()
                    .position(|name| *name == &line_text[..equals])
                    .map(|index| (index, &line_text[equals + 1..]))
            });
        let Some((index, value)) = field.filter(|(index, _)| values[*index].is_none()) else {
            return Err(SideProblem::Unusable(format!(
                "side file line {} not understood",
                number + 1
            )));
        };
        let parsed = if index == 0 {
            (value == b"0" || value == b"1").then(|| value.to_vec())
        } else {
            unhex(value)
        };
        let Some(parsed) = parsed else {
            return Err(SideProblem::Unusable(format!(
                "side file line {}: bad value of {}",
                number + 1,
                lossy(NAMES[index])
            )));
        };
        values[index] = Some(parsed);
    }
    let [Some(existed), Some(before), Some(after), Some(replaced)] = values else {
        return Err(SideProblem::Unusable(
            "side file without a field".to_owned(),
        ));
    };
    if after.is_empty() {
        return Err(SideProblem::Unusable(
            "side file with an empty record of the file on left".to_owned(),
        ));
    }
    Ok(OptionsSide {
        existed: existed == b"1",
        before,
        after,
        replaced,
    })
}

fn renderer_value(text: &[u8]) -> (i32, OptionScan) {
    let scan = scan_options(text, RENDERER_KEY, RENDERER_SECTION);
    (decided_value(&scan, 0, 1, 0), scan)
}

pub(crate) fn renderer_on(options_ini: &Path) -> Result<SwitchReport, SwitchError> {
    let existing =
        read_options(options_ini).map_err(|problem| options_problem(problem, "nothing changed"))?;
    let side = options_side_path(options_ini);
    let earlier = match read_options_side(&side) {
        Ok(record) => Some(record),
        Err(SideProblem::Missing) => None,
        Err(SideProblem::Unusable(why)) => {
            return Err(error(
                "The 64-bit patch keeps a copy of VP64Options.ini in vp64-options-side.ini, \
                 beside it, and that file is damaged. Delete it, then try again.",
                format!(
                    "the side file {} cannot be used ({why}); nothing changed",
                    side.display()
                ),
            ));
        }
    };
    let text = existing.clone().unwrap_or_default();
    let (value, scan) = renderer_value(&text);
    if existing.is_some() && value == 1 && earlier.is_some() {
        return Ok(SwitchReport::default());
    }
    let mut record = OptionsSide {
        existed: existing.is_some(),
        before: text.clone(),
        after: Vec::new(),
        replaced: Vec::new(),
    };
    let out = match (&existing, scan.deciding) {
        // The player's own 1, with no record: recorded, nothing written.
        (Some(_), Some(index)) if value == 1 => {
            record.replaced = text[scan.begin(index)..scan.lines[index].end].to_vec();
            text.clone()
        }
        (None, _) => new_options_file(RENDERER_SECTION, RENDERER_LINE),
        (Some(_), _) => {
            let (out, replaced) = place_line(&text, &scan, RENDERER_SECTION, RENDERER_LINE);
            record.replaced = replaced;
            out
        }
    };
    record.after = out.clone();
    let change = existing.is_none() || out != text;
    if change && existing.is_some() && read_only(options_ini) {
        return Err(read_only_options(options_ini, "nothing changed"));
    }
    write_atomic(&side, &options_side_text(&record)).map_err(|why| {
        error(
            "The 64-bit patch could not save a copy of VP64Options.ini. Check that the folder is \
             not read-only, then try again.",
            format!("cannot write the side file: {why}; nothing changed"),
        )
    })?;
    if change && let Err(why) = write_atomic(options_ini, &out) {
        match &earlier {
            None => {
                let _ = std::fs::remove_file(&side);
            }
            Some(earlier) => {
                let _ = write_atomic(&side, &options_side_text(earlier));
            }
        }
        return Err(error(
            "The VP64Options.ini file could not be written. Close any program that has it open, \
             then try again.",
            format!("cannot write VP64Options.ini: {why}; nothing changed"),
        ));
    }
    let mut report = SwitchReport::default();
    if change {
        report.keys.push(RENDERER_KEY.to_owned());
    }
    Ok(report)
}

pub(crate) fn renderer_off(options_ini: &Path) -> Result<SwitchReport, SwitchError> {
    let side = options_side_path(options_ini);
    let record = match read_options_side(&side) {
        Ok(record) => record,
        Err(problem) => {
            // As for config.ini: without the record a 1 may be the player's own.
            let mut report = SwitchReport::default();
            let one =
                matches!(read_options(options_ini), Ok(Some(text)) if renderer_value(&text).0 == 1);
            let mut note = match problem {
                SideProblem::Missing => format!(
                    "no side file {}: VP64Options.ini left as it is",
                    side.display()
                ),
                SideProblem::Unusable(why) => format!(
                    "side file {} unusable ({why}): VP64Options.ini left as it is; {}",
                    side.display(),
                    move_aside(&side)
                ),
            };
            if one {
                report.keys.push(format!("left:{RENDERER_KEY}"));
                note.push_str(
                    "; ServerRenderer = 1 left as it is (the value of the player, or the patch's if \
                     its side file was lost)",
                );
            }
            report.note = Some(note);
            return Ok(report);
        }
    };
    let existing = read_options(options_ini)
        .map_err(|problem| options_problem(problem, "the side file is kept"))?;
    let mut report = SwitchReport::default();
    let mut write: Option<Vec<u8>> = None;
    let mut remove = false;
    match existing {
        // Untouched since on: as it was, byte for byte.
        Some(text) if text == record.after => {
            if !record.existed {
                remove = true;
            } else if record.before != text {
                write = Some(record.before.clone());
            }
            if remove || write.is_some() {
                report.keys.push(RENDERER_KEY.to_owned());
            }
        }
        None => {
            report.keys.push(format!("kept:{RENDERER_KEY}"));
            report.note =
                Some("VP64Options.ini was removed after on: nothing to put back".to_owned());
        }
        Some(text) => {
            let (_, scan) = renderer_value(&text);
            let decided_by_on = scan
                .deciding
                .filter(|&index| &text[scan.begin(index)..scan.lines[index].end] == RENDERER_LINE);
            if let Some(index) = decided_by_on {
                let line = scan.lines[index];
                let begin = scan.begin(index);
                let mut out = text[..begin].to_vec();
                if record.replaced.is_empty() {
                    out.extend_from_slice(&text[line.next..]);
                } else {
                    out.extend_from_slice(&record.replaced);
                    out.extend_from_slice(&text[line.end..]);
                }
                if out != text {
                    write = Some(out);
                }
                report.keys.push(RENDERER_KEY.to_owned());
                report.note = Some(
                    "VP64Options.ini was changed after on: only its ServerRenderer line put back, \
                     the other changes kept"
                        .to_owned(),
                );
            } else {
                report.keys.push(format!("kept:{RENDERER_KEY}"));
                report.note = Some("ServerRenderer was changed after on: left as it is".to_owned());
            }
        }
    }
    if (remove || write.is_some()) && read_only(options_ini) {
        return Err(read_only_options(options_ini, "the side file is kept"));
    }
    if let Some(out) = &write {
        write_atomic(options_ini, out).map_err(|why| {
            error(
                "The VP64Options.ini file could not be put back. Close any program that has it \
                 open, then try again.",
                format!("cannot write VP64Options.ini: {why}; the side file is kept"),
            )
        })?;
    }
    if remove {
        remove_if_present(options_ini).map_err(|why| {
            error(
                "The VP64Options.ini file could not be removed. Close any program that has it \
                 open, then try again.",
                format!("{why} (on created it); the side file is kept"),
            )
        })?;
    }
    remove_if_present(&side).map_err(|why| {
        error(
            "VP64Options.ini is back as it was, but its saved copy could not be removed. Delete \
             vp64-options-side.ini beside it.",
            format!("VP64Options.ini restored, but the side file cannot be removed: {why}"),
        )
    })?;
    Ok(report)
}

pub(crate) fn renderer_status(options_ini: &Path) -> SwitchState {
    let value = match read_options(options_ini) {
        Ok(Some(text)) => renderer_value(&text).0,
        _ => 0,
    };
    match read_options_side(&options_side_path(options_ini)) {
        Err(SideProblem::Unusable(_)) => SwitchState::Partial,
        Err(SideProblem::Missing) if value == 1 => SwitchState::Partial,
        Err(SideProblem::Missing) => SwitchState::Off,
        Ok(_) if value == 1 => SwitchState::On,
        Ok(_) => SwitchState::Partial,
    }
}

// ---- the whole switch --------------------------------------------------------------------

/// `vp64helper on`: `ServerRenderer = 1` first, then `config.ini`, then `mode=on` and no
/// `failed=` in `vpproxy.ini`; each failure puts back what came before it.
pub(crate) fn switch_on(
    config_ini: &Path,
    proxy_ini: &Path,
    options_ini: &Path,
    keys: &Patch64SwitchKeys,
) -> Result<SwitchReport, SwitchError> {
    if !proxy_ini.is_file() || read_only(proxy_ini) {
        return Err(error(
            "The vpproxy.ini file of the 64-bit patch is missing or read-only, so the patch \
             cannot be switched on. Press 'Install again' under 'More options'.",
            format!(
                "no writable options file at {} (the patch is not installed there); config.ini \
                 not changed",
                proxy_ini.display()
            ),
        ));
    }
    let renderer = renderer_on(options_ini).map_err(|refused| SwitchError {
        detail: format!(
            "VP64Options.ini: {}; config.ini not changed",
            refused.detail
        ),
        ..refused
    })?;
    let config = match config_on(config_ini, keys) {
        Ok(config) => config,
        Err(refused) => {
            let mut detail = format!("config.ini: {}", refused.detail);
            if !renderer.keys.is_empty() {
                detail.push_str(&match renderer_off(options_ini) {
                    Ok(_) => "; VP64Options.ini put back".to_owned(),
                    Err(back) => {
                        format!("; VP64Options.ini could NOT be put back: {}", back.detail)
                    }
                });
            }
            return Err(SwitchError { detail, ..refused });
        }
    };
    let mode = set_proxy_key(proxy_ini, "mode", Some("on"))
        .and_then(|()| set_proxy_key(proxy_ini, "failed", None));
    if let Err(refused) = mode {
        let config_back = config_off(config_ini, keys);
        let options_back = renderer_off(options_ini);
        return Err(SwitchError {
            detail: format!(
                "vpproxy.ini: {}{}{}",
                refused.detail,
                match config_back {
                    Ok(_) => "; config.ini put back".to_owned(),
                    Err(back) => format!("; config.ini could NOT be put back: {}", back.detail),
                },
                match options_back {
                    Ok(_) => "; VP64Options.ini put back".to_owned(),
                    Err(back) =>
                        format!("; VP64Options.ini could NOT be put back: {}", back.detail),
                }
            ),
            ..refused
        });
    }
    let mut report = SwitchReport {
        keys: config.keys,
        note: config.note,
    };
    report.keys.extend(renderer.keys);
    join_note(&mut report.note, renderer.note);
    Ok(report)
}

/// `vp64helper off`: `config.ini` first (nothing else changes when it cannot be put back),
/// then `VP64Options.ini`, then `mode=off` when `proxy_ini` is given and exists.
pub(crate) fn switch_off(
    config_ini: &Path,
    proxy_ini: Option<&Path>,
    options_ini: &Path,
    keys: &Patch64SwitchKeys,
) -> Result<SwitchReport, SwitchError> {
    let config = config_off(config_ini, keys).map_err(|refused| SwitchError {
        detail: format!(
            "config.ini: {}; VP64Options.ini and vpproxy.ini are left as they are",
            refused.detail
        ),
        ..refused
    })?;
    // A failure here still writes mode=off: ServerRenderer means nothing to a start with the
    // patch off.
    let renderer = renderer_off(options_ini);
    if let Some(proxy_ini) = proxy_ini.filter(|path| path.is_file()) {
        set_proxy_key(proxy_ini, "mode", Some("off"))?;
    }
    let renderer = renderer?;
    let mut report = SwitchReport {
        keys: config.keys,
        note: config.note,
    };
    report.keys.extend(renderer.keys);
    join_note(&mut report.note, renderer.note);
    Ok(report)
}

/// The switch off where `config.ini` itself is gone. The settings it held went with it, and
/// the game writes a fresh file at its next start: the record of the player's values has
/// nothing to be put back into, and goes. `VP64Options.ini` is put back as ever.
pub(crate) fn switch_off_without_config(
    config_ini: &Path,
    options_ini: &Path,
) -> Result<SwitchReport, SwitchError> {
    let mut report = renderer_off(options_ini)?;
    let side = config_side_path(config_ini);
    if side.exists() {
        let said = match remove_if_present(&side) {
            Ok(()) => format!(
                "no config.ini: its record {} removed, the game writes a fresh config.ini",
                side.display()
            ),
            Err(cause) => format!("no config.ini; its record {}: {cause}", side.display()),
        };
        join_note(&mut report.note, Some(said));
    }
    Ok(report)
}

/// Whether either side file is beside `config.ini` / `VP64Options.ini`: the switch was turned
/// on and not off again.
pub(crate) fn switch_was_turned_on(config_ini: &Path, options_ini: &Path) -> bool {
    config_side_path(config_ini).exists() || options_side_path(options_ini).exists()
}

// ---- vpproxy.ini -------------------------------------------------------------------------

/// The value of the first `key=value` line of `key`, comments skipped.
fn proxy_value(text: &[u8], key: &str) -> Option<Vec<u8>> {
    lines_lf(text).iter().find_map(|line| {
        let (begin, end) = trimmed(text, line.begin, line.end);
        if begin == end || text[begin] == b'#' || text[begin] == b';' {
            return None;
        }
        let equals = begin + text[begin..end].iter().position(|&byte| byte == b'=')?;
        let (key_begin, key_end) = trimmed(text, begin, equals);
        (&text[key_begin..key_end] == key.as_bytes()).then(|| {
            let (value_begin, value_end) = trimmed(text, equals + 1, end);
            text[value_begin..value_end].to_vec()
        })
    })
}

pub(crate) fn proxy_mode(proxy_ini: &Path) -> Option<ProxyMode> {
    let text = read_file(proxy_ini, CONFIG_MAX_BYTES).ok()??;
    let failed = proxy_value(&text, "failed");
    if failed.is_some_and(|value| !value.is_empty() && value.as_slice() != b"0") {
        return Some(ProxyMode::Failed);
    }
    match proxy_value(&text, "mode") {
        Some(value) if value.eq_ignore_ascii_case(b"off") => Some(ProxyMode::Off),
        _ => Some(ProxyMode::On),
    }
}

/// Set `key=value` in `vpproxy.ini` (the first line of the key replaced, later ones removed,
/// else appended), or remove every line of it when `value` is `None`.
pub(crate) fn set_proxy_key(
    proxy_ini: &Path,
    key: &str,
    value: Option<&str>,
) -> Result<(), SwitchError> {
    let unwritable = |detail: String| {
        error(
            "The vpproxy.ini file of the 64-bit patch could not be written. Close any program \
             that has it open, check that it is not read-only, then try again.",
            detail,
        )
    };
    let text = match read_file(proxy_ini, CONFIG_MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return Err(unwritable(format!(
                "no options file at {}",
                proxy_ini.display()
            )));
        }
        Err(cause) => return Err(unwritable(format!("{}: {cause}", proxy_ini.display()))),
    };
    let line_end = first_line_end_lf(&text);
    let mut out = Vec::with_capacity(text.len() + 16);
    let mut done = false;
    for line in lines_lf(&text) {
        let (begin, end) = trimmed(&text, line.begin, line.end);
        let hit = begin < end
            && text[begin] != b'#'
            && text[begin] != b';'
            && text[begin..end]
                .iter()
                .position(|&byte| byte == b'=')
                .is_some_and(|equals| {
                    let (key_begin, key_end) = trimmed(&text, begin, begin + equals);
                    &text[key_begin..key_end] == key.as_bytes()
                });
        if !hit {
            out.extend_from_slice(&text[line.begin..line.next]);
        } else if let (Some(value), false) = (value, done) {
            out.extend_from_slice(format!("{key}={value}").as_bytes());
            out.extend_from_slice(&text[line.end..line.next]);
            done = true;
        }
    }
    if let (Some(value), false) = (value, done) {
        if out.last().is_some_and(|&byte| byte != b'\n') {
            out.extend_from_slice(line_end);
        }
        out.extend_from_slice(format!("{key}={value}").as_bytes());
        out.extend_from_slice(line_end);
    }
    if out == text {
        return Ok(());
    }
    write_atomic(proxy_ini, &out).map_err(unwritable)
}

// ---- one option's line -------------------------------------------------------------------

/// Write `Key = value` with the placement rules of `vp64helper`: the deciding line replaced;
/// else the commented default line `; Key = <number>`; else after `[section]`; else
/// `[section]` and the line appended; no file: a new one. `value` is written as given (`1`,
/// `"[VP64] "`). `Ok(false)` when the deciding line already holds it.
pub(crate) fn set_option_line(
    options_ini: &Path,
    section: &str,
    key: &str,
    value: &str,
) -> Result<bool, SwitchError> {
    set_option_lines(options_ini, &[(section, key, value.to_owned())])
}

/// Write several options' lines, `(section, key, value)`, each as [`set_option_line`] places one,
/// in one write of the file: a reader of it sees all of them or none. `Ok(false)` when every one
/// is there already.
pub(crate) fn set_option_lines(
    options_ini: &Path,
    lines: &[(&str, &str, String)],
) -> Result<bool, SwitchError> {
    if let Some((section, key, value)) = lines
        .iter()
        .find(|(section, key, value)| !is_plain_line(section, key, value))
    {
        return Err(error(
            "This option cannot be written.",
            format!(
                "set_option_lines: not a plain section, key or value: [{section}] {key} = {value}"
            ),
        ));
    }
    let existing =
        read_options(options_ini).map_err(|problem| options_problem(problem, "nothing changed"))?;
    let mut text = existing.clone();
    for (section, key, value) in lines {
        let line = format!("{key} = {value}");
        text = Some(match text {
            None => new_options_file(section, line.as_bytes()),
            Some(text) => {
                let scan = scan_options(&text, key, section);
                if scan.deciding.is_some() && scan.raw == value.as_bytes() {
                    text
                } else {
                    place_line(&text, &scan, section, line.as_bytes()).0
                }
            }
        });
    }
    let out = match text {
        Some(out) if existing.as_ref() != Some(&out) => out,
        _ => return Ok(false),
    };
    if existing.is_some() && read_only(options_ini) {
        return Err(read_only_options(options_ini, "nothing changed"));
    }
    write_atomic(options_ini, &out).map_err(|why| {
        error(
            "The VP64Options.ini file could not be written. Close any program that has it open, \
             then try again.",
            format!("cannot write VP64Options.ini: {why}; nothing changed"),
        )
    })?;
    Ok(true)
}

/// Whether the three make one line of the file and nothing more.
fn is_plain_line(section: &str, key: &str, value: &str) -> bool {
    let plain_key = !key.is_empty() && !key.bytes().any(|byte| b"=;#[] \t\r\n".contains(&byte));
    let plain_section =
        !section.is_empty() && !section.bytes().any(|byte| b"[]\r\n".contains(&byte));
    plain_key && plain_section && !value.contains(['\r', '\n'])
}

/// Write the lines of a release's option set, `(section, key, value)`, in one write and laid
/// out as the patch's own installer lays them out.
pub(crate) fn set_release_lines(
    options_ini: &Path,
    label: &str,
    head: &[String],
    lines: &[(&str, &str, String)],
) -> Result<(), SwitchError> {
    if lines.is_empty() {
        return Ok(());
    }
    let existing =
        read_options(options_ini).map_err(|problem| options_problem(problem, "nothing changed"))?;
    if existing.is_some() && read_only(options_ini) {
        return Err(read_only_options(options_ini, "nothing changed"));
    }
    let mut text = existing.unwrap_or_else(|| release_options_header(label, head));
    for (section, key, value) in lines {
        let scan = scan_options(&text, key, section);
        text = place_release_line(&text, &scan, section, format!("{key} = {value}").as_bytes());
    }
    write_atomic(options_ini, &text).map_err(|why| {
        error(
            "The VP64Options.ini file could not be written. Close any program that has it open, \
             then try again.",
            format!("cannot write VP64Options.ini: {why}; nothing changed"),
        )
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn keys() -> Patch64SwitchKeys {
        Patch64SwitchKeys::default()
    }

    struct Files {
        _dir: tempfile::TempDir,
        config: PathBuf,
        options: PathBuf,
        proxy: PathBuf,
    }

    fn files() -> Files {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.ini");
        let options = dir.path().join("VP64Options.ini");
        let proxy = dir.path().join("vpproxy.ini");
        Files {
            config,
            options,
            proxy,
            _dir: dir,
        }
    }

    fn read(path: &Path) -> Vec<u8> {
        std::fs::read(path).unwrap()
    }

    fn side(files: &Files) -> PathBuf {
        config_side_path(&files.config)
    }

    /// A stock-shaped config.ini: our keys partly present, other sections around it.
    const STOCK_CRLF: &[u8] = b"; Civ V config\r\n[Video]\r\nFullScreen = 1\r\n\r\n[DisableSystems]\r\n\
OverlayDebug = 1\r\n; a comment\r\nDecal = 0\r\nForest = 0\r\nFOW = 0\r\nRiver = 0\r\nColorKeyEdit = 1\r\n\r\n[Sound]\r\nVolume = 3\r\n";

    #[test]
    fn on_then_off_gives_config_ini_back_byte_for_byte() {
        let cases: [&[u8]; 4] = [
            STOCK_CRLF,
            b"[DisableSystems]\nDecal = 0\nFOW=0\n[Other]\nA = 1\n",
            b"\xEF\xBB\xBF[DisableSystems]\r\nYieldIcons = 0\r\n",
            b"[disablesystems]\r\n  decal   =   0  \r\nfow = 2\r\n", // case and spaces
        ];
        for original in cases {
            let files = files();
            std::fs::write(&files.config, original).unwrap();
            let on = config_on(&files.config, &keys()).unwrap();
            assert!(!on.keys.is_empty());
            assert_eq!(config_status(&files.config, &keys()), SwitchState::On);
            let after = read(&files.config);
            assert_ne!(after, original);
            let off = config_off(&files.config, &keys()).unwrap();
            assert_eq!(off.note, None);
            assert_eq!(read(&files.config), original, "{}", lossy(original));
            assert!(!side(&files).exists());
            assert_eq!(config_status(&files.config, &keys()), SwitchState::Off);
        }
    }

    #[test]
    fn an_empty_value_is_recorded_and_put_back_as_the_0_it_means() {
        let files = files();
        std::fs::write(&files.config, b"[DisableSystems]\r\nDecal =\r\nFOW = 0\r\n").unwrap();
        config_on(&files.config, &keys()).unwrap();
        assert_eq!(config_status(&files.config, &keys()), SwitchState::On);
        let off = config_off(&files.config, &keys()).unwrap();
        assert_eq!(off.note, None, "the record is read back");
        assert_eq!(
            lossy(&read(&files.config)),
            "[DisableSystems]\r\nDecal =0\r\nFOW = 0\r\n"
        );
        assert!(!side(&files).exists());
    }

    #[test]
    fn on_changes_only_the_values_and_appends_absent_keys() {
        let files = files();
        std::fs::write(&files.config, STOCK_CRLF).unwrap();
        config_on(&files.config, &keys()).unwrap();
        let text = lossy(&read(&files.config));
        assert_eq!(
            text,
            "; Civ V config\r\n[Video]\r\nFullScreen = 1\r\n\r\n[DisableSystems]\r\nOverlayDebug = 1\r\n\
; a comment\r\nDecal = 1\r\nForest = 1\r\nFOW = 1\r\nRiver = 0\r\nColorKeyEdit = 1\r\nFluidFOW = 1\r\n\
DistanceFog = 1\r\nYieldIcons = 1\r\n\r\n[Sound]\r\nVolume = 3\r\n"
        );
        let recorded = lossy(&read(&side(&files)));
        assert!(recorded.contains("[PlayerValues]\r\nOverlayDebug=1\r\nDecal=0\r\nForest=0\r\nFOW=0\r\nFluidFOW=<absent>\r\nDistanceFog=<absent>\r\nYieldIcons=<absent>\r\nColorKeyEdit=1\r\n"));
    }

    #[test]
    fn a_second_on_keeps_the_players_values() {
        let files = files();
        std::fs::write(&files.config, STOCK_CRLF).unwrap();
        config_on(&files.config, &keys()).unwrap();
        let recorded = read(&side(&files));
        let switched = read(&files.config);
        assert!(config_on(&files.config, &keys()).unwrap().keys.is_empty());
        assert_eq!(read(&side(&files)), recorded);
        assert_eq!(read(&files.config), switched);
        config_off(&files.config, &keys()).unwrap();
        assert_eq!(read(&files.config), STOCK_CRLF);
    }

    #[test]
    fn a_key_the_player_changed_after_on_is_kept() {
        let files = files();
        std::fs::write(&files.config, STOCK_CRLF).unwrap();
        config_on(&files.config, &keys()).unwrap();
        let edited = lossy(&read(&files.config)).replace("Forest = 1", "Forest = 7");
        std::fs::write(&files.config, &edited).unwrap();
        assert_eq!(config_status(&files.config, &keys()), SwitchState::Partial);
        let off = config_off(&files.config, &keys()).unwrap();
        assert!(off.keys.contains(&"kept:Forest".to_owned()));
        let back = lossy(&read(&files.config));
        assert!(back.contains("Forest = 7"));
        assert!(back.contains("Decal = 0"));
        assert!(!back.contains("FluidFOW"));
    }

    #[test]
    fn off_without_a_side_file_writes_nothing() {
        let files = files();
        let all_on = b"[DisableSystems]\r\nOverlayDebug = 1\r\nDecal = 1\r\nForest = 1\r\nFOW = 1\r\nFluidFOW = 1\r\nDistanceFog = 1\r\nYieldIcons = 1\r\nColorKeyEdit = 1\r\n";
        std::fs::write(&files.config, all_on).unwrap();
        assert_eq!(config_status(&files.config, &keys()), SwitchState::Partial);
        let off = config_off(&files.config, &keys()).unwrap();
        assert_eq!(read(&files.config), all_on);
        assert!(off.note.unwrap().starts_with("no side file"));
        assert!(off.keys.contains(&"left:Decal".to_owned()));
        assert!(!off.keys.contains(&"left:OverlayDebug".to_owned()));
        assert!(!off.keys.contains(&"left:ColorKeyEdit".to_owned()));
    }

    #[test]
    fn an_unusable_side_file_is_moved_aside_by_off_and_refused_by_on() {
        let files = files();
        std::fs::write(&files.config, STOCK_CRLF).unwrap();
        std::fs::write(side(&files), "[PlayerValues]\r\nNotOurs=1\r\n").unwrap();
        assert!(config_on(&files.config, &keys()).is_err());
        assert_eq!(read(&files.config), STOCK_CRLF);
        assert_eq!(config_status(&files.config, &keys()), SwitchState::Partial);
        let off = config_off(&files.config, &keys()).unwrap();
        assert!(off.note.unwrap().contains("unusable"));
        assert!(!side(&files).exists());
        assert!(with_suffix(&side(&files), ".unusable").exists());
        assert_eq!(read(&files.config), STOCK_CRLF);
    }

    #[test]
    fn a_side_file_missing_one_of_our_keys_is_unusable() {
        let files = files();
        std::fs::write(&files.config, STOCK_CRLF).unwrap();
        std::fs::write(side(&files), "[PlayerValues]\r\nDecal=0\r\n").unwrap();
        assert!(config_on(&files.config, &keys()).is_err());
    }

    /// A release that set one more key than the list used now: its side file is enough to put
    /// that key back, by off, and by on for a release without it.
    #[test]
    fn a_key_only_the_side_file_names_goes_back() {
        let mut more = keys();
        more.ours.extend(["River".to_owned(), "Haze".to_owned()]);
        let switched_on = || {
            let files = files();
            std::fs::write(&files.config, STOCK_CRLF).unwrap();
            config_on(&files.config, &more).unwrap();
            let text = lossy(&read(&files.config));
            assert!(text.contains("River = 1\r\n") && text.contains("Haze = 1\r\n"), "{text}");
            files
        };
        let files = switched_on();
        let off = config_off(&files.config, &keys()).unwrap();
        assert_eq!(off.note, None);
        assert_eq!(lossy(&read(&files.config)), lossy(STOCK_CRLF));
        assert!(!side(&files).exists());

        let files = switched_on();
        config_on(&files.config, &keys()).unwrap();
        let text = lossy(&read(&files.config));
        assert!(text.contains("River = 0\r\n") && !text.contains("Haze"), "{text}");
        assert!(text.contains("Decal = 1\r\n"), "{text}");
        assert_eq!(config_status(&files.config, &keys()), SwitchState::On);
        config_off(&files.config, &keys()).unwrap();
        assert_eq!(lossy(&read(&files.config)), lossy(STOCK_CRLF));
    }

    /// Only a well-formed key is taken on the side file's word, once, and not without end.
    #[test]
    fn a_side_file_with_a_key_that_is_none_is_unusable() {
        let many: String = (0..=SIDE_KEYS).map(|at| format!("Key{at}=0\r\n")).collect();
        for lines in [
            "Two Words=0\r\n",
            "9Lives=0\r\n",
            "=0\r\n",
            "River\r\n",
            "River=\r\n",
            "River=0\r\nRiver=0\r\n",
            "River=0\r\nriver=0\r\n",
            "decal=0\r\n",
            &format!("{}=0\r\n", "x".repeat(65)),
            &many,
        ] {
            let files = files();
            std::fs::write(&files.config, STOCK_CRLF).unwrap();
            config_on(&files.config, &keys()).unwrap();
            let switched = read(&files.config);
            let recorded = lossy(&read(&side(&files))) + lines;
            std::fs::write(side(&files), recorded).unwrap();
            assert!(config_on(&files.config, &keys()).is_err(), "{lines:?}");
            let off = config_off(&files.config, &keys()).unwrap();
            assert!(off.note.unwrap().contains("unusable"), "{lines:?}");
            assert_eq!(read(&files.config), switched, "{lines:?}");
            assert!(with_suffix(&side(&files), ".unusable").exists());
        }
    }

    #[test]
    fn former_keys_of_an_older_side_file_go_back() {
        let files = files();
        // An older build set Waves and Combat too.
        let switched = b"[DisableSystems]\r\nOverlayDebug = 1\r\nDecal = 1\r\nForest = 1\r\nFOW = 1\r\nFluidFOW = 1\r\nDistanceFog = 1\r\nYieldIcons = 1\r\nColorKeyEdit = 1\r\nWaves = 1\r\nCombat = 1\r\n";
        std::fs::write(&files.config, switched).unwrap();
        std::fs::write(
            side(&files),
            "; old\r\n[PlayerValues]\r\nOverlayDebug=1\r\nDecal=0\r\nForest=0\r\nFOW=0\r\nFluidFOW=0\r\nDistanceFog=0\r\nYieldIcons=0\r\nColorKeyEdit=1\r\nWaves=0\r\nCombat=<absent>\r\n",
        )
        .unwrap();
        assert_eq!(config_status(&files.config, &keys()), SwitchState::Partial);
        let on = config_on(&files.config, &keys()).unwrap();
        assert_eq!(on.keys, vec!["former:Waves", "former:Combat"]);
        let text = lossy(&read(&files.config));
        assert!(text.contains("Waves = 0") && !text.contains("Combat"));
        assert_eq!(config_status(&files.config, &keys()), SwitchState::On);
        // The record of the former keys lives on in the side file.
        assert!(lossy(&read(&side(&files))).contains("Waves=0"));
        config_off(&files.config, &keys()).unwrap();
        let text = lossy(&read(&files.config));
        assert!(text.contains("Decal = 0") && text.contains("Waves = 0"));
    }

    #[test]
    fn a_repeated_key_or_no_section_refuses() {
        let files = files();
        std::fs::write(
            &files.config,
            b"[DisableSystems]\r\nDecal = 0\r\ndecal = 0\r\n",
        )
        .unwrap();
        let refused = config_on(&files.config, &keys()).unwrap_err();
        assert!(refused.message.contains("Decal"));
        std::fs::write(&files.config, b"[Video]\r\nA = 1\r\n").unwrap();
        assert!(
            config_on(&files.config, &keys())
                .unwrap_err()
                .message
                .starts_with("Start Civilization V once")
        );
        assert_eq!(config_status(&files.config, &keys()), SwitchState::NoFile);
        std::fs::remove_file(&files.config).unwrap();
        assert!(
            config_on(&files.config, &keys())
                .unwrap_err()
                .message
                .starts_with("Start Civilization V once")
        );
        std::fs::write(&files.config, b"\xFF\xFE[\0D\0").unwrap();
        assert!(config_on(&files.config, &keys()).is_err());
        assert!(!side(&files).exists());
    }

    #[test]
    fn a_read_only_config_ini_is_refused_untouched() {
        let files = files();
        std::fs::write(&files.config, STOCK_CRLF).unwrap();
        let mut permissions = std::fs::metadata(&files.config).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&files.config, permissions).unwrap();
        assert!(
            config_on(&files.config, &keys())
                .unwrap_err()
                .message
                .contains("read-only")
        );
        assert!(!side(&files).exists());
        assert_eq!(read(&files.config), STOCK_CRLF);
    }

    /// A side file as the helper itself writes it, with its own header, is put back by our off;
    /// and ours keeps the shape its reader takes: comment lines, the magic, `Key=value`.
    #[test]
    fn side_files_read_both_ways_with_the_helper() {
        let files = files();
        std::fs::write(
            &files.config,
            b"[DisableSystems]\r\nOverlayDebug = 1\r\nDecal = 1\r\nForest = 1\r\nFOW = 1\r\nFluidFOW = 1\r\nDistanceFog = 1\r\nYieldIcons = 1\r\nColorKeyEdit = 1\r\n",
        )
        .unwrap();
        let helpers = "; vp64-config-side.ini: the player's own values of the config.ini keys the Vox Populi 64-bit\r\n\
; patch turned off in it (decision D119). Written by the patch; read by \"vp64helper off\".\r\n\
; Do not edit. <absent> = the key was not in config.ini.\r\n[PlayerValues]\r\n\
OverlayDebug=1\r\nDecal=0\r\nForest=0\r\nFOW=0\r\nFluidFOW=<absent>\r\nDistanceFog=0\r\nYieldIcons=0\r\nColorKeyEdit=1\r\n";
        std::fs::write(side(&files), helpers).unwrap();
        assert_eq!(config_status(&files.config, &keys()), SwitchState::On);
        config_off(&files.config, &keys()).unwrap();
        assert_eq!(
            lossy(&read(&files.config)),
            "[DisableSystems]\r\nOverlayDebug = 1\r\nDecal = 0\r\nForest = 0\r\nFOW = 0\r\nDistanceFog = 0\r\nYieldIcons = 0\r\nColorKeyEdit = 1\r\n"
        );
        let ours = config_side_text(
            &[
                Some(b"1".to_vec()),
                Some(b"0".to_vec()),
                Some(b"0".to_vec()),
                Some(b"0".to_vec()),
                Some(b"<absent>".to_vec()),
                Some(b"0".to_vec()),
                Some(b"0".to_vec()),
                Some(b"1".to_vec()),
                None,
                None,
                None,
                None,
                None,
                None,
            ],
            &keys(),
        );
        let ours = lossy(&ours);
        let body: Vec<&str> = ours
            .split("\r\n")
            .filter(|line| !line.starts_with(';'))
            .collect();
        let theirs: Vec<&str> = helpers
            .split("\r\n")
            .filter(|line| !line.starts_with(';'))
            .collect();
        assert_eq!(body, theirs);
    }

    #[test]
    fn the_server_renderer_line_goes_on_and_back_byte_for_byte() {
        let cases: [&[u8]; 5] = [
            b"[Renderer]\r\n; ServerRenderer = 0\r\nOther = 2\r\n",
            b"[Renderer]\nServerRenderer = 0 ; mine\n",
            b"; options\r\n[Renderer]\r\nOther = 1\r\n",
            b"[Performance]\rHidden = 1",
            // The trap: a help line of another option that looks like the default line.
            b"[Renderer]\r\n; ServerRenderer = 0\r\n; ServerPath: needs (with\r\n; ServerRenderer = 1).\r\nServerPath = 0\r\n",
        ];
        let expected_on: [&[u8]; 5] = [
            b"[Renderer]\r\nServerRenderer = 1\r\nOther = 2\r\n",
            b"[Renderer]\nServerRenderer = 1\n",
            b"; options\r\n[Renderer]\r\nServerRenderer = 1\r\nOther = 1\r\n",
            b"[Performance]\rHidden = 1\r[Renderer]\rServerRenderer = 1\r",
            b"[Renderer]\r\nServerRenderer = 1\r\n; ServerPath: needs (with\r\n; ServerRenderer = 1).\r\nServerPath = 0\r\n",
        ];
        for (original, on) in cases.iter().zip(expected_on) {
            let files = files();
            std::fs::write(&files.options, original).unwrap();
            assert_eq!(
                renderer_on(&files.options).unwrap().keys,
                vec![RENDERER_KEY]
            );
            assert_eq!(lossy(&read(&files.options)), lossy(on));
            assert_eq!(renderer_status(&files.options), SwitchState::On);
            // Idempotent.
            assert!(renderer_on(&files.options).unwrap().keys.is_empty());
            renderer_off(&files.options).unwrap();
            assert_eq!(read(&files.options), *original);
            assert!(!options_side_path(&files.options).exists());
            assert_eq!(renderer_status(&files.options), SwitchState::Off);
        }
    }

    #[test]
    fn without_an_options_file_on_makes_one_and_off_removes_it() {
        let files = files();
        renderer_on(&files.options).unwrap();
        let (value, deciding) =
            option_value(&lossy(&read(&files.options)), "serverrenderer", 0, 1, 0);
        assert_eq!((value, deciding), (1, true));
        renderer_off(&files.options).unwrap();
        assert!(!files.options.exists());
    }

    #[test]
    fn an_options_file_edited_after_on_keeps_the_edit() {
        let files = files();
        let original = b"[Renderer]\r\n; ServerRenderer = 0\r\n";
        std::fs::write(&files.options, original).unwrap();
        renderer_on(&files.options).unwrap();
        let mut edited = read(&files.options);
        edited.extend_from_slice(b"[Extras]\r\nRoadLayout = 2\r\n");
        std::fs::write(&files.options, &edited).unwrap();
        let off = renderer_off(&files.options).unwrap();
        assert!(off.note.unwrap().contains("only its ServerRenderer line"));
        assert_eq!(
            lossy(&read(&files.options)),
            "[Renderer]\r\n; ServerRenderer = 0\r\n[Extras]\r\nRoadLayout = 2\r\n"
        );
        // The player turned it off themselves after on: left.
        renderer_on(&files.options).unwrap();
        let mine = lossy(&read(&files.options)).replace("ServerRenderer = 1", "ServerRenderer = 0");
        std::fs::write(&files.options, &mine).unwrap();
        let off = renderer_off(&files.options).unwrap();
        assert_eq!(off.keys, vec!["kept:ServerRenderer"]);
        assert_eq!(lossy(&read(&files.options)), mine);
    }

    #[test]
    fn the_players_own_one_is_recorded_and_given_back() {
        let files = files();
        let original = b"[Renderer]\r\nServerRenderer = 1\r\n";
        std::fs::write(&files.options, original).unwrap();
        assert_eq!(renderer_status(&files.options), SwitchState::Partial);
        assert!(renderer_on(&files.options).unwrap().keys.is_empty());
        assert!(options_side_path(&files.options).exists());
        renderer_off(&files.options).unwrap();
        assert_eq!(read(&files.options), original);
        // Without a record, off leaves a 1 as it is.
        let off = renderer_off(&files.options).unwrap();
        assert_eq!(off.keys, vec!["left:ServerRenderer"]);
    }

    #[test]
    fn the_options_side_file_is_the_helpers_format() {
        let files = files();
        std::fs::write(&files.options, b"[Renderer]\r\n; ServerRenderer = 0\r\n").unwrap();
        renderer_on(&files.options).unwrap();
        let record = lossy(&read(&options_side_path(&files.options)));
        let fields: Vec<&str> = record
            .split("\r\n")
            .filter(|line| !line.starts_with(';'))
            .collect();
        assert_eq!(
            fields,
            vec![
                "[OptionsBefore]",
                "existed=1",
                &format!("before={}", hex(b"[Renderer]\r\n; ServerRenderer = 0\r\n")),
                &format!("after={}", hex(b"[Renderer]\r\nServerRenderer = 1\r\n")),
                &format!("replaced={}", hex(b"; ServerRenderer = 0")),
                "",
            ]
        );
    }

    #[test]
    fn options_files_the_switch_cannot_edit_are_refused() {
        let files = files();
        std::fs::write(&files.options, b"\xFF\xFE[\0").unwrap();
        assert!(renderer_on(&files.options).is_err());
        std::fs::write(&files.options, vec![b';'; OPTIONS_MAX_BYTES + 1]).unwrap();
        assert!(renderer_on(&files.options).is_err());
        assert!(!options_side_path(&files.options).exists());
    }

    #[test]
    fn the_parser_reads_values_as_the_patch_does() {
        let text = "\u{FEFF}[Renderer]\r\nServerUnits = 1\r\n[Other]\nserverunits = \"0\" # no\rBaked = 300\nBaked2 = -1 ;c\nTitle = \"[VP64] \" ; kept space\n";
        assert_eq!(option_value(text, "ServerUnits", 0, 1, 1), (0, true));
        assert_eq!(option_value(text, "Baked", -1, 128, -1), (-1, true));
        assert_eq!(option_value(text, "Baked2", -1, 128, 5), (-1, true));
        assert_eq!(option_value(text, "Missing", 0, 1, 1), (1, false));
        assert_eq!(text_option_value(text, "Title").as_deref(), Some("[VP64] "));
        assert_eq!(text_option_value(text, "Missing"), None);
        assert_eq!(
            option_value("A = 1234567890\n", "A", 0, i32::MAX, 3),
            (3, true)
        );
    }

    #[test]
    fn a_new_file_begins_with_the_releases_own_words_where_it_has_some() {
        let files = files();
        let head = ["; one".to_owned(), "; two".to_owned()];
        let set = [("Extras", "Lamps", "1".to_owned())];
        set_release_lines(&files.options, "0.2", &head, &set).unwrap();
        let first = "; VP64Options.ini - options of the Vox Populi 64-bit patch, written by the \
                     Civ 5 VP Installer (0.2).\r\n; one\r\n; two\r\n\r\n[Extras]\r\nLamps = 1\r\n";
        assert_eq!(lossy(&read(&files.options)), first);
        // In a file that is there already nothing but the options is written.
        let set = [("Extras", "Rings", "2".to_owned())];
        set_release_lines(&files.options, "0.3", &["; three".to_owned()], &set).unwrap();
        assert_eq!(lossy(&read(&files.options)), format!("{first}Rings = 2\r\n"));
    }

    #[test]
    fn a_releases_options_are_laid_out_as_the_patchs_installer_does() {
        let files = files();
        let set = [
            ("Extras", "AirRebaseFlight", "0".to_owned()),
            ("Extras", "FixUnitPlacement", "1".to_owned()),
            ("Memory", "FreeTerrainReserve", "1".to_owned()),
        ];
        set_release_lines(&files.options, "0.2", &[], &set).unwrap();
        assert_eq!(
            lossy(&read(&files.options)),
            "; VP64Options.ini - options of the Vox Populi 64-bit patch, written by the Civ 5 VP Installer (0.2).\r\n\
             ; Every option is described in OPTIONS.md, shipped with the patch. Delete this file to get the full\r\n\
             ; file with every option at the next start (this also drops the settings the installer made).\r\n\
             \r\n[Extras]\r\nAirRebaseFlight = 0\r\nFixUnitPlacement = 1\r\n\
             \r\n[Memory]\r\nFreeTerrainReserve = 1\r\n"
        );
        // A player's own file: after the section's last line, before the empty one.
        std::fs::write(
            &files.options,
            "[Extras]\nRoadLayout = 1\n\n[Shell]\n; KeepRuns = 3",
        )
        .unwrap();
        set_release_lines(&files.options, "0.2", &[], &set).unwrap();
        assert_eq!(
            lossy(&read(&files.options)),
            "[Extras]\nRoadLayout = 1\nAirRebaseFlight = 0\nFixUnitPlacement = 1\n\n\
             [Shell]\n; KeepRuns = 3\n\n[Memory]\nFreeTerrainReserve = 1\n"
        );
    }

    #[test]
    fn one_options_line_is_placed_by_the_patchs_rules() {
        let files = files();
        set_option_line(&files.options, "Extras", "RoadLayout", "2").unwrap();
        let made = lossy(&read(&files.options));
        assert!(made.ends_with("\r\n\r\n[Extras]\r\nRoadLayout = 2\r\n"));
        assert!(!set_option_line(&files.options, "Extras", "RoadLayout", "2").unwrap());
        std::fs::write(
            &files.options,
            "[Extras]\n; RoadLayout = 0\n; RoadLayout needs (with\n[Shell]\n",
        )
        .unwrap();
        set_option_line(&files.options, "Extras", "RoadLayout", "1").unwrap();
        set_option_line(&files.options, "Shell", "WindowTitlePrefix", "\"\"").unwrap();
        set_option_line(&files.options, "Logs", "KeepRuns", "5").unwrap();
        assert_eq!(
            lossy(&read(&files.options)),
            "[Extras]\nRoadLayout = 1\n; RoadLayout needs (with\n[Shell]\nWindowTitlePrefix = \"\"\n[Logs]\nKeepRuns = 5\n"
        );
        assert_eq!(
            text_option_value(&lossy(&read(&files.options)), "WindowTitlePrefix").as_deref(),
            Some("")
        );
        assert!(set_option_line(&files.options, "Extras", "Bad Key", "1").is_err());
    }

    fn switched_off_tree(files: &Files) {
        std::fs::write(&files.config, STOCK_CRLF).unwrap();
        std::fs::write(&files.options, b"[Renderer]\r\n; ServerRenderer = 0\r\n").unwrap();
        std::fs::write(
            &files.proxy,
            b"# vpproxy.ini\r\nmode=off\r\nfallback_dll=CvGameCore_Expansion2_x86.dll\r\nfailed=1\r\n",
        )
        .unwrap();
    }

    #[test]
    fn the_whole_switch_on_and_off() {
        let files = files();
        switched_off_tree(&files);
        assert_eq!(proxy_mode(&files.proxy), Some(ProxyMode::Failed));
        let on = switch_on(&files.config, &files.proxy, &files.options, &keys()).unwrap();
        assert!(
            on.keys.contains(&"Decal".to_owned()) && on.keys.contains(&RENDERER_KEY.to_owned())
        );
        assert_eq!(proxy_mode(&files.proxy), Some(ProxyMode::On));
        assert_eq!(
            lossy(&read(&files.proxy)),
            "# vpproxy.ini\r\nmode=on\r\nfallback_dll=CvGameCore_Expansion2_x86.dll\r\n"
        );
        assert!(switch_was_turned_on(&files.config, &files.options));
        switch_off(&files.config, Some(&files.proxy), &files.options, &keys()).unwrap();
        assert_eq!(read(&files.config), STOCK_CRLF);
        assert_eq!(
            read(&files.options),
            b"[Renderer]\r\n; ServerRenderer = 0\r\n"
        );
        assert_eq!(proxy_mode(&files.proxy), Some(ProxyMode::Off));
        assert!(!switch_was_turned_on(&files.config, &files.options));
    }

    #[test]
    fn switch_on_without_vpproxy_ini_changes_nothing() {
        let files = files();
        switched_off_tree(&files);
        std::fs::remove_file(&files.proxy).unwrap();
        assert!(switch_on(&files.config, &files.proxy, &files.options, &keys()).is_err());
        assert_eq!(read(&files.config), STOCK_CRLF);
        assert!(!switch_was_turned_on(&files.config, &files.options));
    }

    #[test]
    fn switch_on_puts_the_options_file_back_when_config_ini_refuses() {
        let files = files();
        switched_off_tree(&files);
        std::fs::write(&files.config, b"[Video]\r\n").unwrap();
        let refused = switch_on(&files.config, &files.proxy, &files.options, &keys()).unwrap_err();
        assert!(refused.detail.contains("VP64Options.ini put back"));
        assert_eq!(
            read(&files.options),
            b"[Renderer]\r\n; ServerRenderer = 0\r\n"
        );
        assert!(!switch_was_turned_on(&files.config, &files.options));
    }

    #[test]
    fn switch_off_without_config_ini_changes_nothing_else() {
        let files = files();
        switched_off_tree(&files);
        switch_on(&files.config, &files.proxy, &files.options, &keys()).unwrap();
        let options = read(&files.options);
        std::fs::remove_file(&files.config).unwrap();
        assert!(switch_off(&files.config, Some(&files.proxy), &files.options, &keys()).is_err());
        assert_eq!(read(&files.options), options);
        assert_eq!(proxy_mode(&files.proxy), Some(ProxyMode::On));
    }

    #[test]
    fn vpproxy_ini_keys_are_set_and_removed_keeping_line_ends() {
        let files = files();
        std::fs::write(&files.proxy, b"mode=on\nx64_dir=VP64\nmode=off").unwrap();
        set_proxy_key(&files.proxy, "mode", Some("off")).unwrap();
        assert_eq!(lossy(&read(&files.proxy)), "mode=off\nx64_dir=VP64\n");
        set_proxy_key(&files.proxy, "failed", Some("1")).unwrap();
        assert_eq!(
            lossy(&read(&files.proxy)),
            "mode=off\nx64_dir=VP64\nfailed=1\n"
        );
        set_proxy_key(&files.proxy, "failed", None).unwrap();
        assert_eq!(proxy_mode(&files.proxy), Some(ProxyMode::Off));
        std::fs::write(&files.proxy, b"# no mode line\r\nfailed=0\r\n").unwrap();
        assert_eq!(proxy_mode(&files.proxy), Some(ProxyMode::On));
        assert_eq!(proxy_mode(&files.config), None);
    }
}
