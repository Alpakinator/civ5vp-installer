//! The files of Vox Populi a release of the patch changes (ADR-0050): fixes to its Lua and
//! interface files that go in with the patch.
//!
//! The rules are those of the patch's own installer, so both leave the same files. A file is
//! replaced only while it is Vox Populi's own, by SHA-256; one that is changed already counts
//! as done; anything else - another mod's, or a newer Vox Populi's - is left and named. In a
//! Modpack an interface file can lie twice, in `Mods` and in `UI`: both are changed or neither.
//! The changes go in after everything else of the Deployment is in place, in the game rather
//! than in the source: the App Data Store keeps Vox Populi as it was published, for the next
//! 32-bit install, and the Modpack is built from that.
//!
//! What was done is written into `vpproxy.ini` as comment lines, where the patch's crash
//! reports pick it up.

use std::path::{Path, PathBuf};

use super::package::under;
use super::{Patch64FileChange, Patch64FileRoot, Patch64Payload};
use crate::claimed::GameFolders;
use crate::{ClaimedFile, ClaimedFolder, DeploymentTarget, InstallError, InstallMode, tree};

/// What became of the changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// The lines for `vpproxy.ini`, without the comment mark.
    pub lines: Vec<String>,
    /// The files placed, for the log.
    pub placed: Vec<PathBuf>,
    /// The files left as they are, by name.
    pub left: Vec<String>,
}

/// Whether the change lies in a Claimed Folder or is a Claimed File: nothing else is written.
fn is_claimed(change: &Patch64FileChange) -> bool {
    let target = match change.root {
        Patch64FileRoot::Mods => DeploymentTarget::ModsFolder,
        Patch64FileRoot::Dlc => DeploymentTarget::DlcFolder,
        Patch64FileRoot::Text => {
            return ClaimedFile::ALL
                .iter()
                .any(|file| file.file_name() == change.path);
        }
    };
    // `..` would lead out of the folder the path begins with.
    let leads_out = |part: &str| matches!(part, "" | "." | "..");
    if change.path.split(['/', '\\']).any(leads_out) {
        return false;
    }
    let Some((folder, _)) = change.path.split_once('/') else {
        return false;
    };
    ClaimedFolder::ALL
        .iter()
        .any(|claimed| claimed.target() == target && claimed.folder_name() == folder)
}

fn sha256_of(path: &Path) -> Result<String, InstallError> {
    crate::sha256::sha256_hex_of_file(path).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: path.to_path_buf(),
        cause,
    })
}

fn read(path: &Path) -> Result<Vec<u8>, InstallError> {
    std::fs::read(path).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: path.to_path_buf(),
        cause,
    })
}

/// The SHA-256 of a Modpack's `UI` file without the lines the build put at its end to load other
/// mods' addins, and those lines.
fn without_hooks(contents: &[u8]) -> (String, Vec<u8>) {
    let mut end = contents.len();
    while let Some(body) = contents[..end].strip_suffix(b"\n") {
        let Some(begin) = body.iter().rposition(|&byte| byte == b'\n') else {
            break;
        };
        if !crate::modpack::is_hook_line(&body[begin + 1..]) {
            break;
        }
        end = begin;
    }
    (
        crate::sha256::sha256_hex(&contents[..end]),
        contents[end..].to_vec(),
    )
}

fn put_with_hooks(from: &Path, to: &Path, hooks: &[u8]) -> Result<(), InstallError> {
    let mut contents = read(from)?;
    contents.extend_from_slice(hooks);
    tree::write_file(to, &contents)
}

