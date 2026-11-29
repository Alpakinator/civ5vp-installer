//! What an install with the 64-bit patch checks about the machine before anything is placed
//! (ADR-0022): which game EXE build is there, and on Windows the Visual C++ runtime the patch's
//! 64-bit programs need. Both read files; nothing is run.

use std::path::Path;

use super::KnownExeBuild;

/// The game's DirectX 11 EXE: the one the patch runs in.
pub(crate) const DX11_EXE_FILE_NAME: &str = "CivilizationV_DX11.exe";

/// The two fields of a PE header that tell one build of the EXE from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExeStamp {
    pub time_date_stamp: u32,
    pub size_of_image: u32,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The stamp of the program file at `path`, from its first 4 KB. `None` for anything that is
/// not a PE program.
pub(crate) fn exe_stamp(path: &Path) -> Option<ExeStamp> {
    use std::io::Read;
    let mut head = vec![0_u8; 4096];
    let mut file = std::fs::File::open(path).ok()?;
    let read = file.read(&mut head).ok()?;
    head.truncate(read);
    if head.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(&head, 0x3C)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let time_date_stamp = u32_at(&head, pe + 8)?;
    let optional = pe + 24;
    // PE32 (0x10b) and PE32+ (0x20b) keep SizeOfImage at the same offset.
    let magic = u16_at(&head, optional)?;
    if magic != 0x10b && magic != 0x20b {
        return None;
    }
    let size_of_image = u32_at(&head, optional + 56)?;
    Some(ExeStamp {
        time_date_stamp,
        size_of_image,
    })
}

/// How the game's EXE stands to the builds a release of the patch knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExeVerdict {
    /// A build it runs on.
    Ready,
    /// A build it knows but does not run on yet: it switches itself off at the game's start,
    /// with a message, and the game runs as the 32-bit one.
    NotReady { steam_build: String },
    /// A build it does not know: Civilization V was updated after the patch was made.
    Unknown(ExeStamp),
    /// No DirectX 11 EXE where the game should be.
    Missing,
    /// The patch's list of builds could not be read, so nothing was checked.
    NotChecked,
}

pub(crate) fn exe_verdict(game_root: &Path, builds: &[KnownExeBuild]) -> ExeVerdict {
    let path = game_root.join(DX11_EXE_FILE_NAME);
    if !path.is_file() {
        return ExeVerdict::Missing;
    }
    if builds.is_empty() {
        return ExeVerdict::NotChecked;
    }
    let Some(stamp) = exe_stamp(&path) else {
        return ExeVerdict::NotChecked;
    };
    match builds.iter().find(|build| {
        build.time_date_stamp == stamp.time_date_stamp && build.size_of_image == stamp.size_of_image
    }) {
        Some(build) if build.ready => ExeVerdict::Ready,
        Some(build) => ExeVerdict::NotReady {
            steam_build: build.steam_build.clone(),
        },
        None => ExeVerdict::Unknown(stamp),
    }
}

/// The file version a Windows DLL states in its version resource (`VS_FIXEDFILEINFO`):
/// major, minor, build. Found by its signature, so no resource directory is walked.
pub(crate) fn file_version(path: &Path) -> Option<(u16, u16, u16)> {
    let bytes = std::fs::read(path).ok()?;
    const SIGNATURE: [u8; 4] = 0xFEEF_04BD_u32.to_le_bytes();
    let at = bytes.windows(4).position(|window| window == SIGNATURE)?;
    let most = u32_at(&bytes, at + 8)?;
    let least = u32_at(&bytes, at + 12)?;
    Some((
        (most >> 16) as u16,
        (most & 0xFFFF) as u16,
        (least >> 16) as u16,
    ))
}

/// `14.43.34808` as numbers.
pub(crate) fn parse_version(text: &str) -> Option<(u16, u16, u16)> {
    let mut parts = text.trim().split('.').map(|part| part.parse::<u16>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

/// What the machine lacks of the runtime the patch needs, as a sentence for the page: `None`
/// when it has it, and always `None` where nothing can be checked (Linux, where Proton brings
/// its own; a release that names no minimum).
pub(crate) fn runtime_shortfall(minimum: Option<&str>) -> Option<String> {
    let minimum_text = minimum?;
    let wanted = parse_version(minimum_text)?;
    let dlls = crate::detect::vc_runtime_x64_dlls()?;
    let link = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
    let mut oldest: Option<(u16, u16, u16)> = None;
    for dll in &dlls {
        match file_version(dll) {
            Some(version) => {
                oldest = Some(oldest.map_or(version, |seen| seen.min(version)));
            }
            None => {
                return Some(format!(
                    "The 64-bit patch needs the Microsoft Visual C++ 2015-2022 x64 runtime, \
                     version {minimum_text} or later, and this PC does not have it. Download it \
                     from Microsoft: {link}"
                ));
            }
        }
    }
    let (major, minor, build) = oldest?;
    if (major, minor, build) >= wanted {
        return None;
    }
    Some(format!(
        "The 64-bit patch needs the Microsoft Visual C++ 2015-2022 x64 runtime, version \
         {minimum_text} or later, and this PC has {major}.{minor}.{build}. Download the newer \
         one from Microsoft: {link}"
    ))
}
