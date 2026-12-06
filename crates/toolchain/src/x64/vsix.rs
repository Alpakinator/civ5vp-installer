//! Reading a VSIX package - a zip archive - in process.
//!
//! The MSVC STL and CRT come as two VSIX packages (ADR-0023), and a VSIX is an Open Packaging
//! Conventions zip: a central directory at the end, one local header before each member's
//! bytes, members either stored or deflated. That is three fixed-layout records and `flate2`,
//! which the CAB reader already depends on, so this reads them directly rather than adding the
//! `zip` crate for two archives - the same call `cabinet.rs` makes for CAB.
//!
//! Only what these packages use is supported: no zip64 (neither is near 4 GiB), no encryption,
//! no multi-disk archives. Anything else is refused with a sentence, never guessed at. Every
//! member's CRC-32 is checked against the central directory, on top of the SHA-256 the whole
//! package already passed.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::error::{ToolchainError, io_error};

const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;
const CENTRAL_FILE_HEADER: u32 = 0x0201_4b50;
const LOCAL_FILE_HEADER: u32 = 0x0403_4b50;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATED: u16 = 8;

/// One member, as the central directory describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The part name, percent-decoded - `Contents/VC/Tools/MSVC/14.43.34808/include/vector`.
    pub name: String,
    method: u16,
    flags: u16,
    crc32: u32,
    compressed_size: u64,
    pub size: u64,
    local_header: u64,
}

impl Member {
    /// Directories are members too, with a trailing `/` and no bytes.
    pub fn is_directory(&self) -> bool {
        self.name.ends_with('/')
    }
}

/// An open archive: the whole file in memory (the larger package is 51 MB) and its members.
pub struct Archive {
    bytes: Vec<u8>,
    label: String,
    members: Vec<Member>,
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self, ToolchainError> {
        let bytes = fs::read(path).map_err(|error| io_error("read a package", path, &error))?;
        Self::from_bytes(bytes, &path.display().to_string())
    }

    pub fn from_bytes(bytes: Vec<u8>, label: &str) -> Result<Self, ToolchainError> {
        let members = central_directory(&bytes).map_err(|detail| damaged(label, &detail))?;
        Ok(Self {
            bytes,
            label: label.to_owned(),
            members,
        })
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// The member's uncompressed bytes, CRC-checked.
    pub fn read(&self, member: &Member) -> Result<Vec<u8>, ToolchainError> {
        self.read_member(member)
            .map_err(|detail| damaged(&self.label, &format!("{}: {detail}", member.name)))
    }

    fn read_member(&self, member: &Member) -> Result<Vec<u8>, String> {
        if member.flags & 0x0001 != 0 {
            return Err("encrypted".into());
        }
        let local = usize::try_from(member.local_header).map_err(|_| "offset too large")?;
        if u32_at(&self.bytes, local)? != LOCAL_FILE_HEADER {
            return Err(format!("no local header at {local}"));
        }
        // The local header repeats the name and has its own extra field, whose length may
        // differ from the central directory's; the data starts after both.
        let name_length = usize::from(u16_at(&self.bytes, local + 26)?);
        let extra_length = usize::from(u16_at(&self.bytes, local + 28)?);
        let start = local + 30 + name_length + extra_length;
        let length = usize::try_from(member.compressed_size).map_err(|_| "member too large")?;
        let data = self
            .bytes
            .get(start..start.checked_add(length).ok_or("member runs past the end")?)
            .ok_or("member runs past the end of the archive")?;

        let contents = match member.method {
            METHOD_STORED => data.to_vec(),
            METHOD_DEFLATED => {
                let capacity = usize::try_from(member.size).unwrap_or(0).min(256 << 20);
                let mut out = Vec::with_capacity(capacity);
                flate2::read::DeflateDecoder::new(data)
                    .read_to_end(&mut out)
                    .map_err(|error| format!("inflate: {error}"))?;
                out
            }
            other => return Err(format!("compression method {other} is not supported")),
        };
        if contents.len() as u64 != member.size {
            return Err(format!(
                "{} bytes where the directory says {}",
                contents.len(),
                member.size
            ));
        }
        let mut crc = flate2::Crc::new();
        crc.update(&contents);
        if crc.sum() != member.crc32 {
            return Err(format!(
                "CRC-32 {:08x} where the directory says {:08x}",
                crc.sum(),
                member.crc32
            ));
        }
        Ok(contents)
    }
}

/// What came out of [`extract_prefix`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extracted {
    pub files: usize,
    pub bytes: u64,
}