/// Make the changes of `payload` around `home`, the folder the patch was placed in, for a
/// Vox Populi whose DLL hashes to `dll_sha256`.
pub(crate) fn place(
    payload: &Patch64Payload,
    folders: &GameFolders,
    mode: InstallMode,
    home: &Path,
    dll_sha256: &str,
) -> Result<Outcome, InstallError> {
    let mut outcome = Outcome::default();
    let (Some(package), Some(changes_root), Some(mods)) = (
        &payload.release.package,
        &payload.changes_root,
        home.parent(),
    ) else {
        return Ok(outcome);
    };
    if package.file_changes.is_empty() {
        return Ok(outcome);
    }
    if !package
        .file_changes_dlls
        .iter()
        .any(|dll| dll.eq_ignore_ascii_case(dll_sha256))
    {
        outcome.lines.push(format!(
            "Vox Populi's own Lua fixes: not put in: this Vox Populi (DLL SHA-256 {dll_sha256}) \
             is not one the fixes are for, no file of Vox Populi was changed"
        ));
        return Ok(outcome);
    }

    let mut counts = Counts::default();
    for change in &package.file_changes {
        let name = change.name();
        let left = |outcome: &mut Outcome, why: String| {
            outcome.lines.push(why);
            outcome.left.push(name.clone());
        };
        if !is_claimed(change) {
            left(
                &mut outcome,
                format!(
                    "vpfix left (a file of the {} folder that the installer does not change): \
                     {name}",
                    match change.root {
                        Patch64FileRoot::Text => "My Games",
                        Patch64FileRoot::Dlc => "game",
                        Patch64FileRoot::Mods => "mods",
                    }
                ),
            );
            continue;
        }
        let from = under(changes_root, &change.from);
        let root = match change.root {
            Patch64FileRoot::Mods => mods,
            Patch64FileRoot::Dlc => &folders.dlc,
            Patch64FileRoot::Text => &folders.text,
        };
        let to = under(root, &change.path);

        let Some(before) = &change.before else {
            // A file Vox Populi does not have: added beside its others, never over one.
            if !to.parent().is_some_and(Path::is_dir) {
                counts.absent += 1;
            } else if !to.is_file() {
                tree::copy_file(&from, &to)?;
                outcome.placed.push(to);
                counts.placed += 1;
                counts.added += 1;
            } else {
                let found = sha256_of(&to)?;
                if found == change.after {
                    counts.already += 1;
                } else {
                    left(
                        &mut outcome,
                        format!(
                            "vpfix left (a file the installer did not put there: another mod's \
                             or a newer Vox Populi's): {name} SHA-256 {found}"
                        ),
                    );
                }
            }
            continue;
        };
        let ui_name = change
            .modpack_ui_copy
            .as_ref()
            .filter(|_| mode == InstallMode::Modpack && change.root == Patch64FileRoot::Mods);
        let ui = match ui_name.zip(mods.parent()) {
            None => None,
            Some((ui_name, pack)) => {
                let path = pack.join("UI").join(ui_name);
                let (sha, hooks) = if path.is_file() {
                    let (sha, hooks) = without_hooks(&read(&path)?);
                    (Some(sha), hooks)
                } else {
                    (None, Vec::new())
                };
                Some((ui_name, path, sha, hooks))
            }
        };
        let ui_is = |wanted: &String| {
            ui.as_ref()
                .is_none_or(|(_, _, sha, _)| sha.as_ref() == Some(wanted))
        };
        if !to.is_file() {
            // The Modpack built here keeps such a file in `UI` only. Without the folder of the
            // mod that brings it, the one there is the game's own.
            let Some((ui_name, path, Some(sha), hooks)) = &ui else {
                counts.absent += 1;
                continue;
            };
            if !to.parent().is_some_and(Path::is_dir) {
                counts.absent += 1;
            } else if sha == before {
                put_with_hooks(&from, path, hooks)?;
                outcome.placed.push(path.clone());
                counts.placed += 1;
            } else if *sha == change.after {
                counts.already += 1;
            } else {
                left(
                    &mut outcome,
                    format!(
                        "vpfix left (the modpack's copy UI\\{ui_name} is another file, SHA-256 \
                         {sha}): {name}"
                    ),
                );
            }
            continue;
        }
        let found = sha256_of(&to)?;
        if found == *before && ui_is(before) {
            tree::copy_file(&from, &to)?;
            outcome.placed.push(to);
            if let Some((_, path, _, hooks)) = &ui {
                put_with_hooks(&from, path, hooks)?;
                outcome.placed.push(path.clone());
            }
            counts.placed += 1;
        } else if found == change.after && ui_is(&change.after) {
            counts.already += 1;
        } else {
            let why = match &ui {
                _ if found != *before && found != change.after => format!(
                    "vpfix left (not Vox Populi's own file: changed by another mod or by hand): \
                     {name} SHA-256 {found}"
                ),
                Some((ui_name, _, Some(sha), _)) => format!(
                    "vpfix left (the modpack's copy UI\\{ui_name} is another file, SHA-256 \
                     {sha}; both or neither): {name}"
                ),
                Some((ui_name, _, None, _)) => format!(
                    "vpfix left (the modpack's copy UI\\{ui_name} is missing; both or neither): \
                     {name}"
                ),
                None => format!("vpfix left: {name} SHA-256 {found}"),
            };
            left(&mut outcome, why);
        }
    }
    let summary = summary(&package.file_changes, &counts, &outcome.left);
    outcome.lines.push(summary);
    Ok(outcome)
}

#[derive(Default)]
struct Counts {
    placed: usize,
    added: usize,
    already: usize,
    absent: usize,
}

