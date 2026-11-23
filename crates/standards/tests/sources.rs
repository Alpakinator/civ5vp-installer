//! Rules 2, 4 and 14, read off the source text.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.rs` file under `dir`, in a stable order.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// `path` relative to `root`, with `/` separators, for messages and lists.
fn relative(path: &Path, root: &Path) -> String {
    let path = path.strip_prefix(root).unwrap_or(path);
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Code lines of `file`, numbered from 1, with whole-line comments left out.
fn code_lines(file: &Path) -> Vec<(usize, String)> {
    fs::read_to_string(file)
        .unwrap()
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .map(|(index, line)| (index + 1, line.to_owned()))
        .collect()
}

/// Rule 2's three boundaries, as the Core declares them.
const BOUNDARIES: [&str; 3] = ["SourceProvider", "ToolchainRunner", "ModpackAssembler"];

#[test]
fn the_core_declares_exactly_its_three_boundaries() {
    let core = workspace().join("crates/core/src");
    let mut declared = Vec::new();
    for file in rust_files(&core) {
        for (number, line) in code_lines(&file) {
            if let Some(rest) = line.trim_start().strip_prefix("pub trait ") {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                declared.push((name, format!("{}:{number}", relative(&file, &core))));
            }
        }
    }
    let extra: Vec<_> = declared
        .iter()
        .filter(|(name, _)| !BOUNDARIES.contains(&name.as_str()))
        .collect();
    assert!(
        extra.is_empty(),
        "CODING_STANDARDS.md rule 2: the Core has exactly three injected boundaries, and a new \
         public trait in crates/core/src is a fourth: {extra:?}. That is an architectural \
         change. Raise it with the user first; once agreed it needs an ADR, an amendment to rule \
         2 and the name added to BOUNDARIES in crates/standards/tests/sources.rs. A trait that \
         is not injected into the Core should be pub(crate)."
    );
    let missing: Vec<_> = BOUNDARIES
        .iter()
        .filter(|boundary| !declared.iter().any(|(name, _)| name == *boundary))
        .collect();
    assert!(
        missing.is_empty(),
        "the Core no longer declares {missing:?}. A boundary that went away is an architectural \
         change too: amend CODING_STANDARDS.md rule 2, then BOUNDARIES in this file."
    );
}

/// The Core's one platform adapter; its module documentation says so.
const CORE_ADAPTER: &str = "detect/platform.rs";

/// Core files that held platform code before this check existed. The list only shrinks.
const NOT_YET_MOVED: [&str; 1] = ["replaced.rs"];

fn is_platform_cfg(line: &str) -> bool {
    let cfg = ["cfg(", "cfg!(", "cfg_attr("]
        .iter()
        .any(|form| line.contains(form));
    let platform = ["windows", "unix", "target_os", "target_family"]
        .iter()
        .any(|predicate| line.contains(predicate));
    cfg && platform
}

#[test]
fn platform_code_in_the_core_stays_in_its_adapter() {
    let core = workspace().join("crates/core/src");
    let mut stray = Vec::new();
    let mut moved = Vec::new();
    for file in rust_files(&core) {
        let name = relative(&file, &core);
        if name == CORE_ADAPTER {
            continue;
        }
        let hits: Vec<String> = code_lines(&file)
            .into_iter()
            .filter(|(_, line)| is_platform_cfg(line))
            .map(|(number, line)| format!("crates/core/src/{name}:{number}: {}", line.trim()))
            .collect();
        if NOT_YET_MOVED.contains(&name.as_str()) {
            if hits.is_empty() {
                moved.push(name);
            }
        } else {
            stray.extend(hits);
        }
    }
    assert!(
        stray.is_empty(),
        "CODING_STANDARDS.md rule 4: Core logic is platform-agnostic and tested on Linux, so \
         platform cfgs live only in crates/core/src/{CORE_ADAPTER}, the Core's one adapter. \
         Found: {stray:#?}. Move the platform-specific value or function into {CORE_ADAPTER} and \
         call it from where it is needed."
    );
    assert!(
        moved.is_empty(),
        "{moved:?} no longer hold platform code. Delete them from NOT_YET_MOVED in \
         crates/standards/tests/sources.rs, so platform code cannot come back there."
    );
}

/// Whether `line` is part of what sits on a function: an attribute, a comment, or the end of a
/// multi-line attribute.
fn decorates(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("#[") || line.starts_with("//") || line.starts_with(')')
}

#[test]
fn every_real_test_is_ignored() {
    let root = workspace();
    let mut files = Vec::new();
    for krate in fs::read_dir(root.join("crates")).unwrap() {
        let tests = krate.unwrap().path().join("tests");
        if !tests.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&tests).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with("real_") && name.ends_with(".rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    assert!(
        !files.is_empty(),
        "found no crates/*/tests/real_*.rs; has the naming changed?"
    );

    let mut eager = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        let lines: Vec<&str> = source.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            if !line.trim().starts_with("#[test]") {
                continue;
            }
            // The attributes and doc comments around `#[test]`, up to the `fn` they belong to.
            let above = lines[..index].iter().rev().take_while(|line| decorates(line));
            let below = lines[index + 1..].iter().take_while(|line| decorates(line));
            let ignored = above
                .chain(below)
                .any(|line| line.trim().starts_with("#[ignore"));
            if !ignored {
                let function = lines[index + 1..]
                    .iter()
                    .find(|line| line.contains("fn "))
                    .map_or("?", |line| line.trim());
                eager.push(format!(
                    "{}:{}: {function}",
                    relative(file, &root),
                    index + 1
                ));
            }
        }
    }
    assert!(
        eager.is_empty(),
        "CODING_STANDARDS.md rules 13 and 14: the tests in real_*.rs do the real thing \
         (downloads, clones, compiles) and run only on demand, never in the fast suite or on CI. \
         Not ignored: {eager:#?}. Add #[ignore = \"<what it needs>\"] under #[test], or move a \
         test that needs nothing real into a fast-suite file."
    );
}
