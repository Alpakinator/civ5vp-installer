//! The caps on the game's `GraphicsSettingsDX11.ini`, written here rather than run: what
//! `vp64helper.exe terrain-cap on` and `off` do (ADR-0050), for the settings the release names.
//!
//! The one every release so far needs is `Terrain64Chunks`: at the lowest terrain detail the game
//! takes the number from the file, 4096 as it ships, where every other level caps it at 16; with
//! the patch drawing the map the game then runs out of textures and the icons of its interface
//! turn black. 16 is the game's own value at the other levels, so nothing changes there. The
//! player's number is kept in `vp64-graphics-side.ini` beside the file and put back when the
//! patch goes out; the patch's off switch leaves the cap in.
//!
//! A cap only ever lowers a number, and only the bytes of that number change. A file that cannot
//! be read this way is left as it is and the reason is logged: the patch runs without the cap.

use std::path::{Path, PathBuf};

use super::switch::{
    Line, SwitchError, beside, bom_length, error, is_utf16, lines_lf, lossy, move_aside, read_file,
    read_only, remove_if_present, trimmed, write_atomic,
};

/// The game's graphics settings, beside its `config.ini`.
const GRAPHICS_INI_FILE_NAME: &str = "GraphicsSettingsDX11.ini";
const SIDE_FILE_NAME: &str = "vp64-graphics-side.ini";
const SECTION: &str = "GraphicsDetailSettings";
const KEY: &str = "Terrain64Chunks";
const CAP: u32 = 16;
const SIDE_MAGIC: &[u8] = b"[PlayerValues]";
/// Begins the record's line on a cap other than the usual one.
const SIDE_CAP: &str = "; set ";
const MAX_BYTES: u64 = 64 * 1024;

/// The highest value a release of the patch lets each of some settings of
/// `GraphicsSettingsDX11.ini` have; [`Default`] is what a release that does not say needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64GraphicsCaps {
    pub section: String,
    /// Key and highest value. Empty: the release needs none.
    pub highest: Vec<(String, u32)>,
}

impl Default for Patch64GraphicsCaps {
    fn default() -> Self {
        Self {
            section: SECTION.to_owned(),
            highest: vec![(KEY.to_owned(), CAP)],
        }
    }
}

/// One number the cap is on, as the side file records it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    section: String,
    key: String,
    cap: u32,
    /// The player's own.
    value: Vec<u8>,
}

impl Record {
    fn is_of(&self, section: &str, key: &str) -> bool {
        self.section.eq_ignore_ascii_case(section) && self.key.eq_ignore_ascii_case(key)
    }
}

/// Where in the file a number is.
struct Found {
    begin: usize,
    end: usize,
}

/// A whole number of one to nine digits.
fn number(value: &[u8]) -> Option<u32> {
    if value.is_empty() || value.len() > 9 || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(value).ok()?.parse().ok()
}

/// The file's text; `Ok(None)` when it is not there.
fn read_graphics(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let text = match read_file(path, MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(cause) => return Err(format!("{}: {cause}", path.display())),
    };
    if is_utf16(&text) || text.contains(&0) {
        return Err(format!("{} is not plain text", path.display()));
    }
    Ok(Some(text))
}

/// Where `section`'s `key` has its value in `text`; `Ok(None)` when it has none.
fn find(text: &[u8], section: &str, key: &str) -> Result<Option<Found>, String> {
    let bom = bom_length(text);
    let mut inside = false;
    let mut found = None;
    for (index, line) in lines_lf(text).iter().enumerate() {
        let skip = if index == 0 { bom } else { 0 };
        let (begin, end) = trimmed(text, (line.begin + skip).min(line.end), line.end);
        if end - begin >= 2 && text[begin] == b'[' && text[end - 1] == b']' {
            inside = text[begin + 1..end - 1].eq_ignore_ascii_case(section.as_bytes());
            continue;
        }
        if !inside || begin == end || text[begin] == b';' || text[begin] == b'#' {
            continue;
        }
        let Some(equals) = text[begin..end].iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let (key_begin, key_end) = trimmed(text, begin, begin + equals);
        if !text[key_begin..key_end].eq_ignore_ascii_case(key.as_bytes()) {
            continue;
        }
        if found.is_some() {
            return Err(format!("{GRAPHICS_INI_FILE_NAME} has {key} more than once"));
        }
        let (begin, end) = trimmed(text, begin + equals + 1, end);
        found = Some(Found { begin, end });
    }
    Ok(found)
}

