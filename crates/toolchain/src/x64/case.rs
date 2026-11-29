//! Case aliases: making Windows' case-blind `#include`s and library names resolve on a
//! case-sensitive file system.
//!
//! The Windows SDK and the patch's sources were written on NTFS, where `<windows.h>` finds
//! `Windows.h` and `winmm.lib` finds `WinMM.Lib`. On Linux neither does. Rather than a list of
//! known offenders - the 32-bit toolchain's approach, `fixups.rs` - this is generic, the way the
//! patch's own Linux port and `xwin` do it: every name the files actually `#include` that does
//! not resolve as spelled, but does resolve case-insensitively, gets a symlink in an alias
//! folder that sits last on the include path. ADR-0023 lists `<MMSystem.h>` as the one the
//! sources need; the SDK's own headers need dozens more of each other (`<winbase.h>` for
//! `WinBase.h`, ...), which is why the toolchain's headers are scanned too.
//!
//! On Windows nothing here does anything: the file system already resolves every spelling.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{ToolchainError, io_error};

/// Whether aliases are needed on this host, and how one is made.
mod platform {
    use std::io;
    use std::path::Path;

    #[cfg(unix)]
    pub const CASE_SENSITIVE: bool = true;
    /// NTFS resolves every spelling already.
    #[cfg(not(unix))]
    pub const CASE_SENSITIVE: bool = false;

    #[cfg(unix)]
    pub fn symlink(target: &Path, link: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(target, link)
    }

    #[cfg(not(unix))]
    pub fn symlink(_target: &Path, _link: &Path) -> io::Result<()> {
        Ok(())
    }
}

/// Whether this host's file systems need aliases at all.
pub fn needed() -> bool {
    platform::CASE_SENSITIVE
}

/// The extensions of files whose `#include`s are read.
const SOURCE_EXTENSIONS: &[&str] = &["h", "hpp", "inl", "c", "cpp", "hxx", "ipp", ""];

/// Every name `#include`d by a source or header under `roots`, as written (`\` turned to `/`).
///
/// Extensionless files are read too, because the C++ standard library's headers have none.
pub fn included_names(roots: &[PathBuf]) -> Result<BTreeSet<String>, ToolchainError> {
    let mut names = BTreeSet::new();
    for root in roots {
        for file in files_under(root)? {
            let extension = file
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !SOURCE_EXTENSIONS.contains(&extension.as_str()) {
                continue;
            }
            let bytes =
                fs::read(&file).map_err(|error| io_error("read a header", &file, &error))?;
            names.extend(includes_in(&bytes));
        }
    }
    Ok(names)
}

/// The names in `#include <...>` and `#include "..."` lines - what the patch's
/// `^[ \t]*#[ \t]*include[ \t]*[<"]([^>"]+)[>"]` finds.
pub fn includes_in(text: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    for line in text.split(|byte| *byte == b'\n') {
        let rest = skip_blanks(line);
        let Some(rest) = rest.strip_prefix(b"#") else {
            continue;
        };
        let Some(rest) = skip_blanks(rest).strip_prefix(b"include") else {
            continue;
        };
        let rest = skip_blanks(rest);
        let Some((&open, rest)) = rest.split_first() else {
            continue;
        };
        if open != b'<' && open != b'"' {
            continue;
        }
        let Some(end) = rest.iter().position(|b| *b == b'>' || *b == b'"') else {
            continue;
        };
        let name = &rest[..end];
        if name.is_empty() || name.contains(&b'\n') {
            continue;
        }
        // Latin-1, like the patch's reader: a byte is a character.
        let name: String = name.iter().map(|b| char::from(*b)).collect();
        found.push(name.replace('\\', "/"));
    }
    found
}

fn skip_blanks(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| *b != b' ' && *b != b'\t')
        .unwrap_or(bytes.len());
    &bytes[start..]
}