/// Write every member under `prefix` to `destination`, with `prefix` stripped - except what is
/// under one of the `exclude` folders inside it.
///
/// A package with nothing under `prefix` is an error: it means the pin points at a package
/// laid out differently from the one the build was measured against.
pub fn extract_prefix(
    archive: &Archive,
    prefix: &str,
    exclude: &[&str],
    destination: &Path,
) -> Result<Extracted, ToolchainError> {
    let mut extracted = Extracted::default();
    for member in archive.members() {
        let Some(relative) = member.name.strip_prefix(prefix) else {
            continue;
        };
        if relative.is_empty()
            || member.is_directory()
            || exclude.iter().any(|folder| relative.starts_with(folder))
        {
            continue;
        }
        let target = crate::extract::safe_destination(destination, relative)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| io_error("create a toolchain folder", parent, &error))?;
        }
        let contents = archive.read(member)?;
        fs::write(&target, &contents)
            .map_err(|error| io_error("write a toolchain file", &target, &error))?;
        extracted.files += 1;
        extracted.bytes += contents.len() as u64;
    }
    if extracted.files == 0 {
        return Err(ToolchainError::new(
            "The C++ runtime download is not the expected file. Press 'Clear stored data' under \
             'More options', 'Storage', then try again.",
            format!("nothing under {prefix} in {}", archive.label),
        ));
    }
    Ok(extracted)
}

/// Parse the end-of-central-directory record and the directory it points at.
fn central_directory(bytes: &[u8]) -> Result<Vec<Member>, String> {
    // The record is 22 bytes plus a comment of up to 64 KiB, so it is searched for backwards
    // over that much of the tail.
    let lowest = bytes.len().saturating_sub(22 + 0xFFFF);
    let mut at = bytes.len().checked_sub(22).ok_or("too short to be a zip")?;
    let end = loop {
        if u32_at(bytes, at)? == END_OF_CENTRAL_DIRECTORY {
            break at;
        }
        if at == lowest {
            return Err("no end-of-central-directory record".into());
        }
        at -= 1;
    };
    let disk = u16_at(bytes, end + 4)?;
    let directory_disk = u16_at(bytes, end + 6)?;
    if disk != 0 || directory_disk != 0 {
        return Err("a multi-disk archive".into());
    }
    let count = usize::from(u16_at(bytes, end + 10)?);
    let directory_size = u32_at(bytes, end + 12)?;
    let directory_offset = u32_at(bytes, end + 16)?;
    if count == 0xFFFF || directory_size == u32::MAX || directory_offset == u32::MAX {
        return Err("a zip64 archive".into());
    }

    let mut members = Vec::with_capacity(count);
    let mut at = directory_offset as usize;
    for _ in 0..count {
        if u32_at(bytes, at)? != CENTRAL_FILE_HEADER {
            return Err(format!("no central directory entry at {at}"));
        }
        let flags = u16_at(bytes, at + 8)?;
        let method = u16_at(bytes, at + 10)?;
        let crc32 = u32_at(bytes, at + 16)?;
        let compressed_size = u32_at(bytes, at + 20)?;
        let size = u32_at(bytes, at + 24)?;
        let name_length = usize::from(u16_at(bytes, at + 28)?);
        let extra_length = usize::from(u16_at(bytes, at + 30)?);
        let comment_length = usize::from(u16_at(bytes, at + 32)?);
        let local_header = u32_at(bytes, at + 42)?;
        if compressed_size == u32::MAX || size == u32::MAX || local_header == u32::MAX {
            return Err("a zip64 member".into());
        }
        let raw_name = bytes
            .get(at + 46..at + 46 + name_length)
            .ok_or("a name runs past the end")?;
        members.push(Member {
            name: percent_decode(&String::from_utf8_lossy(raw_name).replace('\\', "/")),
            method,
            flags,
            crc32,
            compressed_size: u64::from(compressed_size),
            size: u64::from(size),
            local_header: u64::from(local_header),
        });
        at += 46 + name_length + extra_length + comment_length;
    }
    Ok(members)
}

/// Open Packaging Conventions part names are percent-encoded (`%20` for a space); the file
/// they stand for is not.
fn percent_decode(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let Some(hex) = bytes.get(index + 1..index + 3)
            && let Ok(text) = std::str::from_utf8(hex)
            && let Ok(value) = u8::from_str_radix(text, 16)
        {
            out.push(value);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, String> {
    bytes
        .get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| format!("truncated at {at}"))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| format!("truncated at {at}"))
}

