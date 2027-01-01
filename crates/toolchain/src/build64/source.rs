//! What the build reads off the patch's source before compiling anything: its lock, its
//! fingerprint, its major-civilisation setting, its feature markers and its source list.
//!
//! Each is a transcription of the patch's own `build.py`. The lock (`64bit/deps/dll.lock`)
//! names the DLL fork's commit the release was built from and a fingerprint of its sources; a
//! plain copy of that commit - which is what the Source Provider writes out - is the commit
//! only if the fingerprint matches, and the patch's build refuses one that does not. So does
//! this one: a DLL built from other sources than the release's would still pass the export
//! check and then play a different game.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{FortyThreeCivs, MergedMods};
use sha2::{Digest, Sha256};

use crate::error::{ToolchainError, io_error};

use super::flags::{MAJOR_CIVS_DEFINE, MARKER_DEFINES, SOURCE_LIST};

/// Where the lock is, relative to the source root.
pub const LOCK_FILE: &str = "64bit/deps/dll.lock";

/// The header that holds the upstream 43-civilisation switch, commented out by default.
pub const MAJOR_CIVS_HEADER: &str = "CvGameCoreDLLUtil/include/CustomModsGlobal.h";

/// `build.py`'s `FINGERPRINT_DIRS` and `FINGERPRINT_EXTS`: the DLL's inputs.
pub const FINGERPRINT_DIRS: &[&str] = &[
    "CvGameCoreDLL_Expansion2/",
    "CvGameCoreDLLUtil/",
    "CvGameDatabase/",
    "CvLocalization/",
    "CvWorldBuilderMap/",
    "FirePlace/",
    "ThirdPartyLibs/",
];
const FINGERPRINT_EXTENSIONS: &[&str] = &[".h", ".hpp", ".inl", ".c", ".cpp", ".def"];

/// `deps/dll.lock`'s `key = value` lines; continuation lines (indented) and comments are not
/// keys.
pub fn read_lock(text: &str) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    for line in text.lines() {
        if line.trim().is_empty()
            || line.trim_start().starts_with('#')
            || line.starts_with(char::is_whitespace)
        {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            fields.insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    fields
}

/// `build.py`'s v1 source fingerprint: the SHA-256 of one `path\tsha256\n` row per input file,
/// sorted, each file hashed with CRLF turned to LF. Returns the hash and the file count.
pub fn fingerprint(source_root: &Path) -> Result<(String, usize), ToolchainError> {
    let mut rows = Vec::new();
    let mut add = |relative: String, path: &Path| -> Result<(), ToolchainError> {
        let bytes = fs::read(path).map_err(|error| io_error("read a source file", path, &error))?;
        rows.push(format!("{relative}\t{:x}\n", Sha256::digest(crlf_to_lf(&bytes))));
        Ok(())
    };
    let list = source_root.join(SOURCE_LIST);
    if list.is_file() {
        add(SOURCE_LIST.to_owned(), &list)?;
    }
    for top in FINGERPRINT_DIRS {
        let dir = source_root.join(top.trim_end_matches('/'));
        if !dir.is_dir() {
            continue;
        }
        for file in files_under(&dir)? {
            let relative = relative_slashed(&file, source_root);
            let lowered = relative.to_ascii_lowercase();
            if FINGERPRINT_EXTENSIONS
                .iter()
                .any(|extension| lowered.ends_with(extension))
            {
                add(relative, &file)?;
            }
        }
    }
    rows.sort();
    let mut hasher = Sha256::new();
    for row in &rows {
        hasher.update(row.as_bytes());
    }
    Ok((format!("{:x}", hasher.finalize()), rows.len()))
}

fn crlf_to_lf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
            index += 1;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

/// What the lock says about this source, once its fingerprint has been checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedSource {
    /// `git describe` of the locked commit: `Release-5.5-38-g8459e414dd`.
    pub describe: String,
    pub commit: String,
    pub files: usize,
}

