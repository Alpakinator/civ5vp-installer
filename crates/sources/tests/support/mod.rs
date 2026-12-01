//! Fixture repositories for the fast suite.
//!
//! The per-commit suite stays off the network, but the interesting behaviour here - which
//! refs a Version resolves to, what a fetch brings back, what a checkout leaves on disk -
//! only exists if there is a real repository at the other end. So these tests build one:
//! real commits, real annotated and lightweight tags, real branches, written with the same
//! `gix` the installer uses, and fetched over a `file://` URL.
//!
//! One caveat worth stating plainly: `gix`'s `file://` transport spawns `git-upload-pack`, so
//! **these tests need git on the machine running them**. The installer never uses `file://` -
//! it only ever talks `https` to GitHub, which `gix` speaks in-process - so this is a
//! property of the fixtures, not of the shipped code.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use gix::objs::tree::{Entry, EntryKind};

/// A small Community-Patch-DLL-shaped repository with a history worth switching between.
pub struct UpstreamFixture {
    temp: tempfile::TempDir,
    releases: Vec<(String, gix::ObjectId)>,
    master_head: gix::ObjectId,
    second_release_commit: gix::ObjectId,
}

type File<'a> = (&'a str, &'a str);

impl UpstreamFixture {
    /// Build the fixture: three commits, four Releases, and a branch beside `master`.
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("upstream");
        fs::create_dir_all(&path).unwrap();
        gix::init(&path).unwrap();
        // Every ref the fixture writes gets a reflog entry, and a reflog entry needs an
        // identity.
        fs::write(
            path.join(".git/config"),
            "[user]\n\tname = Fixture\n\temail = fixture@example.invalid\n",
        )
        .unwrap();
        let repo = gix::open(&path).unwrap();

        let first = commit(
            &repo,
            "the first release",
            &[
                ("(1) Community Patch/(1) Community Patch.modinfo", "1.0"),
                ("(1) Community Patch/Kit/ReadMe.txt", "kit"),
                ("(1) Community Patch/RetiredInLaterVersions.txt", "retired"),
            ],
            &[],
        );
        let second = commit(
            &repo,
            "the second release",
            &[
                ("(1) Community Patch/(1) Community Patch.modinfo", "2.0"),
                ("(1) Community Patch/Kit/ReadMe.txt", "kit"),
                ("(2) Vox Populi/(2) Vox Populi.modinfo", "vp 2.0"),
            ],
            &[first],
        );
        let master_head = commit(
            &repo,
            "development since the second release",
            &[
                ("(1) Community Patch/(1) Community Patch.modinfo", "master"),
                ("(1) Community Patch/Kit/ReadMe.txt", "kit"),
                ("(2) Vox Populi/(2) Vox Populi.modinfo", "vp master"),
            ],
            &[second],
        );

        // Line ends, on a branch of their own: a `.gitattributes` like upstream's, a text
        // file it names, one it does not, and two it keeps as stored.
        let line_ends = commit(
            &repo,
            "files with every line-end rule",
            &[
                (
                    ".gitattributes",
                    "*.lua eol=crlf\n*.sh eol=lf\n*.ico -text\n",
                ),
                (
                    "(1) Community Patch/(1) Community Patch.modinfo",
                    "<Mod>\n</Mod>\n",
                ),
                ("(1) Community Patch/Named.lua", "a\nb\n"),
                ("(2) Vox Populi/Unnamed.fxsxml", "a\nb\n"),
                ("(2) Vox Populi/AlreadyWindows.fxsxml", "a\r\nb\r\n"),
                ("(2) Vox Populi/Unix.sh", "a\nb\n"),
                ("(2) Vox Populi/Icon.ico", "a\nb\n"),
                ("(2) Vox Populi/Art.dds", "DDS \0a\nb\n"),
            ],
            // `commit` advances one building ref, so this has to follow the last commit.
            &[master_head],
        );
        set_ref(&repo, "refs/heads/line-ends", line_ends);

        set_ref(&repo, "refs/heads/master", master_head);
        // A branch that is not `master`, so an Arbitrary Ref has something to point at.
        set_ref(&repo, "refs/heads/experimental", second);