/// Make an alias in `alias_dir` for every name in `names` that no folder in `search` holds as
/// spelled but `index` holds in another case. Returns `(name, target)` per alias, for the log.
///
/// `search` is everything the compiler would look in, the alias folder included - a name some
/// earlier scan already aliased is not aliased twice. `index` is built from the real folders
/// only, so an alias always points at a real file.
pub fn alias_includes(
    names: &BTreeSet<String>,
    search: &[PathBuf],
    index: &CaseIndex,
    alias_dir: &Path,
) -> Result<Vec<(String, PathBuf)>, ToolchainError> {
    let mut made = Vec::new();
    if !needed() {
        return Ok(made);
    }
    for name in names {
        if name.starts_with('/') || name.split('/').any(|part| part == "..") {
            continue;
        }
        if search.iter().any(|dir| dir.join(name).exists()) || alias_dir.join(name).exists() {
            continue;
        }
        let Some(target) = index.find(name) else {
            continue;
        };
        let link = alias_dir.join(name);
        if let Some(parent) = link.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| io_error("create a case alias folder", parent, &error))?;
        }
        platform::symlink(&link_target(target, &link), &link)
            .map_err(|error| io_error("make a case alias", &link, &error))?;
        made.push((name.clone(), target.to_path_buf()));
    }
    Ok(made)
}

/// Lower-case and upper-case aliases in `alias_dir` for every library in `lib_dirs` whose name
/// is spelled otherwise: `winmm.lib` and `WINMM.lib` for `WinMM.Lib`.
///
/// Libraries are named by the link line (`winmm.lib`) and by the objects' own directives
/// (`/DEFAULTLIB:MSVCRT` from code built by Microsoft's compiler), and lld-link looks for each
/// exactly as written. Both spellings cover every directive in the libraries the DLL links.
pub fn alias_libraries(
    lib_dirs: &[PathBuf],
    alias_dir: &Path,
) -> Result<usize, ToolchainError> {
    if !needed() {
        return Ok(0);
    }
    fs::create_dir_all(alias_dir)
        .map_err(|error| io_error("create a case alias folder", alias_dir, &error))?;
    let mut existing: BTreeSet<String> = BTreeSet::new();
    let mut libraries: Vec<(String, PathBuf)> = Vec::new();
    for dir in lib_dirs {
        // A folder that did not unpack is the completeness check's to report, by name.
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error("list a library folder", dir, &error)),
        };
        let mut names: Vec<(String, PathBuf)> = entries
            .flatten()
            .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
            .collect();
        names.sort();
        for (name, path) in names {
            existing.insert(name.clone());
            libraries.push((name, path));
        }
    }
    let mut made = 0;
    for (name, path) in &libraries {
        let Some((stem, extension)) = name.rsplit_once('.') else {
            continue;
        };
        if !extension.eq_ignore_ascii_case("lib") {
            continue;
        }
        for alias in [
            format!("{}.lib", stem.to_ascii_lowercase()),
            format!("{}.lib", stem.to_ascii_uppercase()),
        ] {
            if existing.contains(&alias) {
                continue;
            }
            let link = alias_dir.join(&alias);
            platform::symlink(&link_target(path, &link), &link)
                .map_err(|error| io_error("make a case alias", &link, &error))?;
            existing.insert(alias);
            made += 1;
        }
    }
    Ok(made)
}

/// What a symlink at `link` stores to reach `target`: the relative path between them, so the
/// toolchain folder can be moved or restored from a backup with its aliases intact.
fn link_target(target: &Path, link: &Path) -> PathBuf {
    let base: Vec<_> = link.parent().map(|p| p.components().collect()).unwrap_or_default();
    let target_parts: Vec<_> = target.components().collect();
    let common = base
        .iter()
        .zip(&target_parts)
        .take_while(|(a, b)| a == b)
        .count();
    if common == 0 {
        return target.to_path_buf();
    }
    let mut relative = PathBuf::new();
    for _ in common..base.len() {
        relative.push("..");
    }
    for part in &target_parts[common..] {
        relative.push(part.as_os_str());
    }
    relative
}

/// Every file under some folders, by its lower-cased path relative to the folder it is in.
///
/// The first folder wins on a collision, as the compiler's search order would.
pub struct CaseIndex {
    files: BTreeMap<String, PathBuf>,
}