fn damaged(label: &str, detail: &str) -> ToolchainError {
    ToolchainError::new(
        "The C++ runtime download could not be unpacked. Press 'Clear stored data' under 'More \
         options', 'Storage', then try again.",
        format!("{label}: {detail}"),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::test_fixtures::zip;

    #[test]
    fn stored_and_deflated_members_read_back() {
        let bytes = zip::build(&[
            ("[Content_Types].xml", b"<Types/>", false),
            ("Contents/VC/include/vector", b"#pragma once\nnamespace std {}\n", true),
        ]);
        let archive = Archive::from_bytes(bytes, "test.vsix").unwrap();

        let names: Vec<&str> = archive.members().iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["[Content_Types].xml", "Contents/VC/include/vector"]);
        assert_eq!(archive.read(&archive.members()[0]).unwrap(), b"<Types/>");
        assert_eq!(
            archive.read(&archive.members()[1]).unwrap(),
            b"#pragma once\nnamespace std {}\n"
        );
    }

    #[test]
    fn only_the_prefix_less_its_exclusions_is_extracted_and_it_is_stripped() {
        let bytes = zip::build(&[
            ("manifest.json", b"{}", false),
            ("Contents/VC/Tools/MSVC/1/include/", b"", false),
            ("Contents/VC/Tools/MSVC/1/include/vector", b"v", true),
            ("Contents/VC/Tools/MSVC/1/include/cliext/list", b"l", true),
            ("Contents/VC/Tools/MSVC/1/lib/x64/msvcrt.lib", b"m", true),
        ]);
        let archive = Archive::from_bytes(bytes, "test.vsix").unwrap();
        let dir = tempfile::tempdir().unwrap();

        let extracted =
            extract_prefix(&archive, "Contents/VC/Tools/MSVC/1/include/", &["cliext/"], dir.path())
                .unwrap();

        assert_eq!(extracted.files, 1);
        assert_eq!(fs::read(dir.path().join("vector")).unwrap(), b"v");
        assert!(!dir.path().join("cliext/list").exists());
        assert!(!dir.path().join("msvcrt.lib").exists());
        assert!(!dir.path().join("manifest.json").exists());
    }

    #[test]
    fn a_package_without_the_prefix_is_refused() {
        let bytes = zip::build(&[("manifest.json", b"{}", false)]);
        let archive = Archive::from_bytes(bytes, "test.vsix").unwrap();
        let dir = tempfile::tempdir().unwrap();

        let error = extract_prefix(&archive, "Contents/", &[], dir.path()).unwrap_err();

        assert!(error.detail().contains("nothing under Contents/"));
    }

    #[test]
    fn a_corrupted_member_fails_its_crc() {
        let mut bytes = zip::build(&[("a.txt", b"hello hello hello", false)]);
        // The stored data starts after the 30-byte local header and the 5-byte name.
        bytes[35] ^= 0xFF;
        let archive = Archive::from_bytes(bytes, "test.vsix").unwrap();

        let error = archive.read(&archive.members()[0]).unwrap_err();

        assert!(error.detail().contains("CRC-32"), "{}", error.detail());
    }

    #[test]
    fn something_that_is_not_a_zip_is_refused() {
        let error = Archive::from_bytes(vec![0u8; 100], "x.vsix").err().unwrap();
        assert!(error.detail().contains("end-of-central-directory"));
        assert!(Archive::from_bytes(vec![1, 2, 3], "x.vsix").is_err());
    }

    #[test]
    fn part_names_are_percent_decoded() {
        assert_eq!(percent_decode("a%20b%2Bc"), "a b+c");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    /// The real packages, when a copy is at hand - the hand-rolled reader against the archives
    /// it exists for.
    ///
    /// ```bash
    /// CIV5VP_X64_PAYLOADS=/dir/with/the/vsix/files \
    ///   cargo test -p civ5vp-toolchain --lib -- --ignored --nocapture the_real_vsix
    /// ```
    #[test]
    #[ignore = "needs the pinned VSIX packages in CIV5VP_X64_PAYLOADS"]
    fn the_real_vsix_packages_unpack() {
        let dir = std::path::PathBuf::from(std::env::var_os("CIV5VP_X64_PAYLOADS").unwrap());
        let out = tempfile::tempdir().unwrap();
        for vsix in crate::pinned::x64::VSIXES {
            let archive = Archive::open(&dir.join(vsix.download.file_name)).unwrap();
            let extracted =
                extract_prefix(&archive, vsix.prefix, vsix.exclude, &out.path().join(vsix.into))
                    .unwrap();
            println!("{}: {extracted:?}", vsix.download.file_name);
        }
        assert!(out.path().join("include/vector").is_file());
        assert!(out.path().join("lib/x64/msvcrt.lib").is_file());
        assert!(out.path().join("lib/x64/msvcprt.lib").is_file());
        assert!(out.path().join("lib/x64/vcruntime.lib").is_file());
        assert!(out.path().join("lib/x64/oldnames.lib").is_file());
        assert!(!out.path().join("lib/x64/store").exists());
    }
}