fn with_value(text: &[u8], at: &Found, value: &[u8]) -> Vec<u8> {
    let mut out = text[..at.begin].to_vec();
    out.extend_from_slice(value);
    out.extend_from_slice(&text[at.end..]);
    out
}

/// The record's file. For the usual cap alone it is the helper's own, word for word, so either
/// side reads the other's; any other cap is named in a comment line, so that taking it off needs
/// nothing else.
fn side_text(records: &[Record]) -> Vec<u8> {
    let usual = matches!(records, [one] if one.is_of(SECTION, KEY) && one.cap == CAP);
    let mut out = if usual {
        format!(
            "; {SIDE_FILE_NAME}: the player's own value of {GRAPHICS_INI_FILE_NAME}'s {KEY}, \
             which the Vox Populi\r\n; 64-bit patch set to {CAP}. Written by the patch; read by \
             \"vp64helper terrain-cap off\". Do not edit.\r\n"
        )
    } else {
        let mut out = format!(
            "; {SIDE_FILE_NAME}: the player's own values in {GRAPHICS_INI_FILE_NAME}, which the \
             Vox Populi\r\n; 64-bit patch lowered. Written by the Civ 5 VP Installer. Do not \
             edit.\r\n"
        );
        for record in records {
            out.push_str(&format!(
                "{SIDE_CAP}[{}] {} = {}\r\n",
                record.section, record.key, record.cap
            ));
        }
        out
    };
    out.push_str("[PlayerValues]\r\n");
    for record in records {
        out.push_str(&format!("{}={}\r\n", record.key, lossy(&record.value)));
    }
    out.into_bytes()
}

/// The recorded numbers; none when there is no record.
fn read_side(path: &Path) -> Result<Vec<Record>, String> {
    let text = match read_file(path, MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(Vec::new()),
        Err(cause) => return Err(cause.to_string()),
    };
    let not_understood = |line: &[u8]| format!("line {:?} not understood", lossy(line));
    let mut magic = false;
    let mut caps: Vec<(String, String, u32)> = Vec::new();
    let mut records: Vec<Record> = Vec::new();
    for Line { begin, end, .. } in lines_lf(&text) {
        let line = &text[begin..end];
        if let Some(cap) = line.strip_prefix(SIDE_CAP.as_bytes()).filter(|_| !magic) {
            caps.push(recorded_cap(&lossy(cap)).ok_or_else(|| not_understood(line))?);
            continue;
        }
        if line.is_empty() || line[0] == b';' {
            continue;
        }
        if line == SIDE_MAGIC && !magic {
            magic = true;
            if caps.is_empty() {
                caps.push((SECTION.to_owned(), KEY.to_owned(), CAP));
            }
            continue;
        }
        let read = lossy(line);
        let record = read
            .split_once('=')
            .filter(|(_, value)| magic && number(value.as_bytes()).is_some())
            .and_then(|(key, value)| {
                let (section, key, cap) = caps.iter().find(|(_, known, _)| known == key)?;
                Some(Record {
                    section: section.clone(),
                    key: key.clone(),
                    cap: *cap,
                    value: value.as_bytes().to_vec(),
                })
            })
            .filter(|record| !records.iter().any(|other| other.key == record.key))
            .ok_or_else(|| not_understood(line))?;
        records.push(record);
    }
    if records.len() != caps.len() || records.is_empty() {
        return Err("a value is not in it".to_owned());
    }
    Ok(records)
}

/// `[Section] Key = 12` of a record's line on its cap.
fn recorded_cap(line: &str) -> Option<(String, String, u32)> {
    let (section, rest) = line.strip_prefix('[')?.split_once("] ")?;
    let (key, cap) = rest.split_once(" = ")?;
    let cap = number(cap.as_bytes())?;
    (!section.is_empty() && !key.is_empty()).then(|| (section.to_owned(), key.to_owned(), cap))
}

fn paths(config_ini: &Path) -> (PathBuf, PathBuf) {
    (
        beside(config_ini, GRAPHICS_INI_FILE_NAME),
        beside(config_ini, SIDE_FILE_NAME),
    )
}

