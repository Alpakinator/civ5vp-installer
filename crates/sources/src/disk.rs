//! Writing the 64-bit patch's cache on a Windows machine whose antivirus is looking.
//!
//! An antivirus - Windows' own included - opens every file just written to scan it. While it
//! holds one, Windows refuses to rename or remove that file, or any folder above it, with
//! "Access is denied" or a sharing violation; a moment later the same call succeeds. The patch
//! is programs and DLLs, unpacked and renamed at once, so it meets this more than anything else
//! the installer writes. Those refusals are waited out here, and one that stays is told as what
//! it is rather than as a full disk.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Duration;

/// How long to wait before each further try: about eight seconds in all.
const WAITS_MS: [u64; 7] = [50, 150, 400, 900, 1500, 2000, 3000];

// Windows' own error numbers; the standard library has no kind for them.
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;
const ERROR_VIRUS_INFECTED: i32 = 225;
const ERROR_VIRUS_DELETED: i32 = 226;

/// Why the disk refused, as far as the player can do something about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Full,
    /// Windows names a virus: the antivirus took the file.
    Antivirus,
    /// Not allowed, or another program holds the file.
    Denied,
    Other,
}

impl Refusal {
    fn of(error: &io::Error, windows: bool) -> Self {
        match (error.kind(), error.raw_os_error()) {
            (ErrorKind::StorageFull | ErrorKind::QuotaExceeded, _) => Self::Full,
            (_, Some(ERROR_VIRUS_INFECTED | ERROR_VIRUS_DELETED)) if windows => Self::Antivirus,
            (_, Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)) if windows => Self::Denied,
            (ErrorKind::PermissionDenied, _) => Self::Denied,
            _ => Self::Other,
        }
    }
}

/// `operation`, tried again for a few seconds while Windows says another program is in the way.
/// Elsewhere a refusal is final at once: no other system refuses for that reason.
pub(crate) fn patiently<T>(operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    retried(cfg!(windows), &WAITS_MS, operation)
}

fn retried<T>(
    windows: bool,
    waits_ms: &[u64],
    mut operation: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    for wait in waits_ms {
        match operation() {
            Err(error) if windows && Refusal::of(&error, windows) == Refusal::Denied => {
                std::thread::sleep(Duration::from_millis(*wait));
            }
            settled => return settled,
        }
    }
    operation()
}

/// Remove a folder and what is in it; one that is not there is removed already.
pub(crate) fn remove_folder(path: &Path) -> io::Result<()> {
    patiently(|| match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    })
}

/// What the player reads when the 64-bit patch could not be saved in `folder`.
pub(crate) fn could_not_save(folder: &Path, error: &io::Error) -> String {
    message(Refusal::of(error, cfg!(windows)), folder)
}

fn message(refusal: Refusal, folder: &Path) -> String {
    let folder = folder.display();
    match refusal {
        Refusal::Full => format!(
            "Could not save the 64-bit patch: the disk is full. Free some space on the disk of \
             {folder}, then try again."
        ),
        Refusal::Antivirus => format!(
            "The antivirus blocked a file of the 64-bit patch. Allow the folder {folder} in the \
             antivirus, then try again, or install 32-bit."
        ),
        Refusal::Denied => format!(
            "Could not save the 64-bit patch: writing in {folder} was refused. An antivirus or \
             another program may be blocking it. Allow that folder in the antivirus, then try \
             again, or install 32-bit."
        ),
        Refusal::Other => format!(
            "Could not save the 64-bit patch in {folder}. The log says why. Try again, or \
             install 32-bit."
        ),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn denied() -> io::Error {
        io::Error::from(ErrorKind::PermissionDenied)
    }

    #[test]
    fn a_refusal_that_passes_is_waited_out_on_windows() {
        for refusal in [denied as fn() -> io::Error, || {
            io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION)
        }] {
            let mut tries = 0;
            let result = retried(true, &[0, 0, 0], || {
                tries += 1;
                if tries < 3 { Err(refusal()) } else { Ok(tries) }
            });
            assert_eq!(result.unwrap(), 3);
        }
    }

    #[test]
    fn a_refusal_that_stays_is_returned_after_the_last_wait() {
        let mut tries = 0;
        let result: io::Result<()> = retried(true, &[0, 0, 0], || {
            tries += 1;
            Err(denied())
        });
        assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(tries, 4);
    }

    #[test]
    fn a_full_disk_and_other_systems_are_not_waited_for() {
        for (windows, kind) in [
            (true, ErrorKind::StorageFull),
            (true, ErrorKind::NotFound),
            (false, ErrorKind::PermissionDenied),
        ] {
            let mut tries = 0;
            let result: io::Result<()> = retried(windows, &[0, 0, 0], || {
                tries += 1;
                Err(io::Error::from(kind))
            });
            assert!(result.is_err());
            assert_eq!(tries, 1, "{kind:?}");
        }
    }

    /// A player with room on the disk was told to check it was not full (CivFanatics,
    /// 2026-12-24): only a full disk is called one.
    #[test]
    fn only_a_full_disk_is_called_full() {
        let folder = Path::new("patch64-cache");
        let said = |error: io::Error| message(Refusal::of(&error, true), folder);
        assert!(said(io::Error::from(ErrorKind::StorageFull)).contains("disk is full"));
        assert!(said(io::Error::from_raw_os_error(ERROR_VIRUS_INFECTED)).contains("antivirus"));
        for error in [
            denied(),
            io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION),
            io::Error::from(ErrorKind::InvalidFilename),
        ] {
            let text = said(error);
            assert!(!text.contains("full"), "{text}");
            assert!(text.contains("patch64-cache"), "{text}");
        }
    }

    /// The real thing: Windows refuses to rename a folder while a file in it is open.
    #[cfg(windows)]
    #[test]
    fn a_folder_with_a_file_held_open_is_renamed_once_it_is_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("packs.unpacking");
        let to = dir.path().join("packs");
        std::fs::create_dir(&from).unwrap();
        std::fs::write(from.join("server.exe"), b"MZ").unwrap();
        let held = std::fs::File::open(from.join("server.exe")).unwrap();
        assert!(std::fs::rename(&from, &to).is_err(), "Windows refuses it");

        let scanner = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        patiently(|| std::fs::rename(&from, &to)).unwrap();
        scanner.join().unwrap();
        assert!(to.join("server.exe").is_file());
    }
}