        // Ordering has to be numeric, not alphabetic: 1.10 is newer than 1.9, and "1.10"
        // sorts before "1.9" as a string.
        set_ref(&repo, "refs/tags/Release-1.0", first);
        set_ref(&repo, "refs/tags/Release-1.9", first);
        set_ref(&repo, "refs/tags/Release-1.10", first);
        // Annotated, so the checkout path has to peel a tag object to reach the commit.
        repo.tag(
            "Release-2.0",
            second,
            gix::object::Kind::Commit,
            Some(signature()),
            "the second release",
            gix::refs::transaction::PreviousValue::Any,
        )
        .unwrap();
        // Not a Release, so it must not appear in the picker.
        set_ref(&repo, "refs/tags/experiment-42", second);

        Self {
            temp,
            releases: vec![
                ("Release-2.0".to_owned(), second),
                ("Release-1.10".to_owned(), first),
                ("Release-1.9".to_owned(), first),
                ("Release-1.0".to_owned(), first),
            ],
            master_head,
            second_release_commit: second,
        }
    }

    /// The fixture's URL, as the Upstream Cache would be configured with.
    pub fn url(&self) -> String {
        format!("file://{}", self.temp.path().join("upstream").display())
    }

    /// A URL that parses but points at nothing, for the failed-fetch case.
    pub fn unreachable_url(&self) -> String {
        format!(
            "file://{}",
            self.temp.path().join("not-a-repository").display()
        )
    }

    /// Where the Upstream Cache should live - beside the fixture, not inside it.
    pub fn cache_root(&self) -> PathBuf {
        self.temp.path().join("app-data/upstream-cache")
    }

    /// Release tags newest first, the order the picker is expected to produce.
    pub fn release_tags(&self) -> Vec<String> {
        self.releases.iter().map(|(tag, _)| tag.clone()).collect()
    }

    pub fn master_head(&self) -> String {
        self.master_head.to_hex().to_string()
    }

    /// The commit `Release-2.0` and the `experimental` branch both point at.
    pub fn second_release_commit(&self) -> String {
        self.second_release_commit.to_hex().to_string()
    }
}

/// Every file under `root` except the repository itself, as `/`-separated relative paths.
pub fn materialized_files(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    collect(root, root, &mut found);
    found.sort();
    found
}

