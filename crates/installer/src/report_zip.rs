//! A bug report written as one .zip (ADR-0037): what the Core listed, deflated, read from where
//! it lies a piece at a time - a Logs folder can be hundreds of megabytes - and only the start
//! and the end of a long log, where the Core cut it.
//!
//! The plainest zip there is, which the Explorer of Windows and every unzipper open: one local
//! header and the deflated data for each member, the sizes and CRC-32 written back into the
//! header once known, then the central directory. Names are UTF-8 (flag bit 11).

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use civ5vp_core::{Packed, ReportPart};
use flate2::Compression;
use flate2::write::DeflateEncoder;

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_ENTRY: u32 = 0x0201_4b50;
const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;
const DEFLATE: u16 = 8;
const UTF8_NAMES: u16 = 1 << 11;
/// Version 2.0: deflate.
const VERSION: u16 = 20;

struct Written {
    name: String,
    crc32: u32,
    compressed: u32,
    size: u32,
    header_at: u32,
    time: (u16, u16),
}

/// Write `parts` into `to` - first as `to.partial`, so a report cut short is never mistaken for
/// one. A file that cannot be read is left out and the rest still written; what it was is said
/// in what comes back: the name of each one left out, and why.
///
/// A write that fails takes its `.partial` with it: left, a report that filled the disk kept it
/// full, each attempt under a new name and nothing ever clearing them (found 2026-12-05).
pub fn write(parts: &[ReportPart], to: &Path) -> io::Result<Vec<(String, String)>> {
    let partial = PathBuf::from(format!("{}.partial", to.display()));
    let written = write_partial(parts, &partial).and_then(|skipped| {
        std::fs::rename(&partial, to)?;
        Ok(skipped)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// Write `parts` into `to`, as [`write`] does, and measure what came out: a bug report has to
/// fit GitHub, and how well its files deflate is known only once they are (ADR-0037).
pub fn pack(parts: &[ReportPart], to: &Path) -> Result<Packed, String> {
    let unreadable = write(parts, to).map_err(|error| error.to_string())?;
    let size = std::fs::metadata(to)
        .map_err(|error| error.to_string())?
        .len();
    Ok(Packed { size, unreadable })
}

fn write_partial(parts: &[ReportPart], partial: &Path) -> io::Result<Vec<(String, String)>> {
    let mut out = BufWriter::new(File::create(partial)?);
    let mut written = Vec::new();
    let mut skipped = Vec::new();
    for part in parts {
        let result = match part {
            ReportPart::Text { name, text } => {
                member(&mut out, name, &mut text.as_bytes(), now_dos())
            }
            ReportPart::File { name, path } => match File::open(path) {
                Ok(mut file) => {
                    let time = modified_dos(&file);
                    member(&mut out, name, &mut file, time)
                }
                Err(error) => Err(error),
            },
            ReportPart::Cut {
                name,
                path,
                head,
                tail,
                end,
                note,
            } => match ends(path, *tail) {
                Ok((time, start, from_tail)) => {
                    let mut data = start
                        .take(*head)
                        .chain(note.as_bytes())
                        .chain(from_tail.take(end.saturating_sub(*tail)));
                    member(&mut out, name, &mut data, time)
                }
                Err(error) => Err(error),
            },
        };
        match result {
            Ok(entry) => written.push(entry),
            // A log the game holds open on Windows, a file gone meanwhile: the report is still
            // worth having without it.
            Err(error) if error.kind() != io::ErrorKind::StorageFull => {
                skipped.push((part.name().to_owned(), error.to_string()));
            }
            Err(error) => return Err(error),
        }
    }
    central_directory(&mut out, &written)?;
    out.flush()?;
    Ok(skipped)
}

/// The two ends of a long text, each read through a handle of its own - one from its start,
/// one from `tail` - and its time. One handle would not do: on Unix a clone shares its position.
fn ends(path: &Path, tail: u64) -> io::Result<((u16, u16), File, File)> {
    let start = File::open(path)?;
    let mut from_tail = File::open(path)?;
    from_tail.seek(SeekFrom::Start(tail))?;
    Ok((modified_dos(&start), start, from_tail))
}

fn modified_dos(file: &File) -> (u16, u16) {
    file.metadata()
        .and_then(|meta| meta.modified())
        .map_or_else(|_| now_dos(), dos_time)
}

fn member(
    out: &mut BufWriter<File>,
    name: &str,
    data: &mut dyn Read,
    time: (u16, u16),
) -> io::Result<Written> {
    let header_at = offset(out)?;
    // The header, sizes and CRC zero for now.
    write_local_header(out, name, time, 0, 0, 0)?;
    let data_at = offset(out)?;
    let mut crc = flate2::Crc::new();
    let mut size: u64 = 0;
    let mut encoder = DeflateEncoder::new(&mut *out, Compression::default());
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = match data.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                // Not a member half there: back to where it began.
                drop(encoder);
                out.flush()?;
                out.get_mut().set_len(u64::from(header_at))?;
                out.seek(SeekFrom::Start(u64::from(header_at)))?;
                return Err(error);
            }
        };
        crc.update(&buffer[..read]);
        size += read as u64;
        encoder.write_all(&buffer[..read])?;
    }
    encoder.finish()?;
    let end = offset(out)?;
    let too_large = || io::Error::other(format!("{name} is larger than a plain zip holds"));
    let size = u32::try_from(size).map_err(|_| too_large())?;
    let compressed = end - data_at;
    out.seek(SeekFrom::Start(u64::from(header_at)))?;
    write_local_header(out, name, time, crc.sum(), compressed, size)?;
    out.seek(SeekFrom::Start(u64::from(end)))?;
    Ok(Written {
        name: name.to_owned(),
        crc32: crc.sum(),
        compressed,
        size,
        header_at,
        time,
    })
}

