//! The system's trash, for a mod the player removes on Linux (ADR-0031): the player's own
//! files are never deleted outright, only moved where the desktop's own file manager puts what
//! it deletes, and from where it can be put back.
//!
//! The trash of the freedesktop.org Trash specification (1.0), which every file manager on the
//! free desktops shares: in the home folder's trash for a folder on the home folder's disk, and
//! for one on another disk - the game's library often is - in that disk's own `.Trash-<uid>` at
//! its top, the way the file manager does it, since a move across disks would be a copy.
//!
//! Not on Windows, where Remove shows the folder in Explorer for the player to delete there:
//! the Recycle Bin can refuse a folder - too large, or off for the drive - and then deletes it
//! outright, and telling that in advance takes the shell's COM interfaces by hand (owner,
//! 2026-12-01: a removal goes to the bin or not at all, and the code stays small).

use std::path::Path;
use std::sync::Arc;

/// What moves a folder to the trash, as the page is given it: [`move_to_trash`] in the real
/// program, a stand-in in previews and tests.
pub type Trash = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// Move `path`, a file or folder, to the system's trash. A refusal says why, in a sentence a
/// player can read; then nothing has moved.
#[cfg(unix)]
pub fn move_to_trash(path: &Path) -> Result<(), String> {
    let moved = platform::move_to_trash(path);
    match &moved {
        Ok(()) => crate::log_detail(&format!("trash: moved {}", path.display())),
        Err(why) => crate::log_detail(&format!("trash: not moved {}: {why}", path.display())),
    }
    moved
}

#[cfg(unix)]
mod platform {
    use std::path::{Path, PathBuf};

    pub fn move_to_trash(path: &Path) -> Result<(), String> {
        let home_trash = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|data| data.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")))
            .map(|data| data.join("Trash"))
            .ok_or("there is no home folder to keep a trash in")?;
        let uid = {
            use std::os::unix::fs::MetadataExt as _;
            // The process's own user owns its `/proc/self`.
            std::fs::metadata("/proc/self")
                .map(|metadata| metadata.uid())
                .map_err(|error| format!("which user this is is not known: {error}"))?
        };
        super::freedesktop::move_to_trash(path, &home_trash, uid, &deletion_date())
    }

    /// Now, in local time, as the specification writes it.
    fn deletion_date() -> String {
        jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string()
    }
}

/// The freedesktop.org Trash specification, with the home trash, the user and the time given,
/// so that it can be tried in a folder of a test's.
#[cfg(unix)]
pub(crate) mod freedesktop {
    use std::io::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    use std::path::{Path, PathBuf};

