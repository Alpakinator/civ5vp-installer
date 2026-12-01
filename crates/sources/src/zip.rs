//! A zip file's members, written out: what a folder downloaded from Dropbox arrives as.
//!
//! The central directory at the end of the file says what there is; each member is stored or
//! deflated. Read from the file where it lies - a mod can be hundreds of megabytes - and
//! every member's length and CRC-32 checked as it is written.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// One member of the archive, as its central directory describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Member {
    /// With `/` between folders; a folder's own entry ends in one.
    pub(crate) name: String,
    method: u16,
    crc32: u32,
    compressed: u64,
    pub(crate) size: u64,
    header_at: u64,
}

impl Member {
    pub(crate) fn is_directory(&self) -> bool {
        self.name.ends_with('/')
    }
}

const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;
const ZIP64_LOCATOR: u32 = 0x0706_4b50;
const ZIP64_END: u32 = 0x0606_4b50;
const CENTRAL_ENTRY: u32 = 0x0201_4b50;
const LOCAL_HEADER: u32 = 0x0403_4b50;
/// The end record, and the longest comment that can follow it.
const TAIL: u64 = 22 + 65_535;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn read_at(file: &mut fs::File, at: u64, length: u64) -> Result<Vec<u8>, String> {
    let length = usize::try_from(length).map_err(|_| "too long to read".to_owned())?;
    let mut bytes = vec![0_u8; length];
    file.seek(SeekFrom::Start(at))
        .and_then(|_| file.read_exact(&mut bytes))
        .map_err(|error| format!("read {length} bytes at {at}: {error}"))?;
    Ok(bytes)
}

/// Every member the archive's central directory lists.
pub(crate) fn members(file: &mut fs::File) -> Result<Vec<Member>, String> {
    let length = file
        .metadata()
        .map_err(|error| format!("its length: {error}"))?
        .len();
    let tail_at = length.saturating_sub(TAIL);
    let tail = read_at(file, tail_at, length - tail_at)?;
    let end = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|at| u32_at(&tail, *at) == Some(END_OF_CENTRAL_DIRECTORY))
        .ok_or("not a zip file: no end record")?;
    let short = "the end record is cut short";
    let mut count = u64::from(u16_at(&tail, end + 10).ok_or(short)?);
    let mut directory_length = u64::from(u32_at(&tail, end + 12).ok_or(short)?);
    let mut directory_at = u64::from(u32_at(&tail, end + 16).ok_or(short)?);
    // A big archive says so in a second end record, pointed at from just before the first.
    if (count == 0xFFFF || directory_at == 0xFFFF_FFFF || directory_length == 0xFFFF_FFFF)
        && end >= 20
        && u32_at(&tail, end - 20) == Some(ZIP64_LOCATOR)
    {
        let at = u64_at(&tail, end - 12).ok_or(short)?;
        let record = read_at(file, at, 56)?;
        if u32_at(&record, 0) != Some(ZIP64_END) {
            return Err("its 64-bit end record is not where it says".to_owned());
        }
        count = u64_at(&record, 32).ok_or(short)?;
        directory_length = u64_at(&record, 40).ok_or(short)?;
        directory_at = u64_at(&record, 48).ok_or(short)?;
    }
    if directory_at.saturating_add(directory_length) > length {
        return Err("its directory lies outside the file".to_owned());
    }
    let directory = read_at(file, directory_at, directory_length)?;
    let cut = "its directory is cut short";
    let mut found = Vec::new();
    let mut at = 0_usize;
    for _ in 0..count {
        if u32_at(&directory, at) != Some(CENTRAL_ENTRY) {
            return Err("its directory holds something that is not an entry".to_owned());
        }
        let method = u16_at(&directory, at + 10).ok_or(cut)?;
        let crc32 = u32_at(&directory, at + 16).ok_or(cut)?;
        let mut compressed = u64::from(u32_at(&directory, at + 20).ok_or(cut)?);
        let mut size = u64::from(u32_at(&directory, at + 24).ok_or(cut)?);
        let name_length = usize::from(u16_at(&directory, at + 28).ok_or(cut)?);
        let extra_length = usize::from(u16_at(&directory, at + 30).ok_or(cut)?);
        let comment_length = usize::from(u16_at(&directory, at + 32).ok_or(cut)?);
        let mut header_at = u64::from(u32_at(&directory, at + 42).ok_or(cut)?);
        let name = directory.get(at + 46..at + 46 + name_length).ok_or(cut)?;
        let extra = directory
            .get(at + 46 + name_length..at + 46 + name_length + extra_length)
            .ok_or(cut)?;
        // The 64-bit extra field holds, in this order, each number that did not fit.
        let mut field = 0_usize;
        while let (Some(id), Some(field_length)) = (u16_at(extra, field), u16_at(extra, field + 2))
        {
            let body = field + 4;
            if id == 0x0001 {
                let mut next = body;
                for number in [&mut size, &mut compressed, &mut header_at] {
                    if *number == 0xFFFF_FFFF {
                        *number = u64_at(extra, next).ok_or(cut)?;
                        next += 8;
                    }
                }
            }
            field = body + usize::from(field_length);
        }
        found.push(Member {
            name: String::from_utf8_lossy(name).replace('\\', "/"),
            method,
            crc32,
            compressed,
            size,
            header_at,
        });
        at += 46 + name_length + extra_length + comment_length;
    }
    Ok(found)
}