impl CaseIndex {
    pub fn build(dirs: &[PathBuf]) -> Result<Self, ToolchainError> {
        let mut files = BTreeMap::new();
        for dir in dirs {
            for file in files_under(dir)? {
                let Ok(relative) = file.strip_prefix(dir) else {
                    continue;
                };
                let key = relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
                    .collect::<Vec<_>>()
                    .join("/");
                files.entry(key).or_insert(file);
            }
        }
        Ok(Self { files })
    }

    pub fn find(&self, name: &str) -> Option<&Path> {
        self.files.get(&name.to_lowercase()).map(PathBuf::as_path)
    }
}

/// Every regular file under `root`, sorted; symlinks are not followed and not listed.
fn files_under(root: &Path) -> Result<Vec<PathBuf>, ToolchainError> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error("list a folder", &dir, &error)),
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn include_lines_are_read_the_way_the_patch_reads_them() {
        let text = b"#include <windows.h>\n  #  include \"Sub\\File.h\"\n#include<MMSystem.h>\n\
                     // #include <commented.h> is not a directive\n#define X\n#include MACRO\n\
                     \t#include \"local.h\" // trailing\n#import <x>\n";
        assert_eq!(
            includes_in(text),
            ["windows.h", "Sub/File.h", "MMSystem.h", "local.h"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_name_found_only_in_another_case_gets_an_alias_and_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        let um = dir.path().join("um");
        fs::create_dir_all(um.join("gl")).unwrap();
        fs::write(um.join("mmsystem.h"), "mm").unwrap();
        fs::write(um.join("Windows.h"), "w").unwrap();
        fs::write(um.join("gl/GL.h"), "gl").unwrap();
        let alias_dir = dir.path().join("case");
        let names: BTreeSet<String> = ["MMSystem.h", "Windows.h", "gl/gl.h", "nowhere.h", "../up.h"]
            .into_iter()
            .map(String::from)
            .collect();
        let index = CaseIndex::build(std::slice::from_ref(&um)).unwrap();

        let made = alias_includes(&names, std::slice::from_ref(&um), &index, &alias_dir).unwrap();

        let aliased: Vec<&str> = made.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(aliased, ["MMSystem.h", "gl/gl.h"]);
        assert_eq!(fs::read_to_string(alias_dir.join("MMSystem.h")).unwrap(), "mm");
        assert_eq!(fs::read_to_string(alias_dir.join("gl/gl.h")).unwrap(), "gl");
        assert!(!alias_dir.join("Windows.h").exists());

        // A second scan finds the aliases already there.
        let again = alias_includes(&names, &[um, alias_dir.clone()], &index, &alias_dir).unwrap();
        assert!(again.is_empty());
    }

    #[test]
    fn aliases_point_at_their_files_relatively() {
        assert_eq!(
            link_target(Path::new("/c/sysroot/sdk/um/WinBase.h"), Path::new("/c/sysroot/case/include/winbase.h")),
            Path::new("../../sdk/um/WinBase.h")
        );
        assert_eq!(
            link_target(Path::new("/c/um/gl/GL.h"), Path::new("/c/case/gl/gl.h")),
            Path::new("../../um/gl/GL.h")
        );
    }

    #[cfg(unix)]
    #[test]
    fn libraries_get_lower_and_upper_case_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("WinMM.Lib"), "w").unwrap();
        fs::write(lib.join("msvcrt.lib"), "m").unwrap();
        fs::write(lib.join("notes.txt"), "n").unwrap();
        let alias_dir = dir.path().join("case");

        let made = alias_libraries(std::slice::from_ref(&lib), &alias_dir).unwrap();

        assert_eq!(made, 3);
        assert_eq!(fs::read_to_string(alias_dir.join("winmm.lib")).unwrap(), "w");
        assert_eq!(fs::read_to_string(alias_dir.join("WINMM.lib")).unwrap(), "w");
        assert_eq!(fs::read_to_string(alias_dir.join("MSVCRT.lib")).unwrap(), "m");
        assert!(!alias_dir.join("msvcrt.lib").exists());
    }
}