fn offset(out: &mut BufWriter<File>) -> io::Result<u32> {
    let at = out.stream_position()?;
    u32::try_from(at).map_err(|_| io::Error::other("the report is larger than a plain zip holds"))
}

fn write_local_header(
    out: &mut impl Write,
    name: &str,
    (time, date): (u16, u16),
    crc32: u32,
    compressed: u32,
    size: u32,
) -> io::Result<()> {
    let name_length = u16::try_from(name.len()).map_err(|_| io::Error::other("name too long"))?;
    out.write_all(&LOCAL_HEADER.to_le_bytes())?;
    for half in [VERSION, UTF8_NAMES, DEFLATE, time, date] {
        out.write_all(&half.to_le_bytes())?;
    }
    for word in [crc32, compressed, size] {
        out.write_all(&word.to_le_bytes())?;
    }
    out.write_all(&name_length.to_le_bytes())?;
    out.write_all(&0_u16.to_le_bytes())?;
    out.write_all(name.as_bytes())
}

fn central_directory(out: &mut BufWriter<File>, written: &[Written]) -> io::Result<()> {
    let start = offset(out)?;
    for entry in written {
        let name_length = u16::try_from(entry.name.len()).unwrap_or(u16::MAX);
        out.write_all(&CENTRAL_ENTRY.to_le_bytes())?;
        for half in [VERSION, VERSION, UTF8_NAMES, DEFLATE, entry.time.0, entry.time.1] {
            out.write_all(&half.to_le_bytes())?;
        }
        for word in [entry.crc32, entry.compressed, entry.size] {
            out.write_all(&word.to_le_bytes())?;
        }
        // Name length, extra, comment, disk, internal attributes.
        for half in [name_length, 0, 0, 0, 0] {
            out.write_all(&half.to_le_bytes())?;
        }
        // External attributes, then where the member's header is.
        out.write_all(&0_u32.to_le_bytes())?;
        out.write_all(&entry.header_at.to_le_bytes())?;
        out.write_all(entry.name.as_bytes())?;
    }
    let end = offset(out)?;
    let count = u16::try_from(written.len())
        .map_err(|_| io::Error::other("more members than a plain zip holds"))?;
    out.write_all(&END_OF_CENTRAL_DIRECTORY.to_le_bytes())?;
    for half in [0, 0, count, count] {
        out.write_all(&half.to_le_bytes())?;
    }
    out.write_all(&(end - start).to_le_bytes())?;
    out.write_all(&start.to_le_bytes())?;
    out.write_all(&0_u16.to_le_bytes())
}

