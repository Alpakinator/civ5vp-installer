//! The cap on `Terrain64Chunks` in the game's `GraphicsSettingsDX11.ini`, written here rather
//! than run: what `vp64helper.exe terrain-cap on` and `off` do (ADR-0048).
//!
//! At the lowest terrain detail the game takes the number from the file, 4096 as it ships,
//! where every other level caps it at 16; with the patch drawing the map the game then runs out
//! of textures and the icons of its interface turn black. 16 is the game's own value at the
//! other levels, so nothing changes there. The player's number is kept in
//! `vp64-graphics-side.ini` beside the file and put back when the patch goes out; the patch's
//! off switch leaves the cap in.
//!
//! Only the bytes of that one number change. A file that cannot be read this way is left as it
//! is and the reason is logged: the patch runs without the cap.

use std::path::{Path, PathBuf};

use super::switch::{
    Line, SwitchError, beside, bom_length, error, is_utf16, lines_lf, lossy, move_aside, read_file,
    read_only, remove_if_present, trimmed, write_atomic,
};

/// The game's graphics settings, beside its `config.ini`.
const GRAPHICS_INI_FILE_NAME: &str = "GraphicsSettingsDX11.ini";
const SIDE_FILE_NAME: &str = "vp64-graphics-side.ini";
const SECTION: &[u8] = b"GraphicsDetailSettings";
const KEY: &str = "Terrain64Chunks";
const CAP: u32 = 16;
const SIDE_MAGIC: &[u8] = b"[PlayerValues]";
const MAX_BYTES: u64 = 64 * 1024;

/// The number's line, where the file has one.
struct Graphics {
    text: Vec<u8>,
    count: usize,
    value_begin: usize,
    value_end: usize,
}

impl Graphics {
    fn value(&self) -> &[u8] {
        &self.text[self.value_begin..self.value_end]
    }

    fn with_value(&self, value: &[u8]) -> Vec<u8> {
        let mut out = self.text[..self.value_begin].to_vec();
        out.extend_from_slice(value);
        out.extend_from_slice(&self.text[self.value_end..]);
        out
    }
}

/// A whole number of one to nine digits.
fn number(value: &[u8]) -> Option<u32> {
    if value.is_empty() || value.len() > 9 || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(value).ok()?.parse().ok()
}

/// The file read; `Ok(None)` when it is not there.
fn read_graphics(path: &Path) -> Result<Option<Graphics>, String> {
    let text = match read_file(path, MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(cause) => return Err(format!("{}: {cause}", path.display())),
    };
    if is_utf16(&text) || text.contains(&0) {
        return Err(format!("{} is not plain text", path.display()));
    }
    let bom = bom_length(&text);
    let mut inside = false;
    let mut found = Graphics {
        text: Vec::new(),
        count: 0,
        value_begin: 0,
        value_end: 0,
    };
    for (index, line) in lines_lf(&text).iter().enumerate() {
        let skip = if index == 0 { bom } else { 0 };
        let (begin, end) = trimmed(&text, (line.begin + skip).min(line.end), line.end);
        if end - begin >= 2 && text[begin] == b'[' && text[end - 1] == b']' {
            inside = text[begin + 1..end - 1].eq_ignore_ascii_case(SECTION);
            continue;
        }
        if !inside || begin == end || text[begin] == b';' || text[begin] == b'#' {
            continue;
        }
        let Some(equals) = text[begin..end].iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let (key_begin, key_end) = trimmed(&text, begin, begin + equals);
        if !text[key_begin..key_end].eq_ignore_ascii_case(KEY.as_bytes()) {
            continue;
        }
        if found.count == 0 {
            (found.value_begin, found.value_end) = trimmed(&text, begin + equals + 1, end);
        }
        found.count += 1;
    }
    if found.count > 1 {
        return Err(format!("{} has {KEY} more than once", path.display()));
    }
    found.text = text;
    Ok(Some(found))
}

fn side_text(value: &[u8]) -> Vec<u8> {
    format!(
        "; {SIDE_FILE_NAME}: the player's own value of {GRAPHICS_INI_FILE_NAME}'s {KEY}, which \
         the Vox Populi\r\n; 64-bit patch set to {CAP}. Written by the patch; read by \
         \"vp64helper terrain-cap off\". Do not edit.\r\n[PlayerValues]\r\n{KEY}={}\r\n",
        lossy(value)
    )
    .into_bytes()
}

/// The recorded number; `Ok(None)` when there is no record.
fn read_side(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let text = match read_file(path, MAX_BYTES) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(cause) => return Err(cause.to_string()),
    };
    let mut magic = false;
    let mut value = None;
    let prefix = format!("{KEY}=");
    for Line { begin, end, .. } in lines_lf(&text) {
        let line = &text[begin..end];
        if line.is_empty() || line[0] == b';' {
            continue;
        }
        if line == SIDE_MAGIC && !magic {
            magic = true;
            continue;
        }
        match line.strip_prefix(prefix.as_bytes()) {
            Some(recorded) if magic && value.is_none() && number(recorded).is_some() => {
                value = Some(recorded.to_vec());
            }
            _ => return Err(format!("line {:?} not understood", lossy(line))),
        }
    }
    value.map(Some).ok_or_else(|| format!("no {KEY} in it"))
}

