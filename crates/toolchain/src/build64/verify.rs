//! The built DLL against the release's, before anything uses it.
//!
//! The patch's `server.exe` loads the game DLL and refuses one without
//! `DllGetOutOfProcessInterfaceVersion` and `DllGetGameContext`, and its database proxy serves
//! only the `CvGameDatabase_x64.dll` functions it was built with. Both are checked here, the
//! strict way ADR-0023 sets: the exports equal to the release DLL's, and every database
//! import one the release DLL has too. A DLL that fails would fail at the first game start,
//! where nothing could point the player at the cause.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::build::BuildLog;
use crate::error::ToolchainError;

use super::pe::{self, Image};

/// The runtime library whose imports are checked.
const DATABASE_DLL: &str = "cvgamedatabase_x64.dll";

/// The exports the server cannot do without, named in the failure so a missing one is plain.
const REQUIRED_EXPORTS: &[&str] = &["DllGetOutOfProcessInterfaceVersion", "DllGetGameContext"];

/// What the check compared, for the log and the closing sentence.
pub fn against_release(
    dll: &Path,
    release: &Image,
    log: &mut BuildLog,
) -> Result<String, ToolchainError> {
    let bytes = fs::read(dll).map_err(|error| {
        not_the_release(format!("the linker wrote no DLL at {}: {error}", dll.display()))
    })?;
    let built = pe::parse(&bytes)
        .map_err(|detail| not_the_release(format!("{}: {detail}", dll.display())))?;
    let report = compare(&built, release);
    log.section(
        "check against the release's DLL",
        &format!(
            "{} bytes, sha256 {:x}\n{}",
            bytes.len(),
            Sha256::digest(&bytes),
            report.detail
        ),
    )?;
    if report.problems.is_empty() {
        return Ok(report.summary);
    }
    Err(not_the_release(format!(
        "{}\n{}\nfull log: {}",
        report.problems.join("\n"),
        report.detail,
        log.path().display()
    )))
}

/// The comparison itself, apart from files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Empty when the DLL may be used.
    pub problems: Vec<String>,
    pub summary: String,
    pub detail: String,
}

pub fn compare(built: &Image, release: &Image) -> Report {
    let mut problems = Vec::new();
    if !built.is_amd64_dll() {
        problems.push(format!(
            "not a 64-bit DLL: machine {:#06x}, optional-header magic {:#05x}, characteristics \
             {:#06x}",
            built.machine, built.magic, built.characteristics
        ));
    }
    let mine = built.export_names();
    let theirs = release.export_names();
    let missing: Vec<&String> = theirs.difference(&mine).collect();
    let extra: Vec<&String> = mine.difference(&theirs).collect();
    if !missing.is_empty() || !extra.is_empty() {
        problems.push(format!(
            "exports differ from the release's: missing {missing:?}, extra {extra:?}"
        ));
    }
    for required in REQUIRED_EXPORTS {
        if !mine.contains(*required) {
            problems.push(format!("no {required} export"));
        }
    }
    let empty = Default::default();
    let built_database = built.imports.get(DATABASE_DLL).unwrap_or(&empty);
    let release_database = release.imports.get(DATABASE_DLL).unwrap_or(&empty);
    let unknown: Vec<&String> = built_database.difference(release_database).collect();
    if !unknown.is_empty() {
        problems.push(format!(
            "imports from CvGameDatabase_x64.dll the release's DLL does not: {unknown:?}"
        ));
    }

    let mut detail = format!(
        "exports: {} built, {} in the release's DLL\n",
        mine.len(),
        theirs.len()
    );
    let libraries: std::collections::BTreeSet<&String> =
        built.imports.keys().chain(release.imports.keys()).collect();
    for library in libraries {
        let a = built.imports.get(library).unwrap_or(&empty);
        let b = release.imports.get(library).unwrap_or(&empty);
        let _ = writeln!(
            detail,
            "imports {library}: built {}, release {}, only built {}, only release {}",
            a.len(),
            b.len(),
            a.difference(b).count(),
            b.difference(a).count()
        );
    }
    Report {
        problems,
        summary: format!(
            "{} exports as the release's, {} of its {} database imports",
            mine.len(),
            built_database.len(),
            release_database.len()
        ),
        detail,
    }
}

fn not_the_release(detail: String) -> ToolchainError {
    ToolchainError::new(
        "The 64-bit DLL was built but does not match the release's DLL where the patch needs it \
         to, so it will not be used. The details are in the build log.",
        detail,
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::build64::pe::tests::Fixture;

    const EXPORTS: &[&str] = &["DllGetGameContext", "DllGetOutOfProcessInterfaceVersion"];

    fn image(exports: &[&'static str], database: &[&'static str]) -> Image {
        pe::parse(&Fixture::dll(exports, &[("CvGameDatabase_x64.dll", database)]).build()).unwrap()
    }

    #[test]
    fn equal_exports_and_fewer_database_imports_pass() {
        let release = image(EXPORTS, &["?a@@YAXXZ", "?b@@YAXXZ"]);
        let built = image(EXPORTS, &["?a@@YAXXZ"]);

        let report = compare(&built, &release);

        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(
            report.summary,
            "2 exports as the release's, 1 of its 2 database imports"
        );
    }

    #[test]
    fn a_missing_export_or_a_new_database_import_fails() {
        let release = image(EXPORTS, &["?a@@YAXXZ"]);

        let short = compare(&image(&["DllGetGameContext"], &["?a@@YAXXZ"]), &release);
        assert_eq!(short.problems.len(), 2, "{:?}", short.problems);
        assert!(short.problems[0].contains("DllGetOutOfProcessInterfaceVersion"));

        let wider = compare(&image(EXPORTS, &["?a@@YAXXZ", "?new@@YAXXZ"]), &release);
        assert_eq!(wider.problems.len(), 1);
        assert!(wider.problems[0].contains("?new@@YAXXZ"));
    }

    #[test]
    fn a_32_bit_image_fails() {
        let release = image(EXPORTS, &[]);
        let mut fixture = Fixture::dll(EXPORTS, &[]);
        fixture.machine = 0x014c;
        let built = pe::parse(&fixture.build()).unwrap();
        assert!(compare(&built, &release).problems[0].contains("not a 64-bit DLL"));
    }
}