fn collect(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        if path.is_dir() {
            collect(root, &path, found);
        } else {
            found.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

/// A fixed identity, so the fixture's commit ids are the same on every machine.
fn signature() -> gix::actor::SignatureRef<'static> {
    gix::actor::SignatureRef {
        name: "Fixture".into(),
        email: "fixture@example.invalid".into(),
        time: "1700000000 +0000",
    }
}

/// Write `files` as a tree and commit it without touching any working directory.
fn commit(
    repo: &gix::Repository,
    message: &str,
    files: &[File<'_>],
    parents: &[gix::ObjectId],
) -> gix::ObjectId {
    let tree = write_tree(repo, "", files);
    repo.commit_as(
        signature(),
        signature(),
        "refs/heads/fixture-building",
        message,
        tree,
        parents.iter().copied(),
    )
    .unwrap()
    .detach()
}

/// Build one tree object for `prefix`, recursing into every directory below it.
fn write_tree(repo: &gix::Repository, prefix: &str, files: &[File<'_>]) -> gix::ObjectId {
    let mut entries: Vec<Entry> = Vec::new();
    let mut directories: Vec<String> = Vec::new();

    for (path, contents) in files {
        let Some(relative) = path.strip_prefix(prefix) else {
            continue;
        };
        match relative.split_once('/') {
            None => entries.push(Entry {
                mode: EntryKind::Blob.into(),
                filename: relative.into(),
                oid: repo.write_blob(contents).unwrap().detach(),
            }),
            Some((directory, _)) => {
                if !directories.iter().any(|seen| seen == directory) {
                    directories.push(directory.to_owned());
                }
            }
        }
    }
    for directory in directories {
        let nested = format!("{prefix}{directory}/");
        entries.push(Entry {
            mode: EntryKind::Tree.into(),
            filename: directory.as_str().into(),
            oid: write_tree(repo, &nested, files),
        });
    }

    // Git compares tree entry names with a `/` appended to directories; writing them in any
    // other order produces a tree git considers malformed.
    entries.sort_by_key(|entry| {
        let mut key = entry.filename.to_vec();
        if entry.mode.is_tree() {
            key.push(b'/');
        }
        key
    });
    repo.write_object(&gix::objs::Tree { entries })
        .unwrap()
        .detach()
}

fn set_ref(repo: &gix::Repository, name: &str, target: gix::ObjectId) {
    repo.reference(
        name,
        target,
        gix::refs::transaction::PreviousValue::Any,
        "fixture",
    )
    .unwrap();
}

/// The 64-bit patch's fork, in miniature: Vox Populi's `Release-5.5`, the fork commit with the
/// patch's DLL changes on top, and the release tag that adds the patch's `64bit/` folder and
/// its lock - the shape of `artemigkh/Community-Patch-DLL` at 0.1b5h2.
pub struct Patch64ForkFixture {
    temp: tempfile::TempDir,
    fork_commit: gix::ObjectId,
    other_commit: gix::ObjectId,
}

/// A commit of the patch's own repository, which the fork does not hold: what a manifest's
/// `built.tools_commit` is. Its first seven digits name the tag the tools are exported under.
pub const FIXTURE_TOOLS_COMMIT: &str = "abc1234def5678900000000000000000000000ff";

/// Bytes nothing compresses, so whether they were sent again shows in the object store.
pub const UNCHANGED_ART_BYTES: usize = 512 * 1024;

impl Patch64ForkFixture {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fork");
        fs::create_dir_all(&path).unwrap();
        gix::init(&path).unwrap();
        fs::write(
            path.join(".git/config"),
            "[user]\n\tname = Fixture\n\temail = fixture@example.invalid\n",
        )
        .unwrap();
        let repo = gix::open(&path).unwrap();

        let art = incompressible(UNCHANGED_ART_BYTES);
        let art = String::from_utf8(art).unwrap();
        let mut release: Vec<(String, String)> = [
            (".gitattributes", "*.h eol=crlf\n*.cpp eol=crlf\n"),
            ("(1) Community Patch/(1) Community Patch.modinfo", "5.5\n"),
            ("CvGameCoreDLL_Expansion2/CvGame.cpp", "int a;\n"),
            ("CvGameCoreDLL_Expansion2/CvGame.h", "#pragma once\n"),
            ("CvGameCoreDLL_Expansion2/CvGameCoreDLL.def", "EXPORTS\n"),
            ("CvGameCoreDLL_Expansion2/notes.txt", "not fingerprinted\n"),
            ("CvGameCoreDLLUtil/include/CustomModsGlobal.h", "// mods\n"),
            ("CvGameDatabase/include/Database.h", "// db\n"),
            ("CvLocalization/include/Localization.h", "// loc\n"),
            ("CvWorldBuilderMap/include/WorldBuilderMap.h", "// wbm\n"),
            ("FirePlace/include/FireWorks/FDefNew.inl", "// fw\n"),
            ("ThirdPartyLibs/Lua51/include/lua.h", "// lua\n"),
            (
                "build_vp_clang.py",
                "CPP = [\n    'CvGameCoreDLL_Expansion2\\\\CvGame.cpp',\n]\n",
            ),
            ("clang.cpp", "// the 32-bit build's, not read\n"),
        ]
        .iter()
        .map(|(path, contents)| ((*path).to_owned(), (*contents).to_owned()))
        .collect();
        release.push(("(2) Vox Populi/Art.dds".to_owned(), art));
        let release_commit = commit(&repo, "5.5 Release", &borrowed(&release), &[]);
        set_ref(&repo, "refs/tags/Release-5.5", release_commit);

        let mut fork = release.clone();
        replace(&mut fork, "CvGameCoreDLL_Expansion2/CvGame.cpp", "int b;\n");
        fork.push((
            "CvGameCoreDLL_Expansion2/VP64RenderEvents.h".to_owned(),
            "// the patch's\n".to_owned(),
        ));
        let fork_commit = commit(
            &repo,
            "the patch's DLL changes",
            &borrowed(&fork),
            &[release_commit],
        );

        let tag = |name: &str, fingerprint: String, locked_commit: gix::ObjectId, parent| {
            let mut tools = fork.clone();
            let lock = format!(
                "# The DLL fork commit this repository builds against.\n\
                 repository  = https://example.invalid/fork.git\n\
                 commit      = {locked_commit}\n\
                 fingerprint = {fingerprint}\n\
                 source      = either: one way\n\
                 \x20             or: another\n"
            );
            for (path, contents) in [
                ("64bit/deps/dll.lock", lock.as_str()),
                ("64bit/deps/third-party.lock", "lua = 5.1\n"),
                (
                    "64bit/tools/x64-dll/closedlib-stubs/common/stublog.cpp",
                    "// stub\n",
                ),
                (
                    "64bit/tools/x64-dll/closedlib-stubs/FireWorks/fw_prelude.h",
                    "// prelude\n",
                ),
                ("64bit/tools/x64-dll/build.py", "# not read\n"),
                ("64bit/proxy/proxy.cpp", "// not read\n"),
            ] {
                tools.push((path.to_owned(), contents.to_owned()));
            }
            let id = commit(&repo, name, &borrowed(&tools), &[parent]);
            set_ref(&repo, &format!("refs/tags/{name}"), id);
            id
        };
        // `commit` advances one building ref, so each tag's commit follows the one before.
        let good = fingerprint(&fork);
        let tagged = tag("0.1b5h2", good.clone(), fork_commit, fork_commit);
        let wrong = format!("v1 {} 3 files", "0".repeat(64));
        let bad = tag("bad-lock", wrong, fork_commit, tagged);
        let other = tag("other-commit", good.clone(), release_commit, bad);
        // As 0.1b5h3 is published: the build tools under the tag `export/x64-<seven digits>`,
        // and the release's tag on the fork commit, which holds none.
        tag("export/x64-abc1234", good, fork_commit, other);
        set_ref(&repo, "refs/tags/0.1b5h3", fork_commit);
        set_ref(&repo, "refs/heads/x64", fork_commit);
        Self {
            temp,
            fork_commit,
            other_commit: release_commit,
        }
    }

    pub fn url(&self) -> String {
        format!("file://{}", self.temp.path().join("fork").display())
    }

    pub fn unreachable_url(&self) -> String {
        format!("file://{}", self.temp.path().join("nothing-here").display())
    }

    /// The App Data Store the Upstream Cache and the patch's cache live in.
    pub fn store(&self) -> PathBuf {
        self.temp.path().join("store")
    }

    pub fn fork_commit(&self) -> String {
        self.fork_commit.to_hex().to_string()
    }

    /// `Release-5.5`'s commit, which is not what the lock names.
    pub fn release_commit(&self) -> String {
        self.other_commit.to_hex().to_string()
    }
}

/// The patch's v1 fingerprint of `files`, stored with LF line ends as the fixture stores them.
fn fingerprint(files: &[(String, String)]) -> String {
    use sha2::{Digest, Sha256};
    const DIRS: [&str; 7] = [
        "CvGameCoreDLL_Expansion2/",
        "CvGameCoreDLLUtil/",
        "CvGameDatabase/",
        "CvLocalization/",
        "CvWorldBuilderMap/",
        "FirePlace/",
        "ThirdPartyLibs/",
    ];
    const EXTENSIONS: [&str; 6] = [".h", ".hpp", ".inl", ".c", ".cpp", ".def"];
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
    let mut rows: Vec<String> = files
        .iter()
        .filter(|(path, _)| {
            path == "build_vp_clang.py"
                || (DIRS.iter().any(|dir| path.starts_with(dir))
                    && EXTENSIONS
                        .iter()
                        .any(|ext| path.to_lowercase().ends_with(ext)))
        })
        .map(|(path, contents)| format!("{path}\t{}\n", hex(&Sha256::digest(contents.as_bytes()))))
        .collect();
    rows.sort();
    format!(
        "v1 {} {} files",
        hex(&Sha256::digest(rows.concat().as_bytes())),
        rows.len()
    )
}

fn borrowed(files: &[(String, String)]) -> Vec<File<'_>> {
    files
        .iter()
        .map(|(path, contents)| (path.as_str(), contents.as_str()))
        .collect()
}

fn replace(files: &mut [(String, String)], path: &str, contents: &str) {
    for file in files.iter_mut() {
        if file.0 == path {
            file.1 = contents.to_owned();
        }
    }
}

/// `length` printable bytes from a fixed generator: valid UTF-8, and nothing zlib can shrink
/// much.
fn incompressible(length: usize) -> Vec<u8> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            b'!' + (state % 94) as u8
        })
        .collect()
}