    /// Move `path` to a trash: `home_trash` when it is on that disk, else the trash at the top
    /// of its own disk. Its `.trashinfo` is written first, under a name no other has, and the
    /// move is a rename: nothing is ever copied, and a move that fails takes the info back.
    pub fn move_to_trash(
        path: &Path,
        home_trash: &Path,
        uid: u32,
        deletion_date: &str,
    ) -> Result<(), String> {
        if !path.is_absolute() {
            return Err(format!("{} is not a full path", path.display()));
        }
        let name = path
            .file_name()
            .ok_or_else(|| format!("{} has no name to keep it under", path.display()))?;
        let parent = path
            .parent()
            .ok_or_else(|| format!("{} has no folder above it", path.display()))?;
        std::fs::symlink_metadata(path).map_err(|error| format!("it cannot be read: {error}"))?;
        // The folders above as they really are: the top of the disk is looked for up them,
        // and a link on the way - a Steam library reached through one - stopped the search at
        // the link, so the trash was made inside the game's own folders, where no file manager
        // looks (found 2026-12-05). The thing itself, a link or not, is what is moved.
        let parent = std::fs::canonicalize(parent)
            .map_err(|error| format!("{} cannot be read: {error}", parent.display()))?;
        let path = &parent.join(name);
        let parent = parent.as_path();
        let disk = device(parent)?;

        let (trash, original) = if device(nearest_existing(home_trash))? == disk {
            ensure_folder(home_trash, true)?;
            (home_trash.to_path_buf(), path.to_path_buf())
        } else {
            let top = top_of_disk(parent, disk)?;
            let trash = disk_trash(&top, uid)?;
            let relative = path
                .strip_prefix(&top)
                .map_err(|_| format!("{} is not under {}", path.display(), top.display()))?;
            (trash, relative.to_path_buf())
        };
        let files = trash.join("files");
        let info = trash.join("info");
        ensure_folder(&files, false)?;
        ensure_folder(&info, false)?;

        let contents = format!(
            "[Trash Info]\nPath={}\nDeletionDate={deletion_date}\n",
            escaped(original.as_os_str().as_bytes())
        );
        for attempt in 1..=1000_u32 {
            let mut kept_as = name.to_os_string();
            if attempt > 1 {
                kept_as.push(format!(".{attempt}"));
            }
            let mut info_name = kept_as.clone();
            info_name.push(".trashinfo");
            let info_file = info.join(&info_name);
            if files.join(&kept_as).symlink_metadata().is_ok() {
                continue;
            }
            // The info first, created only where none is: that claims the name.
            let mut file = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&info_file)
            {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("the trash cannot be written: {error}")),
            };
            let written = file
                .write_all(contents.as_bytes())
                .and_then(|()| file.sync_all());
            if let Err(error) = written {
                let _ = std::fs::remove_file(&info_file);
                return Err(format!("the trash cannot be written: {error}"));
            }
            return match std::fs::rename(path, files.join(&kept_as)) {
                Ok(()) => Ok(()),
                Err(error) => {
                    let _ = std::fs::remove_file(&info_file);
                    Err(format!("it could not be moved to the trash: {error}"))
                }
            };
        }
        Err("the trash already holds a thousand of that name".to_owned())
    }

    fn device(path: &Path) -> Result<u64, String> {
        std::fs::metadata(path)
            .map(|metadata| metadata.dev())
            .map_err(|error| format!("{} cannot be read: {error}", path.display()))
    }

    /// `path`, or the nearest folder above it that is there: what a trash not made yet would
    /// be on.
    fn nearest_existing(path: &Path) -> &Path {
        path.ancestors()
            .find(|ancestor| ancestor.exists())
            .unwrap_or(Path::new("/"))
    }

    /// The top of the disk `folder` is on: the highest folder above it on the same device.
    fn top_of_disk(folder: &Path, disk: u64) -> Result<PathBuf, String> {
        let mut top = folder.to_path_buf();
        while let Some(above) = top.parent() {
            if device(above)? != disk {
                break;
            }
            top = above.to_path_buf();
        }
        Ok(top)
    }

    /// The trash on the disk whose top is `top`: the shared `.Trash/<uid>` where the
    /// administrator has made one - a folder, not a link, with the sticky bit - else the
    /// user's own `.Trash-<uid>`, made now if need be.
    fn disk_trash(top: &Path, uid: u32) -> Result<PathBuf, String> {
        let shared = top.join(".Trash");
        if let Ok(metadata) = std::fs::symlink_metadata(&shared)
            && metadata.is_dir()
            && metadata.permissions().mode() & 0o1000 != 0
        {
            let mine = shared.join(uid.to_string());
            if ensure_folder(&mine, true).is_ok() {
                return Ok(mine);
            }
        }
        let own = top.join(format!(".Trash-{uid}"));
        ensure_folder(&own, true)?;
        Ok(own)
    }

    /// `folder` there, made for its user alone if it was not; a link or a file in its place
    /// is refused. With `parents`, the folders above it are made too.
    fn ensure_folder(folder: &Path, parents: bool) -> Result<(), String> {
        match std::fs::symlink_metadata(folder) {
            Ok(metadata) if metadata.is_dir() => Ok(()),
            Ok(_) => Err(format!("{} is not a folder", folder.display())),
            Err(_) => std::fs::DirBuilder::new()
                .recursive(parents)
                .mode(0o700)
                .create(folder)
                .map_err(|error| format!("{} cannot be made: {error}", folder.display())),
        }
    }

    /// A path as the specification writes it: escaped as a URI's path is, `/` kept.
    fn escaped(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len());
        for &byte in bytes {
            if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
                out.push(char::from(byte));
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    mod tests {
        use super::*;

        /// A folder of the test's own, with a "home trash" and a mod in it: never the
        /// player's own trash.
        fn place() -> (tempfile::TempDir, PathBuf, PathBuf) {
            let dir = tempfile::tempdir().unwrap();
            let home_trash = dir.path().join("home/.local/share/Trash");
            let mod_folder = dir.path().join("MODS/Quest Log (v 2.9)");
            std::fs::create_dir_all(mod_folder.join("Lua")).unwrap();
            std::fs::write(mod_folder.join("Quest Log.modinfo"), "<Mod/>").unwrap();
            (dir, home_trash, mod_folder)
        }

        #[test]
        fn a_folder_goes_to_the_trash_with_where_it_was_and_when() {
            let (_dir, home_trash, mod_folder) = place();
            let mod_folder = std::fs::canonicalize(&mod_folder).unwrap();
            move_to_trash(&mod_folder, &home_trash, 1000, "2026-12-01T17:05:09").unwrap();
            assert!(!mod_folder.exists());
            let kept = home_trash.join("files/Quest Log (v 2.9)");
            assert!(kept.join("Quest Log.modinfo").is_file(), "moved whole");
            let info =
                std::fs::read_to_string(home_trash.join("info/Quest Log (v 2.9).trashinfo"))
                    .unwrap();
            let escaped_path = escaped(mod_folder.as_os_str().as_bytes());
            assert_eq!(
                info,
                format!(
                    "[Trash Info]\nPath={escaped_path}\nDeletionDate=2026-12-01T17:05:09\n"
                )
            );
            assert!(escaped_path.contains("Quest%20Log%20%28v%202.9%29"), "{escaped_path}");
        }

        /// Where it was is said as the folders really are, not through a link on the way: the
        /// trash of the disk is looked for up those folders, and a link stopped the search
        /// short of the disk's top (found 2026-12-05).
        #[test]
        fn where_it_was_is_said_without_the_links_on_the_way() {
            let (dir, home_trash, _) = place();
            let real = std::fs::canonicalize(dir.path()).unwrap();
            std::os::unix::fs::symlink(real.join("MODS"), real.join("linked")).unwrap();
            let through_the_link = real.join("linked/Quest Log (v 2.9)");
            move_to_trash(&through_the_link, &home_trash, 1000, "2026-12-01T17:05:09").unwrap();
            let info =
                std::fs::read_to_string(home_trash.join("info/Quest Log (v 2.9).trashinfo"))
                    .unwrap();
            let real_path = escaped(real.join("MODS/Quest Log (v 2.9)").as_os_str().as_bytes());
            assert!(info.contains(&format!("Path={real_path}\n")), "{info}");
            assert!(real.join("linked").is_dir(), "the link itself stays");
        }

        /// A second of the same name is kept beside the first, not over it.
        #[test]
        fn a_name_the_trash_has_already_is_given_another() {
            let (_dir, home_trash, mod_folder) = place();
            move_to_trash(&mod_folder, &home_trash, 1000, "2026-12-01T17:05:09").unwrap();
            std::fs::create_dir_all(&mod_folder).unwrap();
            std::fs::write(mod_folder.join("second"), "2").unwrap();
            move_to_trash(&mod_folder, &home_trash, 1000, "2026-12-01T17:06:00").unwrap();
            assert!(home_trash.join("files/Quest Log (v 2.9)/Quest Log.modinfo").is_file());
            assert!(home_trash.join("files/Quest Log (v 2.9).2/second").is_file());
            assert!(home_trash.join("info/Quest Log (v 2.9).2.trashinfo").is_file());
        }

        /// What cannot be moved stays where it is, and leaves no info behind.
        #[test]
        fn what_is_not_there_or_not_a_full_path_is_refused() {
            let (_dir, home_trash, mod_folder) = place();
            assert!(
                move_to_trash(Path::new("MODS/x"), &home_trash, 1000, "2026-12-01T00:00:00")
                    .is_err()
            );
            let gone = mod_folder.with_file_name("not there");
            assert!(move_to_trash(&gone, &home_trash, 1000, "2026-12-01T00:00:00").is_err());
            assert!(mod_folder.exists());
            let infos = std::fs::read_dir(home_trash.join("info"))
                .map(|entries| entries.count())
                .unwrap_or(0);
            assert_eq!(infos, 0);
        }

        /// The real trash, on whichever disk `CIV5VP_TRASH_TRY` names a throwaway folder on:
        /// for a disk other than the home folder's, its own `.Trash-<uid>`.
        #[test]
        #[ignore = "moves the folder at CIV5VP_TRASH_TRY to the real trash"]
        fn a_folder_goes_to_the_real_trash() {
            let path = PathBuf::from(std::env::var_os("CIV5VP_TRASH_TRY").unwrap());
            crate::trash::move_to_trash(&path).unwrap();
            assert!(!path.exists());
        }

        #[test]
        fn a_path_is_escaped_as_a_uri_path_is() {
            assert_eq!(escaped(b"/a b/(v 2)/caf\xc3\xa9"), "/a%20b/%28v%202%29/caf%C3%A9");
        }
    }
}