/// Put `caps` on the numbers in the file beside `config_ini`: one above its cap becomes the cap,
/// and any other is left as it is. A number an earlier release's cap is on goes by the player's
/// own, which is recorded. `Ok` is one line for the log, `None` when there was nothing to do.
pub(crate) fn cap_on(
    config_ini: &Path,
    caps: &Patch64GraphicsCaps,
) -> Result<Option<String>, SwitchError> {
    let failed = |detail: String| {
        error(
            "The terrain setting of the 64-bit patch could not be written into \
             GraphicsSettingsDX11.ini.",
            detail,
        )
    };
    let (path, side) = paths(config_ini);
    let Some(before) = read_graphics(&path).map_err(failed)? else {
        return Ok(None);
    };
    let recorded = read_side(&side)
        .map_err(|why| failed(format!("{} cannot be used: {why}", side.display())))?;
    let mut text = before.clone();
    let mut said = Vec::new();
    let mut set = |text: &mut Vec<u8>, at: &Found, key: &str, value: &[u8]| {
        said.push(format!(
            "{key} {} -> {}",
            lossy(&text[at.begin..at.end]),
            lossy(value)
        ));
        *text = with_value(text, at, value);
    };
    // A cap this release does not have goes off.
    for record in &recorded {
        let still = |(key, _): &(String, u32)| record.is_of(&caps.section, key);
        if caps.highest.iter().any(still) {
            continue;
        }
        if let Some(at) = find(&text, &record.section, &record.key).map_err(failed)?
            && number(&text[at.begin..at.end]) == Some(record.cap)
        {
            set(&mut text, &at, &record.key, &record.value);
        }
    }
    let mut records = Vec::new();
    for (key, cap) in &caps.highest {
        let Some(at) = find(&text, &caps.section, key).map_err(failed)? else {
            continue;
        };
        let now = text[at.begin..at.end].to_vec();
        // At the cap that was put on it, the player's number is the recorded one. Any other is
        // the player's own, and a record of an older one is out of date.
        let players = recorded
            .iter()
            .find(|record| record.is_of(&caps.section, key) && number(&now) == Some(record.cap))
            .map_or_else(|| now.clone(), |record| record.value.clone());
        let above = number(&players).is_some_and(|value| value > *cap);
        let wanted = if above {
            records.push(Record {
                section: caps.section.clone(),
                key: key.clone(),
                cap: *cap,
                value: players,
            });
            cap.to_string().into_bytes()
        } else {
            players
        };
        if wanted != now {
            set(&mut text, &at, key, &wanted);
        }
    }
    if text != before && read_only(&path) {
        return Err(failed(format!("{} is read-only", path.display())));
    }
    let write_side = |records: &[Record]| {
        if records.is_empty() {
            remove_if_present(&side)
        } else {
            write_atomic(&side, &side_text(records))
        }
    };
    if records != recorded {
        write_side(&records).map_err(failed)?;
    }
    if text == before {
        return Ok(None);
    }
    if let Err(why) = write_atomic(&path, &text) {
        return Err(failed(match write_side(&recorded) {
            Ok(()) => why,
            Err(back) => format!("{why}; the record could not be put back: {back}"),
        }));
    }
    Ok(Some(format!("{} in {}", said.join(", "), path.display())))
}