/// The one line that says how it went, in the words of the patch's own installer: its crash
/// reports are read by them.
fn summary(changes: &[Patch64FileChange], counts: &Counts, left: &[String]) -> String {
    let has_own = changes.iter().any(|change| change.pull_requests.is_empty());
    let mut requests: Vec<&str> = Vec::new();
    for request in changes.iter().flat_map(|change| &change.pull_requests) {
        if !requests.contains(&request.as_str()) {
            requests.push(request);
        }
    }
    let requests = requests.join(",");
    let mut line = match (has_own, requests.is_empty()) {
        (false, _) => format!("Vox Populi's own Lua fixes (pull requests {requests}): "),
        (true, true) => "the patch's own Lua changes to Vox Populi: ".to_owned(),
        (true, false) => format!(
            "Vox Populi's own Lua fixes (pull requests {requests}) and the patch's own Lua \
             changes: "
        ),
    };
    line.push_str(&format!(
        "{} of {} files replaced by {}",
        counts.placed,
        changes.len(),
        if has_own {
            "the changed versions"
        } else {
            "Vox Populi's fixed versions"
        }
    ));
    if counts.added > 0 {
        line.push_str(&format!(
            " ({} of them added: Vox Populi has no such file)",
            counts.added
        ));
    }
    if counts.already > 0 {
        line.push_str(&format!(", {} already fixed", counts.already));
    }
    if counts.absent > 0 {
        line.push_str(&format!(
            ", {} not installed (not used by this Vox Populi)",
            counts.absent
        ));
    }
    if !left.is_empty() {
        line.push_str(&format!(
            ", {} left as they are (changed by another mod or by hand: {})",
            left.len(),
            left.join("; ")
        ));
    }
    line
}