/// Check that `source_root` is the commit its lock names, as `build.py` does for a plain copy.
///
/// With `merged`, the source is that commit with the changes of DLL mods in it (ADR-0048), and
/// nothing vouches for it but the merge: the lock is only read for what the commit was.
pub fn check_locked(source_root: &Path, merged: bool) -> Result<LockedSource, ToolchainError> {
    let lock_path = source_root.join(LOCK_FILE);
    let text = fs::read_to_string(&lock_path).map_err(|error| {
        ToolchainError::new(
            "The source code of the 64-bit patch is incomplete, so the DLL cannot be built.",
            format!("cannot read {}: {error}", lock_path.display()),
        )
    })?;
    let lock = read_lock(&text);
    let (Some(describe), Some(commit), Some(fingerprint_line)) = (
        lock.get("describe"),
        lock.get("commit"),
        lock.get("fingerprint"),
    ) else {
        return Err(ToolchainError::new(
            "The installer cannot build the source code of the 64-bit patch in this form.",
            format!(
                "{} has no describe, commit and fingerprint lines",
                lock_path.display()
            ),
        ));
    };
    let parts: Vec<&str> = fingerprint_line.split_whitespace().collect();
    let (Some(&"v1"), Some(want_hash), Some(want_files)) = (
        parts.first(),
        parts.get(1),
        parts.get(2).and_then(|count| count.parse::<usize>().ok()),
    ) else {
        return Err(ToolchainError::new(
            "The installer cannot build the source code of the 64-bit patch in this form.",
            format!("unknown fingerprint form in {}: {fingerprint_line}", lock_path.display()),
        ));
    };
    let (hash, files) = fingerprint(source_root)?;
    if !merged && (hash != *want_hash || files != want_files) {
        return Err(ToolchainError::new(
            "The source code of the 64-bit patch does not match its release, so it is not built.",
            format!(
                "source fingerprint {hash} over {files} files; {LOCK_FILE} has {want_hash} over \
                 {want_files} files (commit {commit})"
            ),
        ));
    }
    Ok(LockedSource {
        describe: describe.clone(),
        commit: commit.clone(),
        files,
    })
}

/// The source's own `#define MOD_GLOBAL_MAX_MAJOR_CIVS (N)`, if one is live - `build.py`'s
/// `header_major_civs`. Block and line comments are stripped first.
pub fn header_major_civs(source_root: &Path) -> Result<Option<u32>, ToolchainError> {
    let path = source_root.join(MAJOR_CIVS_HEADER);
    let bytes = fs::read(&path).map_err(|error| io_error("read a source file", &path, &error))?;
    let text = strip_block_comments(&String::from_utf8_lossy(&bytes));
    let mut live = Vec::new();
    for line in text.lines() {
        let code = line.split("//").next().unwrap_or("");
        let Some(rest) = code.trim_start().strip_prefix('#') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix("define") else {
            continue;
        };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let Some(value) = rest.trim_start().strip_prefix(MAJOR_CIVS_DEFINE) else {
            continue;
        };
        if value.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        live.push(value.trim().to_owned());
    }
    let unbuildable = |detail: String| {
        ToolchainError::new(
            "The source code of the 64-bit patch sets its number of civilizations in a way the \
             installer cannot build.",
            detail,
        )
    };
    match live.as_slice() {
        [] => Ok(None),
        [value] => value
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim()
            .parse::<u32>()
            .map(Some)
            .map_err(|_| unbuildable(format!("{MAJOR_CIVS_HEADER}: {value:?} is not a number"))),
        _ => Err(unbuildable(format!(
            "{MAJOR_CIVS_HEADER} has {} live {MAJOR_CIVS_DEFINE} lines",
            live.len()
        ))),
    }
}

