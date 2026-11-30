//! Laying the Windows SDK 10 and the Universal CRT out of their MSIs and cabinets.
//!
//! The same contract as the 32-bit SDK (`docs/pinned-artifacts.md` §1): the MSI's `File`,
//! `Component`, `Directory` and `Media` tables say which name in which cabinet becomes which
//! file, and that mapping is followed rather than guessed. Two things differ:
//!
//! - only some of an MSI's cabinets are downloaded (`pinned::x64::SDK_MSIS` says which and
//!   why), so a file routed to a cabinet that is not pinned is skipped rather than missed;
//! - the MSIs install under `Windows Kits/10/{Include,Lib}/<version>/`, and not all with the
//!   same version - the UCRT's directory table says `10.0.10240.0` - so the version folder is
//!   replaced by [`SDK_VERSION`] and only the parts the build reads are kept: the `ucrt`, `um`
//!   and `shared` headers and the x64 `ucrt` and `um` libraries.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use civ5vp_core::{ProgressReporter, Stage};

use crate::cabinet::{Cabinet, Wanted};
use crate::error::{ToolchainError, io_error, missing_member};
use crate::msi_layout;
use crate::pinned::x64::{PinnedMsi, SDK_VERSION};

/// The header folders the build puts on its include path, in `vcvars64`'s order.
pub const INCLUDE_KINDS: &[&str] = &["ucrt", "um", "shared"];

/// The library folders the linker searches, each with its `x64` subfolder.
pub const LIB_KINDS: &[&str] = &["ucrt", "um"];

/// Where one file of an SDK MSI goes, relative to the sysroot's `sdk` folder - or `None` for a
/// file the build does not read.
///
/// `Windows Kits/10/Include/10.0.26100.0/um/Windows.h` →
/// `Include/10.0.26100/um/Windows.h`; `Windows Kits/10/Lib/10.0.10240.0/ucrt/x64/ucrt.lib` →
/// `Lib/10.0.26100/ucrt/x64/ucrt.lib`.
pub fn destination(msi_path: &str) -> Option<String> {
    let rest = msi_path.strip_prefix("Windows Kits/10/")?;
    let (top, rest) = rest.split_once('/')?;
    let (_version, rest) = rest.split_once('/')?;
    let (kind, inner) = rest.split_once('/')?;
    match top {
        "Include" if INCLUDE_KINDS.contains(&kind) && !inner.is_empty() => {
            Some(format!("Include/{SDK_VERSION}/{kind}/{inner}"))
        }
        "Lib" if LIB_KINDS.contains(&kind) => {
            let file = inner.strip_prefix("x64/")?;
            (!file.is_empty()).then(|| format!("Lib/{SDK_VERSION}/{kind}/x64/{file}"))
        }
        _ => None,
    }
}

/// How much one MSI contributed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extracted {
    pub files: usize,
    pub bytes: u64,
}

/// Unpack `pinned`'s files from its downloaded MSI and cabinets in `downloads` into `sdk_root`.
pub fn extract(
    pinned: &PinnedMsi,
    downloads: &Path,
    sdk_root: &Path,
    progress: &ProgressReporter,
) -> Result<Extracted, ToolchainError> {
    let msi_path = downloads.join(pinned.msi.file_name);
    let msi_bytes =
        fs::read(&msi_path).map_err(|error| io_error("read a Windows SDK package", &msi_path, &error))?;
    let layout = msi_layout::read(Cursor::new(msi_bytes), pinned.label)?;

    // Every cabinet that is pinned has to be one the MSI names: a pin for a cabinet the MSI
    // does not route anything to is a pin copied from a different package.
    for cab in pinned.cabs {
        if !layout
            .cabinets
            .iter()
            .any(|name| name.eq_ignore_ascii_case(cab.file_name))
        {
            return Err(missing_member(
                cab.file_name,
                &format!("the Media table of {}", pinned.msi.file_name),
            ));
        }
    }

    let mut by_cabinet: BTreeMap<&str, Vec<(String, String)>> = BTreeMap::new();
    for file in &layout.files {
        let Some(cab) = pinned
            .cabs
            .iter()
            .find(|cab| cab.file_name.eq_ignore_ascii_case(&file.cabinet))
        else {
            continue;
        };
        let Some(relative) = destination(&file.relative_path) else {
            continue;
        };
        by_cabinet
            .entry(cab.file_name)
            .or_default()
            .push((file.cab_name.clone(), relative));
    }

    let mut extracted = Extracted::default();
    for (cab_name, files) in &by_cabinet {
        ToolchainError::if_cancelled(progress)?;
        let mut wanted = Vec::with_capacity(files.len());
        for (name, relative) in files {
            let target = crate::extract::safe_destination(sdk_root, relative)?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| io_error("create a toolchain folder", parent, &error))?;
            }
            wanted.push(Wanted {
                name,
                destination: target,
            });
        }
        progress.report(
            Stage::Build,
            format!("Unpacking the {} - {} files.", pinned.label, wanted.len()),
        );
        let mut cabinet = Cabinet::open(&downloads.join(cab_name))?;
        let counts = cabinet.extract(&wanted)?;
        extracted.files += counts.files;
        extracted.bytes += counts.bytes;
    }
    if extracted.files == 0 {
        return Err(missing_member(
            "any file the build reads",
            &format!("{} and its pinned cabinets", pinned.msi.file_name),
        ));
    }
    Ok(extracted)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn headers_and_x64_libraries_land_under_one_version() {
        assert_eq!(
            destination("Windows Kits/10/Include/10.0.26100.0/um/Windows.h").as_deref(),
            Some("Include/10.0.26100/um/Windows.h")
        );
        assert_eq!(
            destination("Windows Kits/10/Include/10.0.10240.0/ucrt/sys/stat.h").as_deref(),
            Some("Include/10.0.26100/ucrt/sys/stat.h")
        );
        assert_eq!(
            destination("Windows Kits/10/Lib/10.0.10240.0/ucrt/x64/ucrt.lib").as_deref(),
            Some("Lib/10.0.26100/ucrt/x64/ucrt.lib")
        );
        assert_eq!(
            destination("Windows Kits/10/Lib/10.0.26100.0/um/x64/kernel32.Lib").as_deref(),
            Some("Lib/10.0.26100/um/x64/kernel32.Lib")
        );
    }

    #[test]
    fn what_the_build_does_not_read_is_skipped() {
        for path in [
            "Windows Kits/10/Lib/10.0.10240.0/ucrt/x86/ucrt.lib",
            "Windows Kits/10/Lib/10.0.26100.0/um/arm64/kernel32.Lib",
            "Windows Kits/10/Include/10.0.26100.0/winrt/roapi.h",
            "Windows Kits/10/Include/10.0.26100.0/cppwinrt/winrt/base.h",
            "Windows Kits/10/Catalogs/cat07a57cdb41ba28cced14005f087267be.cat",
            "Windows Kits/10/Source/10.0.10240.0/ucrt/inc/corecrt_internal.h",
            "Windows Kits/10/bin/x64/ucrt/ucrtbased.dll",
            "Program Files/elsewhere/a.h",
        ] {
            assert_eq!(destination(path), None, "{path}");
        }
    }
}