/// Append `lines` to the proxy's settings as comments.
pub(crate) fn note_in(proxy_ini: &Path, lines: &[String]) -> Result<(), InstallError> {
    if lines.is_empty() {
        return Ok(());
    }
    let mut text = std::fs::read(proxy_ini).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: proxy_ini.to_path_buf(),
        cause,
    })?;
    for line in lines {
        text.extend_from_slice(format!("# {line}\r\n").as_bytes());
    }
    tree::write_file(proxy_ini, &text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use super::super::{Patch64Package, Patch64Release};
    use super::*;

    const DLL_SHA: &str = "dll";

    fn sha(text: &str) -> String {
        crate::sha256::sha256_hex(text.as_bytes())
    }

    /// A game with one folder of Vox Populi in MODS and in a Modpack, and the release's files.
    struct Setup {
        dir: tempfile::TempDir,
        changes: Vec<Patch64FileChange>,
    }

    impl Setup {
        fn new() -> Self {
            let setup = Self {
                dir: tempfile::tempdir().unwrap(),
                changes: Vec::new(),
            };
            for folder in ["MODS", "Text", "Game/Assets/DLC"] {
                fs::create_dir_all(setup.dir.path().join(folder)).unwrap();
            }
            setup
        }

        fn write(&self, path: &str, text: &str) {
            let path = under(self.dir.path(), path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(under(self.dir.path(), path)).unwrap()
        }

        /// The release changes `path` from "before" - or adds it - to "after".
        fn change(&mut self, root: Patch64FileRoot, path: &str, adds: bool, ui: Option<&str>) {
            let from = match root {
                Patch64FileRoot::Text => format!("VPUI Text/{path}"),
                _ => path.to_owned(),
            };
            self.write(&format!("changes/{from}"), "after");
            self.changes.push(Patch64FileChange {
                root,
                path: path.to_owned(),
                before: (!adds).then(|| sha("before")),
                after: sha("after"),
                modpack_ui_copy: ui.map(str::to_owned),
                from,
                pull_requests: vec!["7".to_owned()],
            });
        }

        fn place(&self, mode: InstallMode, dll: &str) -> Outcome {
            let root = self.dir.path();
            let folders = GameFolders {
                mods: root.join("MODS"),
                dlc: root.join("Game/Assets/DLC"),
                text: root.join("Text"),
                game_root: root.join("Game"),
            };
            let payload = Patch64Payload {
                release: Patch64Release {
                    label: "1".to_owned(),
                    tag: "1".to_owned(),
                    vp_release: "Release-2.0".to_owned(),
                    forty_three_civs: false,
                    asset_name: String::new(),
                    asset_url: String::new(),
                    size: 0,
                    sha256: None,
                    published: String::new(),
                    prerelease: false,
                    profile: None,
                    package: Some(Arc::new(Patch64Package {
                        file_changes: self.changes.clone(),
                        file_changes_dlls: vec![DLL_SHA.to_owned()],
                        ..Patch64Package::default()
                    })),
                    needs_newer_launcher: false,
                },
                packs: Vec::new(),
                options: Vec::new(),
                exe_builds: Vec::new(),
                runtime_minimum: None,
                changes_root: Some(root.join("changes")),
            };
            let home = match mode {
                InstallMode::Mods => folders.mods.join("(1) Community Patch"),
                InstallMode::Modpack => folders.dlc.join("VP_MODPACK/Mods/(1) Community Patch"),
            };
            place(&payload, &folders, mode, &home, dll).unwrap()
        }
    }

    #[test]
    fn vox_populis_own_files_are_changed_in_all_three_places() {
        let mut setup = Setup::new();
        setup.change(
            Patch64FileRoot::Mods,
            "(2) Vox Populi/LUA/A.lua",
            false,
            None,
        );
        setup.change(Patch64FileRoot::Dlc, "UI_bc1/B.lua", false, None);
        setup.change(Patch64FileRoot::Text, "VPUI_tips_en_us.xml", false, None);
        setup.change(Patch64FileRoot::Dlc, "VPUI/New.lua", true, None);
        setup.change(
            Patch64FileRoot::Mods,
            "(4a) Squads for VP/C.lua",
            false,
            None,
        );
        setup.write("MODS/(2) Vox Populi/LUA/A.lua", "before");
        setup.write("Game/Assets/DLC/UI_bc1/B.lua", "before");
        setup.write("Text/VPUI_tips_en_us.xml", "before");
        setup.write("Game/Assets/DLC/VPUI/Other.lua", "");
        let outcome = setup.place(InstallMode::Mods, DLL_SHA);
        for path in [
            "MODS/(2) Vox Populi/LUA/A.lua",
            "Game/Assets/DLC/UI_bc1/B.lua",
            "Text/VPUI_tips_en_us.xml",
            "Game/Assets/DLC/VPUI/New.lua",
        ] {
            assert_eq!(setup.read(path), "after", "{path}");
        }
        assert_eq!(
            outcome.lines,
            [
                "Vox Populi's own Lua fixes (pull requests 7): 4 of 5 files replaced by Vox \
                 Populi's fixed versions (1 of them added: Vox Populi has no such file), 1 not \
                 installed (not used by this Vox Populi)"
            ]
        );
        assert!(outcome.left.is_empty());

        // The second time everything is as it should be.
        let again = setup.place(InstallMode::Mods, DLL_SHA);
        assert!(again.placed.is_empty() && again.left.is_empty());
        assert!(again.lines[0].contains("0 of 5"), "{:?}", again.lines);
        assert!(
            again.lines[0].contains("4 already fixed"),
            "{:?}",
            again.lines
        );
    }

    #[test]
    fn a_file_something_else_changed_is_left_and_named() {
        let mut setup = Setup::new();
        setup.change(Patch64FileRoot::Mods, "(2) Vox Populi/A.lua", false, None);
        setup.change(Patch64FileRoot::Dlc, "VPUI/New.lua", true, None);
        setup.write("MODS/(2) Vox Populi/A.lua", "a player's");
        setup.write("Game/Assets/DLC/VPUI/New.lua", "another mod's");
        let outcome = setup.place(InstallMode::Mods, DLL_SHA);
        assert!(outcome.placed.is_empty());
        assert_eq!(setup.read("MODS/(2) Vox Populi/A.lua"), "a player's");
        assert_eq!(setup.read("Game/Assets/DLC/VPUI/New.lua"), "another mod's");
        assert_eq!(outcome.left, ["(2) Vox Populi\\A.lua", "VPUI\\New.lua"]);
        assert_eq!(
            outcome.lines[0],
            format!(
                "vpfix left (not Vox Populi's own file: changed by another mod or by hand): \
                 (2) Vox Populi\\A.lua SHA-256 {}",
                sha("a player's")
            )
        );
    }

    #[test]
    fn the_modpacks_two_copies_are_changed_together_or_not_at_all() {
        const IN_MODS: &str = "Game/Assets/DLC/VP_MODPACK/Mods/(2) Vox Populi/A.lua";
        const IN_UI: &str = "Game/Assets/DLC/VP_MODPACK/UI/A.lua";
        let mut setup = Setup::new();
        setup.change(
            Patch64FileRoot::Mods,
            "(2) Vox Populi/A.lua",
            false,
            Some("A.lua"),
        );
        setup.write(IN_MODS, "before");
        let missing = setup.place(InstallMode::Modpack, DLL_SHA);
        assert!(missing.lines[0].contains("UI\\A.lua is missing"));
        setup.write(IN_UI, "before, and a line of another mod");
        let other = setup.place(InstallMode::Modpack, DLL_SHA);
        assert!(other.lines[0].contains("UI\\A.lua is another file"));
        assert_eq!(setup.read(IN_MODS), "before");

        setup.write(IN_UI, "before");
        let both = setup.place(InstallMode::Modpack, DLL_SHA);
        assert_eq!(both.placed.len(), 2);
        assert_eq!(setup.read(IN_MODS), "after");
        assert_eq!(setup.read(IN_UI), "after");
    }

    /// The Modpack built here has CityView.lua and its like in `UI` only, with a line at the end
    /// for each addin of another mod.
    #[test]
    fn a_modpack_file_kept_only_in_ui_is_changed_and_keeps_its_hooks() {
        const IN_MODS: &str = "Game/Assets/DLC/VP_MODPACK/Mods/(3a) VP - EUI Compatibility Files";
        const IN_UI: &str = "Game/Assets/DLC/VP_MODPACK/UI/A.lua";
        const HOOKS: &str = "\nContextPtr:LoadNewContext(\"One\");\n\
                             \ng_uiAddins[#g_uiAddins + 1] = \"Two\";\n";
        let mut setup = Setup::new();
        setup.change(
            Patch64FileRoot::Mods,
            "(3a) VP - EUI Compatibility Files/LUA/A.lua",
            false,
            Some("A.lua"),
        );
        // No EUI in the pack: the game's own file.
        setup.write(IN_UI, "before");
        let without = setup.place(InstallMode::Modpack, DLL_SHA);
        assert!(without.placed.is_empty() && without.left.is_empty());

        setup.write(&format!("{IN_MODS}/LUA/Other.lua"), "");
        for hooks in ["", HOOKS] {
            setup.write(IN_UI, &format!("before{hooks}"));
            let outcome = setup.place(InstallMode::Modpack, DLL_SHA);
            assert_eq!(outcome.placed.len(), 1);
            assert!(outcome.lines[0].contains("1 of 1"), "{:?}", outcome.lines);
            assert_eq!(setup.read(IN_UI), format!("after{hooks}"));
            let again = setup.place(InstallMode::Modpack, DLL_SHA);
            assert!(again.lines[0].contains("1 already fixed"), "{:?}", again.lines);
        }

        setup.write(IN_UI, "another mod's");
        let other = setup.place(InstallMode::Modpack, DLL_SHA);
        assert_eq!(other.left.len(), 1);
        assert_eq!(setup.read(IN_UI), "another mod's");
    }

    #[test]
    fn nothing_is_changed_for_another_dll_or_outside_the_claimed_folders() {
        let mut setup = Setup::new();
        setup.change(Patch64FileRoot::Mods, "(2) Vox Populi/A.lua", false, None);
        setup.write("MODS/(2) Vox Populi/A.lua", "before");
        let other = setup.place(InstallMode::Mods, "another");
        assert!(other.placed.is_empty());
        assert!(other.lines[0].contains("DLL SHA-256 another"));

        let mut setup = Setup::new();
        setup.change(Patch64FileRoot::Mods, "Some Mod/A.lua", false, None);
        setup.change(Patch64FileRoot::Dlc, "Expansion2/A.lua", false, None);
        setup.change(Patch64FileRoot::Text, "Other.xml", false, None);
        for path in [
            "MODS/Some Mod/A.lua",
            "Game/Assets/DLC/Expansion2/A.lua",
            "Text/Other.xml",
        ] {
            setup.write(path, "before");
        }
        let outside = setup.place(InstallMode::Mods, DLL_SHA);
        assert!(outside.placed.is_empty());
        assert_eq!(outside.left.len(), 3);
        assert_eq!(setup.read("Game/Assets/DLC/Expansion2/A.lua"), "before");

        // Nor by a path that begins in one of them and leads out of it.
        let mut setup = Setup::new();
        setup.write("MODS/(2) Vox Populi/A.lua", "before");
        setup.write("MODS/Some Mod/A.lua", "before");
        for path in [
            "(2) Vox Populi/../Some Mod/A.lua",
            "(2) Vox Populi/./A.lua",
            "(2) Vox Populi//A.lua",
        ] {
            setup.change(Patch64FileRoot::Mods, path, false, None);
        }
        let outside = setup.place(InstallMode::Mods, DLL_SHA);
        assert!(outside.placed.is_empty(), "{:?}", outside.placed);
        assert_eq!(outside.left.len(), 3);
        assert_eq!(setup.read("MODS/Some Mod/A.lua"), "before");
    }
}