fn now_dos() -> (u16, u16) {
    dos_time(std::time::SystemTime::now())
}

/// A time as a zip keeps it - local time, to two seconds, from 1980 - or 1980 itself for one
/// that cannot be said so.
fn dos_time(when: std::time::SystemTime) -> (u16, u16) {
    let Ok(stamp) = jiff::Timestamp::try_from(when) else {
        return (0, 0x21);
    };
    let local = stamp.to_zoned(jiff::tz::TimeZone::system()).datetime();
    let year = local.year();
    if !(1980..=2107).contains(&year) {
        return (0, 0x21);
    }
    // Each part is in range by construction: hours < 24, minutes < 60, and so on.
    let part = |value: i8| u16::try_from(value).unwrap_or(0);
    let time = (part(local.hour()) << 11) | (part(local.minute()) << 5) | (part(local.second()) / 2);
    let date = (u16::try_from(year - 1980).unwrap_or(0) << 9)
        | (part(local.month()) << 5)
        | part(local.day());
    (time, date)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// What the zip says it holds, read back with the help of the standard library only: the
    /// names in the central directory, and each member inflated and checked against its CRC.
    fn read_back(path: &Path) -> Vec<(String, Vec<u8>)> {
        let bytes = std::fs::read(path).unwrap();
        let end = bytes.len() - 22;
        assert_eq!(&bytes[end..end + 4], &END_OF_CENTRAL_DIRECTORY.to_le_bytes());
        let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let count = usize::from(u16_at(end + 10));
        let mut at = u32_at(end + 16) as usize;
        let mut members = Vec::new();
        for _ in 0..count {
            assert_eq!(u32_at(at), CENTRAL_ENTRY);
            let crc = u32_at(at + 16);
            let compressed = u32_at(at + 20) as usize;
            let name_length = usize::from(u16_at(at + 28));
            let header = u32_at(at + 42) as usize;
            let name = String::from_utf8(bytes[at + 46..at + 46 + name_length].to_vec()).unwrap();
            let local_name = usize::from(u16_at(header + 26));
            assert_eq!(u32_at(header + 14), crc, "the local header has the CRC too");
            let data = header + 30 + local_name;
            let mut inflated = Vec::new();
            flate2::read::DeflateDecoder::new(&bytes[data..data + compressed])
                .read_to_end(&mut inflated)
                .unwrap();
            let mut check = flate2::Crc::new();
            check.update(&inflated);
            assert_eq!(check.sum(), crc, "{name}");
            members.push((name, inflated));
            at += 46 + name_length;
        }
        members
    }

    #[test]
    fn a_report_holds_its_texts_and_files_and_leaves_out_what_cannot_be_read() {
        let dir = std::env::temp_dir().join(format!("report-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("Lua.log");
        let big: Vec<u8> = (0..600_000_u32).flat_map(|n| (n % 251).to_le_bytes()).collect();
        std::fs::write(&log, &big).unwrap();
        let parts = [
            ReportPart::Text {
                name: "report.txt".to_owned(),
                text: "Vox Populi bug report ✓\n".to_owned(),
            },
            ReportPart::File {
                name: "Logs/Lua.log".to_owned(),
                path: log,
            },
            ReportPart::File {
                name: "crashlogs/gone.dmp".to_owned(),
                path: dir.join("gone.dmp"),
            },
        ];
        let zip = dir.join("report.zip");
        let skipped = write(&parts, &zip).unwrap();
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].0, "crashlogs/gone.dmp");
        let members = read_back(&zip);
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].0, "report.txt");
        assert_eq!(members[0].1, "Vox Populi bug report ✓\n".as_bytes());
        assert_eq!(members[1].0, "Logs/Lua.log");
        assert_eq!(members[1].1, big);
        assert!(!dir.join("report.zip.partial").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A long log cut by the Core is its start, the line that says what is left out, and its
    /// end, each read from its own place in the file; what was written is measured.
    #[test]
    fn a_cut_log_holds_its_start_the_note_and_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("render.log");
        let text: Vec<u8> = (0..50_000_u32)
            .flat_map(|line| format!("line {line}\r\n").into_bytes())
            .collect();
        std::fs::write(&log, &text).unwrap();
        let end = text.len() as u64;
        let (head, tail) = (1_000, end - 2_000);
        let note = "[left out]\r\n";
        let parts = [ReportPart::Cut {
            name: "Logs/render.log".to_owned(),
            path: log,
            head,
            tail,
            end,
            note: note.to_owned(),
        }];
        let zip = dir.path().join("report.zip");
        let packed = pack(&parts, &zip).unwrap();
        assert_eq!(packed.size, std::fs::metadata(&zip).unwrap().len());
        assert!(packed.unreadable.is_empty());
        let mut expected = text[..1_000].to_vec();
        expected.extend_from_slice(note.as_bytes());
        expected.extend_from_slice(&text[text.len() - 2_000..]);
        assert_eq!(read_back(&zip), [("Logs/render.log".to_owned(), expected)]);
    }

    /// Logs that deflate far worse than logs do - random bytes - make a first zip over the
    /// limit; the second is made smaller by the measure of the first, fits, and holds what a
    /// report needs.
    #[test]
    fn a_report_over_the_limit_is_made_again_until_it_fits() {
        let dir = tempfile::tempdir().unwrap();
        let documents = dir.path().join("Documents");
        let folders = civ5vp_core::GameFolders {
            mods: documents.join("MODS"),
            dlc: dir.path().join("game/Assets/DLC"),
            text: documents.join("Text"),
            game_root: dir.path().join("game"),
        };
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut noise = |length: usize| -> Vec<u8> {
            (0..length)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    (seed >> 24) as u8
                })
                .collect()
        };
        for (relative, length) in [
            ("Logs/Lua.log", 300_000),
            ("Logs/shell_composite.20261219-104759.log", 1_500_000),
            ("Logs/VP64/run/20261220-214345-300-1/render.log", 1_000_000),
        ] {
            let path = documents.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, noise(length)).unwrap();
        }
        let core = crate::placeholder::core(dir.path().join("app-data"));
        let zip = dir.path().join("report.zip");
        let limit = 750_000;
        let mut sizes = Vec::new();
        let made = core
            .pack_bug_report(&folders, "Made by a test.", None, limit, &mut |parts| {
                let packed = pack(parts, &zip)?;
                sizes.push(packed.size);
                Ok(packed)
            })
            .unwrap();
        assert!(sizes[0] > limit, "{sizes:?}");
        assert!(made.attempts > 1 && made.fits && made.size <= limit, "{made:?}");
        assert_eq!(made.size, std::fs::metadata(&zip).unwrap().len());
        let names: Vec<String> = read_back(&zip).into_iter().map(|(name, _)| name).collect();
        for needed in [
            "report.txt",
            "mods-table.txt",
            "Logs/Lua.log",
            "Logs/VP64/run/20261220-214345-300-1/render.log",
        ] {
            assert!(names.iter().any(|name| name == needed), "{needed}: {names:?}");
        }
    }

    /// A write that fails takes its `.partial` with it: left, a report that filled the disk
    /// kept it full (found 2026-12-05). Here the last step fails: a folder holds the name.
    #[test]
    fn a_report_that_fails_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("report-zip-fails-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let zip = dir.join("report.zip");
        std::fs::create_dir_all(zip.join("in the way")).unwrap();
        let parts = [ReportPart::Text {
            name: "report.txt".to_owned(),
            text: "text".to_owned(),
        }];
        assert!(write(&parts, &zip).is_err());
        assert!(!dir.join("report.zip.partial").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