fn strip_block_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("*/") {
            Some(end) => {
                // Newlines kept, so line structure stays.
                out.extend(after[..end].chars().filter(|c| *c == '\n'));
                rest = &after[end + 2..];
            }
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The major-civilisation count's two effects: the `/D` on the DLL's compile (`None` when the
/// count is the source's own) and the tag in the version string (`m43`, empty for 22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MajorCivs {
    pub count: u32,
    pub define: Option<String>,
    pub tag: &'static str,
}

/// `build.py`'s `resolve_major_civs` for the two counts the patch validates.
pub fn resolve_major_civs(
    source_root: &Path,
    forty_three_civs: FortyThreeCivs,
) -> Result<MajorCivs, ToolchainError> {
    let (count, tag) = match forty_three_civs {
        FortyThreeCivs::Enabled => (43, "m43"),
        FortyThreeCivs::Disabled => (22, ""),
    };
    match header_major_civs(source_root)? {
        Some(own) if own != count => Err(ToolchainError::new(
            "The source code of the 64-bit patch is set to another number of civilizations than \
             asked for, so it is not built.",
            format!("the source sets {MAJOR_CIVS_DEFINE} to {own} in {MAJOR_CIVS_HEADER}, the build wants {count}"),
        )),
        Some(_) => Ok(MajorCivs {
            count,
            define: None,
            tag,
        }),
        None => Ok(MajorCivs {
            count,
            define: (count != 22).then(|| format!("/D{MAJOR_CIVS_DEFINE}={count}")),
            tag,
        }),
    }
}

/// `CURRENT_GAMECORE_VERSION` for a plain copy of the locked commit: `"<describe> Copy"`, with
/// `+m43` after the describe for the 43-civ DLL, so it never reports itself as the other one
/// (the save carries the string).
///
/// A DLL with mods merged in says so the same way: `+mods.<tag>` (ADR-0048).
pub fn version_string(
    locked: &LockedSource,
    major: &MajorCivs,
    mods: Option<&MergedMods>,
) -> String {
    let mut version = locked.describe.clone();
    if !major.tag.is_empty() {
        version.push('+');
        version.push_str(major.tag);
    }
    if let Some(mods) = mods {
        version.push_str("+mods.");
        version.push_str(&mods.tag);
    }
    version.push_str(" Copy");
    version
}

/// [`source_list`] with the files DLL mods added, each once.
pub fn with_added(
    mut sources: Vec<String>,
    source_root: &Path,
    mods: Option<&MergedMods>,
) -> Result<Vec<String>, ToolchainError> {
    for added in mods.map(|mods| mods.added_sources.as_slice()).unwrap_or_default() {
        let added = resolve_case(source_root, added)?;
        if !sources.iter().any(|listed| listed.eq_ignore_ascii_case(&added)) {
            sources.push(added);
        }
    }
    Ok(sources)
}

/// The marker defines this source has the headers for, in the patch's order: of the release's own
/// list, `named`, or of [`MARKER_DEFINES`] for one that has none.
pub fn marker_defines(
    source_root: &Path,
    named: Option<&[(String, Vec<String>)]>,
) -> Vec<String> {
    let known: Vec<(String, Vec<String>)> = match named {
        Some(named) => named.to_vec(),
        None => MARKER_DEFINES
            .iter()
            .map(|(header, defines)| {
                let defines = defines.iter().map(|define| (*define).to_owned());
                ((*header).to_owned(), defines.collect())
            })
            .collect(),
    };
    known
        .into_iter()
        .filter(|(header, _)| {
            source_root
                .join("CvGameCoreDLL_Expansion2")
                .join(header)
                .is_file()
        })
        .flat_map(|(_, defines)| defines)
        .collect()
}

/// The DLL's sources, from `build_vp_clang.py`'s `CPP = [...]`, each resolved
/// case-insensitively against the disk - the list was written on Windows.
pub fn source_list(source_root: &Path) -> Result<Vec<String>, ToolchainError> {
    let path = source_root.join(SOURCE_LIST);
    let text = fs::read_to_string(&path)
        .map_err(|error| io_error("read the DLL's source list", &path, &error))?;
    let unreadable = || {
        ToolchainError::new(
            "The installer cannot build the source code of the 64-bit patch in this form.",
            format!("no CPP = [...] list in {}", path.display()),
        )
    };
    let start = text
        .lines()
        .position(|line| line.starts_with("CPP = ["))
        .ok_or_else(unreadable)?;
    let mut sources = Vec::new();
    for line in text.lines().skip(start + 1) {
        if line.starts_with(']') {
            return Ok(sources);
        }
        // `'CvGameCoreDLL_Expansion2\\Lua\\CvLuaArea.cpp',` - one quoted name per line.
        let mut rest = line;
        while let Some(open) = rest.find('\'') {
            let after = &rest[open + 1..];
            let Some(close) = after.find('\'') else {
                break;
            };
            let name = &after[..close];
            if name.ends_with(".cpp") {
                sources.push(resolve_case(source_root, &name.replace("\\\\", "/"))?);
            }
            rest = &after[close + 1..];
        }
    }
    Err(unreadable())
}

/// `relative` resolved part by part against the disk, case-insensitively where the exact
/// spelling is not there.
pub fn resolve_case(root: &Path, relative: &str) -> Result<String, ToolchainError> {
    let mut current = root.to_path_buf();
    let mut parts = Vec::new();
    for part in relative.split('/').filter(|part| !part.is_empty()) {
        let hit = if current.join(part).exists() {
            part.to_owned()
        } else {
            let mut names: Vec<String> = fs::read_dir(&current)
                .map_err(|error| io_error("list a source folder", &current, &error))?
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.eq_ignore_ascii_case(part))
                .collect();
            names.sort();
            names.into_iter().next().ok_or_else(|| {
                ToolchainError::new(
                    "The source code of the 64-bit patch is missing a file it lists.",
                    format!("{relative}: {part} not found in {}", current.display()),
                )
            })?
        };
        current.push(&hit);
        parts.push(hit);
    }
    Ok(parts.join("/"))
}