/// Write `member`'s bytes to `to`, a new file, and check their length and CRC-32.
pub(crate) fn write_member(file: &mut fs::File, member: &Member, to: &Path) -> Result<(), String> {
    let header = read_at(file, member.header_at, 30)?;
    if u32_at(&header, 0) != Some(LOCAL_HEADER) {
        return Err(format!("{}: no member where the directory says", member.name));
    }
    let skip = u64::from(u16_at(&header, 26).unwrap_or(0)) + u64::from(u16_at(&header, 28).unwrap_or(0));
    file.seek(SeekFrom::Start(member.header_at + 30 + skip))
        .map_err(|error| format!("{}: {error}", member.name))?;
    let packed = Read::by_ref(file).take(member.compressed);
    let mut data: Box<dyn Read + '_> = match member.method {
        0 => Box::new(packed),
        8 => Box::new(flate2::read::DeflateDecoder::new(packed)),
        other => {
            return Err(format!(
                "{}: packed in a way this does not read (method {other})",
                member.name
            ));
        }
    };
    let mut out =
        fs::File::create(to).map_err(|error| format!("create {}: {error}", to.display()))?;
    let mut crc = flate2::Crc::new();
    let mut written = 0_u64;
    let mut buffer = vec![0_u8; 128 * 1024];
    loop {
        let read = match data.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("{}: {error}", member.name)),
        };
        written += read as u64;
        if written > member.size {
            return Err(format!("{}: longer than the archive says", member.name));
        }
        crc.update(&buffer[..read]);
        out.write_all(&buffer[..read])
            .map_err(|error| format!("write {}: {error}", to.display()))?;
    }
    if written != member.size || crc.sum() != member.crc32 {
        return Err(format!("{}: damaged in the archive", member.name));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;

    /// A zip file of `files` - a name ending in `/` is a folder - each stored, or deflated
    /// where `deflate` says so, as a program that writes zip files would make it.
    pub(crate) fn zip_of(files: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut directory = Vec::new();
        for (name, bytes) in files {
            let mut crc = flate2::Crc::new();
            crc.update(bytes);
            let packed: Vec<u8> = if deflate && !bytes.is_empty() {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                encoder.write_all(bytes).unwrap();
                encoder.finish().unwrap()
            } else {
                bytes.to_vec()
            };
            let method: u16 = if deflate && !bytes.is_empty() { 8 } else { 0 };
            let header_at = out.len() as u32;
            let fields = |out: &mut Vec<u8>| {
                out.extend(0x0800_u16.to_le_bytes()); // names are UTF-8
                out.extend(method.to_le_bytes());
                out.extend([0_u8; 4]); // time and date
                out.extend(crc.sum().to_le_bytes());
                out.extend((packed.len() as u32).to_le_bytes());
                out.extend((bytes.len() as u32).to_le_bytes());
                out.extend((name.len() as u16).to_le_bytes());
                out.extend(0_u16.to_le_bytes()); // no extra field
            };
            out.extend(LOCAL_HEADER.to_le_bytes());
            out.extend(20_u16.to_le_bytes());
            fields(&mut out);
            out.extend(name.as_bytes());
            out.extend(&packed);
            directory.extend(CENTRAL_ENTRY.to_le_bytes());
            directory.extend(20_u16.to_le_bytes());
            directory.extend(20_u16.to_le_bytes());
            fields(&mut directory);
            directory.extend([0_u8; 10]); // comment, disk, attributes
            directory.extend(header_at.to_le_bytes());
            directory.extend(name.as_bytes());
        }
        let directory_at = out.len() as u32;
        out.extend(&directory);
        out.extend(END_OF_CENTRAL_DIRECTORY.to_le_bytes());
        out.extend([0_u8; 4]);
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((directory.len() as u32).to_le_bytes());
        out.extend(directory_at.to_le_bytes());
        out.extend(0_u16.to_le_bytes());
        out
    }

    #[test]
    fn members_stored_and_deflated_are_written_out_whole() {
        let dir = tempfile::tempdir().unwrap();
        let long = "a line of a mod's SQL\n".repeat(400);
        for deflate in [false, true] {
            let path = dir.path().join(format!("mod-{deflate}.zip"));
            fs::write(
                &path,
                zip_of(
                    &[
                        ("Mod/", b""),
                        ("Mod/Mod.modinfo", b"<Mod/>"),
                        ("Mod/SQL/Data.sql", long.as_bytes()),
                    ],
                    deflate,
                ),
            )
            .unwrap();
            let mut file = fs::File::open(&path).unwrap();
            let listed = members(&mut file).unwrap();
            assert_eq!(
                listed.iter().map(|member| member.name.as_str()).collect::<Vec<_>>(),
                ["Mod/", "Mod/Mod.modinfo", "Mod/SQL/Data.sql"]
            );
            assert!(listed[0].is_directory());
            let out = dir.path().join("out.sql");
            write_member(&mut file, &listed[2], &out).unwrap();
            assert_eq!(fs::read_to_string(&out).unwrap(), long);
        }
    }

    #[test]
    fn a_damaged_member_and_a_file_that_is_no_zip_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mod.zip");
        let mut bytes = zip_of(&[("Mod.modinfo", b"<Mod id=\"x\"/>")], false);
        // One byte of the member's data, after its 30-byte header and its name.
        bytes[30 + "Mod.modinfo".len() + 2] ^= 0xFF;
        fs::write(&path, &bytes).unwrap();
        let mut file = fs::File::open(&path).unwrap();
        let listed = members(&mut file).unwrap();
        let error = write_member(&mut file, &listed[0], &dir.path().join("out")).unwrap_err();
        assert!(error.contains("damaged"), "{error}");

        fs::write(&path, b"<html>Sign in to Dropbox</html>").unwrap();
        assert!(members(&mut fs::File::open(&path).unwrap()).is_err());
    }
}