fn paths(config_ini: &Path) -> (PathBuf, PathBuf) {
    (
        beside(config_ini, GRAPHICS_INI_FILE_NAME),
        beside(config_ini, SIDE_FILE_NAME),
    )
}

/// Cap the number in the file beside `config_ini`. `Ok` is one line for the log, `None` when
/// there was nothing to do.
pub(crate) fn cap_on(config_ini: &Path) -> Result<Option<String>, SwitchError> {
    let failed = |detail: String| {
        error(
            "The terrain setting of the 64-bit patch could not be written into \
             GraphicsSettingsDX11.ini.",
            detail,
        )
    };
    let (path, side) = paths(config_ini);
    let Some(graphics) = read_graphics(&path).map_err(failed)? else {
        return Ok(None);
    };
    let recorded = read_side(&side)
        .map_err(|why| failed(format!("{} cannot be used: {why}", side.display())))?;
    if graphics.count == 0 {
        return Ok(None);
    }
    let above = number(graphics.value()).is_some_and(|value| value > CAP);
    if !above {
        // At the cap with a record: capped already. Anything else is the player's own number,
        // and a record of an older one is out of date.
        if recorded.is_some() && number(graphics.value()) != Some(CAP) {
            remove_if_present(&side).map_err(failed)?;
        }
        return Ok(None);
    }
    if read_only(&path) {
        return Err(failed(format!("{} is read-only", path.display())));
    }
    write_atomic(&side, &side_text(graphics.value())).map_err(failed)?;
    if let Err(why) = write_atomic(&path, &graphics.with_value(CAP.to_string().as_bytes())) {
        let back = match &recorded {
            Some(recorded) => write_atomic(&side, &side_text(recorded)),
            None => remove_if_present(&side),
        };
        return Err(failed(match back {
            Ok(()) => why,
            Err(back) => format!("{why}; the record could not be put back: {back}"),
        }));
    }
    Ok(Some(format!(
        "{KEY} {} -> {CAP} in {}",
        lossy(graphics.value()),
        path.display()
    )))
}

/// Put the player's number back, where the file still holds the cap, and drop the record.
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
        Ok(Some(recorded)) => recorded,
        Ok(None) => return Ok(None),
        Err(why) => {
            return Ok(Some(format!(
                "{} unusable ({why}): {GRAPHICS_INI_FILE_NAME} left as it is; {}",
                side.display(),
                move_aside(&side)
            )));
        }
    };
    let said = match read_graphics(&path).map_err(failed)? {
        Some(graphics) if graphics.count == 1 && number(graphics.value()) == Some(CAP) => {
            write_atomic(&path, &graphics.with_value(&recorded)).map_err(failed)?;
            format!("{KEY} {CAP} -> {} in {}", lossy(&recorded), path.display())
        }
        Some(graphics) if graphics.count == 1 => format!(
            "{KEY} = {} was changed since: kept",
            lossy(graphics.value())
        ),
        _ => format!("no {KEY} in {}: nothing put back", path.display()),
    };
    remove_if_present(&side).map_err(failed)?;
    Ok(Some(said))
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

    #[test]
    fn the_cap_goes_on_and_off_byte_for_byte() {
        let (dir, config) = files(SHIPPED);
        assert!(cap_on(&config).unwrap().is_some());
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
        assert_eq!(cap_on(&config).unwrap(), None, "capped once");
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
            assert_eq!(cap_on(&config).unwrap(), None);
            assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), text);
            assert!(!dir.path().join(SIDE_FILE_NAME).exists());
        }
    }

    #[test]
    fn a_number_changed_after_the_cap_is_kept_by_off() {
        let (dir, config) = files(SHIPPED);
        cap_on(&config).unwrap();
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
            assert!(cap_on(&config).is_err());
            assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), text);
            assert!(!dir.path().join(SIDE_FILE_NAME).exists());
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(cap_on(&dir.path().join("config.ini")).unwrap(), None);
    }

    #[test]
    fn an_unusable_record_is_moved_aside_by_off() {
        let (dir, config) = files(SHIPPED);
        std::fs::write(dir.path().join(SIDE_FILE_NAME), "[PlayerValues]\r\nX=1\r\n").unwrap();
        assert!(cap_on(&config).is_err());
        assert!(cap_off(&config).unwrap().is_some());
        assert_eq!(read(&dir, GRAPHICS_INI_FILE_NAME), SHIPPED);
        assert!(!dir.path().join(SIDE_FILE_NAME).exists());
    }
}