/// Every regular file under `root` (symlinks followed to files, as Python's `is_file`), sorted.
pub fn files_under(root: &Path) -> Result<Vec<PathBuf>, ToolchainError> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries =
            fs::read_dir(&dir).map_err(|error| io_error("list a source folder", &dir, &error))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(path);
            } else if path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// `path` relative to `root`, `/`-separated.
pub fn relative_slashed(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    #[test]
    fn the_lock_reads_keys_and_ignores_comments_and_continuations() {
        let lock = read_lock(
            "# comment\nrepository  = https://example.invalid/x.git\ncommit      = abc\n\
             describe    = Release-5.5-38-g8459e414dd\nsource      = either: git\n\
             \x20             or: tar\nfingerprint = v1 f00 492 files\n",
        );
        assert_eq!(lock["describe"], "Release-5.5-38-g8459e414dd");
        assert_eq!(lock["commit"], "abc");
        assert_eq!(lock["fingerprint"], "v1 f00 492 files");
        assert_eq!(lock["source"], "either: git");
        assert!(!lock.contains_key("or: tar"));
    }

    /// The fingerprint by hand, for a two-file tree: CRLF is LF, the extensions filter, the
    /// rows sort, `build_vp_clang.py` is in it.
    #[test]
    fn the_fingerprint_is_build_pys() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "build_vp_clang.py", "CPP = [\n]\n");
        write(root, "CvGameCoreDLL_Expansion2/b.cpp", "int b;\r\n");
        write(root, "CvGameCoreDLL_Expansion2/a.H", "int a;\n");
        write(root, "CvGameCoreDLL_Expansion2/notes.txt", "ignored");
        write(root, "Elsewhere/c.cpp", "ignored");

        let (hash, files) = fingerprint(root).unwrap();

        let row = |name: &str, contents: &[u8]| format!("{name}\t{:x}\n", Sha256::digest(contents));
        let mut rows = [
            row("build_vp_clang.py", b"CPP = [\n]\n"),
            row("CvGameCoreDLL_Expansion2/b.cpp", b"int b;\n"),
            row("CvGameCoreDLL_Expansion2/a.H", b"int a;\n"),
        ];
        rows.sort();
        let expected = format!("{:x}", Sha256::digest(rows.concat().as_bytes()));
        assert_eq!((hash, files), (expected, 3));
    }

    #[test]
    fn a_source_whose_fingerprint_differs_from_the_lock_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "CvGameCoreDLL_Expansion2/a.cpp", "int a;\n");
        let (hash, _) = fingerprint(root).unwrap();
        write(
            root,
            LOCK_FILE,
            &format!("commit = abc\ndescribe = Release-9-1-gabc\nfingerprint = v1 {hash} 1 files\n"),
        );
        assert_eq!(
            check_locked(root, false).unwrap(),
            LockedSource {
                describe: "Release-9-1-gabc".into(),
                commit: "abc".into(),
                files: 1
            }
        );

        write(root, "CvGameCoreDLL_Expansion2/a.cpp", "int a = 1;\n");
        // The same source with mods merged in is not held to the fingerprint.
        assert!(check_locked(root, true).is_ok());
        let error = check_locked(root, false).unwrap_err();
        assert!(error.message().contains("does not match"), "{}", error.message());
        assert!(error.detail().contains(&hash), "{}", error.detail());
    }

    #[test]
    fn the_43_civ_build_gets_its_define_and_its_tag() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            MAJOR_CIVS_HEADER,
            "// #define MOD_GLOBAL_MAX_MAJOR_CIVS (43)\n/* #define MOD_GLOBAL_MAX_MAJOR_CIVS (62)\n*/\n\
             #define MOD_GLOBAL_MAX_MAJOR_CIVS_OTHER 5\n",
        );
        assert_eq!(header_major_civs(root).unwrap(), None);

        let standard = resolve_major_civs(root, FortyThreeCivs::Disabled).unwrap();
        assert_eq!(standard.define, None);
        let large = resolve_major_civs(root, FortyThreeCivs::Enabled).unwrap();
        assert_eq!(large.define.as_deref(), Some("/DMOD_GLOBAL_MAX_MAJOR_CIVS=43"));

        let locked = LockedSource {
            describe: "Release-5.5-38-g8459e414dd".into(),
            commit: String::new(),
            files: 0,
        };
        assert_eq!(version_string(&locked, &standard, None), "Release-5.5-38-g8459e414dd Copy");
        assert_eq!(version_string(&locked, &large, None), "Release-5.5-38-g8459e414dd+m43 Copy");
        let mods = MergedMods { tag: "0a1b2c3d".to_owned(), added_sources: Vec::new() };
        assert_eq!(
            version_string(&locked, &large, Some(&mods)),
            "Release-5.5-38-g8459e414dd+m43+mods.0a1b2c3d Copy"
        );
    }

    #[test]
    fn a_live_define_in_the_source_decides_and_a_conflicting_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, MAJOR_CIVS_HEADER, "  #  define MOD_GLOBAL_MAX_MAJOR_CIVS (43) // on\n");
        assert_eq!(header_major_civs(root).unwrap(), Some(43));
        let own = resolve_major_civs(root, FortyThreeCivs::Enabled).unwrap();
        assert_eq!((own.define, own.tag), (None, "m43"));
        assert!(resolve_major_civs(root, FortyThreeCivs::Disabled).is_err());

        write(
            root,
            MAJOR_CIVS_HEADER,
            "#define MOD_GLOBAL_MAX_MAJOR_CIVS (43)\n#define MOD_GLOBAL_MAX_MAJOR_CIVS 22\n",
        );
        assert!(header_major_civs(root).is_err());
    }

    #[test]
    fn the_source_list_is_read_and_resolved_against_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "CvGameCoreDLL_Expansion2/Lua/CvLuaArea.cpp", "");
        write(root, "CvGameCoreDLL_Expansion2/CvUnit.cpp", "");
        write(
            root,
            SOURCE_LIST,
            "import os\nCPP = [\n    'CvGameCoreDLL_Expansion2\\\\lua\\\\CvLuaArea.cpp',\n    \
             'CvGameCoreDLL_Expansion2\\\\CvUnit.cpp',\n]\nOTHER = ['x.cpp']\n",
        );

        // The list's `lua` is the disk's `Lua`: put right where the two are different folders.
        // On a disk that takes either for the other - Windows - the list's spelling stands.
        let listed = source_list(root).unwrap();
        let on_disk = [
            "CvGameCoreDLL_Expansion2/Lua/CvLuaArea.cpp",
            "CvGameCoreDLL_Expansion2/CvUnit.cpp",
        ];
        if cfg!(windows) {
            assert!(
                listed.len() == on_disk.len()
                    && listed.iter().zip(on_disk).all(|(a, b)| a.eq_ignore_ascii_case(b)),
                "{listed:?}"
            );
        } else {
            assert_eq!(listed, on_disk);
        }
    }

    #[test]
    fn marker_defines_follow_the_headers_present() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(marker_defines(root, None).is_empty());
        write(root, "CvGameCoreDLL_Expansion2/VP64SpeedDanger.h", "");
        write(root, "CvGameCoreDLL_Expansion2/VP64RenderEvents.h", "");
        assert_eq!(
            marker_defines(root, None),
            ["VP64_SPEED_DANGER", "VP64_SPEED_DANGER_DG7", "VP64_RENDER_EVENTS"]
        );
        // A release's own list takes the place of the one here.
        write(root, "CvGameCoreDLL_Expansion2/VP64Lamps.h", "");
        let named = [
            ("VP64Lamps.h".to_owned(), vec!["VP64_LAMPS".to_owned()]),
            ("VP64Rings.h".to_owned(), vec!["VP64_RINGS".to_owned()]),
            ("VP64RenderEvents.h".to_owned(), vec!["VP64_EVENTS".to_owned()]),
        ];
        assert_eq!(marker_defines(root, Some(&named)), ["VP64_LAMPS", "VP64_EVENTS"]);
        assert!(marker_defines(root, Some(&[])).is_empty());
    }
}