/// Put the player's numbers back, where the file still holds the cap, and drop the record.
/// Without a record nothing is touched.
pub(crate) fn cap_off(config_ini: &Path) -> Result<Option<String>, SwitchError> {
    let failed = |detail: String| {
        error(
            "Your terrain setting could not be put back into GraphicsSettingsDX11.ini. Close any \
             program that has it open, check that it is not read-only, then try again.",
            detail,
        )
    };
    let (path, side) = paths(config_ini);
    let recorded = match read_side(&side) {
        Ok(recorded) if recorded.is_empty() => return Ok(None),
        Ok(recorded) => recorded,
        Err(why) => {
            return Ok(Some(format!(
                "{} unusable ({why}): {GRAPHICS_INI_FILE_NAME} left as it is; {}",
                side.display(),
                move_aside(&side)
            )));
        }
    };
    // A file that cannot be read for what it holds keeps what it has: no reason to refuse an
    // Uninstall.
    let before = match read_graphics(&path) {
        Ok(before) => before.unwrap_or_default(),
        Err(why) => return Ok(Some(format!("{why}: left as it is; {}", move_aside(&side)))),
    };
    let mut text = before.clone();
    let mut said = Vec::new();
    for Record {
        section,
        key,
        cap,
        value,
    } in &recorded
    {
        // Named twice, there is no telling which one was the player's.
        match find(&text, section, key) {
            Ok(Some(at)) if number(&text[at.begin..at.end]) == Some(*cap) => {
                text = with_value(&text, &at, value);
                said.push(format!("{key} {cap} -> {}", lossy(value)));
            }
            Ok(Some(at)) => said.push(format!(
                "{key} = {} was changed since: kept",
                lossy(&text[at.begin..at.end])
            )),
            Ok(None) => said.push(format!("no {key}: nothing put back")),
            Err(why) => said.push(format!("{why}: left as it is")),
        }
    }
    if text != before {
        write_atomic(&path, &text).map_err(failed)?;
    }
    remove_if_present(&side).map_err(failed)?;
    Ok(Some(format!("{} in {}", said.join(", "), path.display())))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const SHIPPED: &str = "\u{feff}; graphics\r\n[Other]\r\nTerrain64Chunks = 9\r\n\
[GraphicsDetailSettings]\r\nTerrainDetailLevel = 0\r\nterrain64chunks =  4096 \r\nLast = 1";

    fn files(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(GRAPHICS_INI_FILE_NAME), text).unwrap();
        let config = dir.path().join("config.ini");
        (dir, config)
    }

    fn read(dir: &tempfile::TempDir, name: &str) -> String {
        std::fs::read_to_string(dir.path().join(name)).unwrap()
    }

    fn usual_on(config: &Path) -> Result<Option<String>, SwitchError> {
        cap_on(config, &Patch64GraphicsCaps::default())
    }

    fn caps(section: &str, highest: &[(&str, u32)]) -> Patch64GraphicsCaps {
        Patch64GraphicsCaps {
            section: section.to_owned(),
            highest: highest
                .iter()
                .map(|(key, cap)| ((*key).to_owned(), *cap))
                .collect(),
        }
    }

    #[test]
    fn the_cap_goes_on_and_off_byte_for_byte() {
        let (dir, config) = files(SHIPPED);
        assert!(usual_on(&config).unwrap().is_some());
        assert_eq!(
            read(&dir, GRAPHICS_INI_FILE_NAME),
            SHIPPED.replace("4096", "16")
        );
        assert_eq!(
            read(&dir, SIDE_FILE_NAME),
            "; vp64-graphics-side.ini: the player's own value of GraphicsSettingsDX11.ini's \
             Terrain64Chunks, which the Vox Populi\r\n; 64-bit patch set to 16. Written by the \
             patch; read by \"vp64helper terrain-cap off\". Do not edit.\r\n[PlayerValues]\r\n\
             Terrain64Chunks=4096\r\n",
            "the helper's own words, so either side reads the other's"
        );
        assert_eq!(usual_on(&config).unwrap(), None, "capped once");
        assert!(cap_off(&config).unwrap().is_some());
        assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), SHIPPED);
        assert!(!dir.path().join(SIDE_FILE_NAME).exists());
        assert_eq!(cap_off(&config).unwrap(), None);
    }

    #[test]
    fn a_number_at_or_under_the_cap_is_the_players() {
        for value in ["16", "8", "many"] {
            let text = SHIPPED.replace("4096", value);
            let (dir, config) = files(&text);
            assert_eq!(usual_on(&config).unwrap(), None);
            assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), text);
            assert!(!dir.path().join(SIDE_FILE_NAME).exists());
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_any_more_does_not_stop_off() {
        for odd in [
            SHIPPED.replace("4096", "16").repeat(2).into_bytes(),
            b"\xff\xfe[\0".to_vec(),
        ] {
            let (dir, config) = files(SHIPPED);
            usual_on(&config).unwrap();
            std::fs::write(dir.path().join(GRAPHICS_INI_FILE_NAME), &odd).unwrap();
            let said = cap_off(&config).unwrap().unwrap();
            assert!(said.contains("left as it is"), "{said}");
            let left = std::fs::read(dir.path().join(GRAPHICS_INI_FILE_NAME)).unwrap();
            assert_eq!(left, odd);
            assert!(!dir.path().join(SIDE_FILE_NAME).exists());
        }
    }

    #[test]
    fn a_number_changed_after_the_cap_is_kept_by_off() {
        let (dir, config) = files(SHIPPED);
        usual_on(&config).unwrap();
        let changed = SHIPPED.replace("4096", "12");
        std::fs::write(dir.path().join(GRAPHICS_INI_FILE_NAME), &changed).unwrap();
        cap_off(&config).unwrap();
        assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), changed);
        assert!(!dir.path().join(SIDE_FILE_NAME).exists());
    }

    #[test]
    fn a_file_that_cannot_be_edited_is_left_alone() {
        let twice = SHIPPED.replace("Last = 1", "Terrain64Chunks = 5");
        for text in [twice.as_str(), "[GraphicsDetailSettings]\0"] {
            let (dir, config) = files(text);
            assert!(usual_on(&config).is_err());
            assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), text);
            assert!(!dir.path().join(SIDE_FILE_NAME).exists());
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(usual_on(&dir.path().join("config.ini")).unwrap(), None);
    }

    #[test]
    fn an_unusable_record_is_moved_aside_by_off() {
        let (dir, config) = files(SHIPPED);
        std::fs::write(dir.path().join(SIDE_FILE_NAME), "[PlayerValues]\r\nX=1\r\n").unwrap();
        assert!(usual_on(&config).is_err());
        assert!(cap_off(&config).unwrap().is_some());
        assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), SHIPPED);
        assert!(!dir.path().join(SIDE_FILE_NAME).exists());
    }

    /// A release names its own caps, and the record alone is enough to take them off again.
    #[test]
    fn the_caps_a_release_names_go_on_and_off_byte_for_byte() {
        let two = SHIPPED.replace("Last = 1", "Trees = 90\r\nRocks = 3\r\nLast = 1");
        let (dir, config) = files(&two);
        let named = caps(
            "GraphicsDetailSettings",
            &[
                ("Terrain64Chunks", 12),
                ("Trees", 40),
                ("Rocks", 5),
                ("Moss", 1),
            ],
        );
        assert!(cap_on(&config, &named).unwrap().is_some());
        // Rocks is under its cap already, and Moss is not in the file: a cap only lowers.
        assert_eq!(
            read(&dir, GRAPHICS_INI_FILE_NAME),
            two.replace("4096", "12").replace("90", "40")
        );
        assert_eq!(cap_on(&config, &named).unwrap(), None, "capped once");
        assert!(cap_off(&config).unwrap().is_some());
        assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), two);
        assert!(!dir.path().join(SIDE_FILE_NAME).exists());
    }

    /// From one release's caps to another's, the player's own number is what counts.
    #[test]
    fn an_update_to_other_caps_keeps_the_players_number() {
        let usual = Patch64GraphicsCaps::default();
        let lower = caps("GraphicsDetailSettings", &[("Terrain64Chunks", 12)]);
        let higher = caps("GraphicsDetailSettings", &[("Terrain64Chunks", 5000)]);
        let elsewhere = caps("Other", &[("Terrain64Chunks", 7)]);
        for (first, then, stands) in [
            (&usual, &lower, SHIPPED.replace("4096", "12")),
            (&lower, &usual, SHIPPED.replace("4096", "16")),
            (&lower, &higher, SHIPPED.to_owned()),
            (&usual, &caps("Other", &[]), SHIPPED.to_owned()),
            (&usual, &elsewhere, SHIPPED.replace("= 9", "= 7")),
        ] {
            let (dir, config) = files(SHIPPED);
            cap_on(&config, first).unwrap();
            cap_on(&config, then).unwrap();
            assert_eq!(
                read(&dir, GRAPHICS_INI_FILE_NAME),
                stands,
                "{first:?} {then:?}"
            );
            cap_off(&config).unwrap();
            assert_eq!(
                read(&dir, GRAPHICS_INI_FILE_NAME),
                SHIPPED,
                "{first:?} {then:?}"
            );
        }
    }
}
