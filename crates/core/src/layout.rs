//! Where a Version keeps each Claimed Folder in its repository.
//!
//! Upstream has packaged its Release three ways, and every Version the installer offers is
//! one of them. Which one is a fact about the source in hand, settled by looking - an Arbitrary
//! Ref or a Local Repo has no version number to go by. Each layout's reference is that era's
//! own InnoSetup script, committed beside the mods (`CPPSetupData.iss`, later
//! `VPSetupData.iss`): what it copies where is what this module and the Plan reproduce.

use std::path::Path;

use crate::claimed::{ClaimedFile, ClaimedFolder};
use crate::error::InstallError;

/// EUI's three packages, as upstream committed them (blobs `07d65cd9`, `998eadc0`, `37bcb752`,
/// unchanged from 1.1.1 to today). They name `UI_bc1`'s folders to the game; without them it
/// loads none of EUI's art.
const EUI_PACKAGES: [(&str, &[u8]); 3] = [
    (
        "EUI_0.Civ5Pkg",
        include_bytes!("../../../assets/eui-packages/EUI_0.Civ5Pkg"),
    ),
    (
        "EUI_1.Civ5Pkg",
        include_bytes!("../../../assets/eui-packages/EUI_1.Civ5Pkg"),
    ),
    (
        "EUI_2.Civ5Pkg",
        include_bytes!("../../../assets/eui-packages/EUI_2.Civ5Pkg"),
    ),
];

/// Give a deployed `UI_bc1` EUI's packages when its source carried none, and say whether it
/// needed them.
///
/// 1.0 to 1.1 never committed them: their installer copied `UI_bc1` from a developer's own
/// folder, which had them, and upstream added them as "missing UI_bc1 files" in October 2021
/// (`fb3c75ba3`). A `UI_bc1` with any package of its own is left exactly as it came (ADR-0016).
pub(crate) fn add_missing_eui_packages(ui_bc1: &Path) -> Result<bool, InstallError> {
    let has_own = crate::tree::sorted_entries(ui_bc1)?.iter().any(|entry| {
        entry.is_file()
            && entry
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("civ5pkg"))
    });
    if has_own {
        return Ok(false);
    }
    for (name, bytes) in EUI_PACKAGES {
        crate::tree::write_file(&ui_bc1.join(name), bytes)?;
    }
    Ok(true)
}

/// How a Version lays out its mods.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SourceLayout {
    /// `Release-4.9` onwards: every Claimed Folder at the repository root under its deployed
    /// name (or an older spelling of it), the DLC folders `VPUI` and `UI_bc1` included.
    #[default]
    Current,
    /// `Release-2.0` to `4.8.1`: the mod folders at the root as now, the DLC folders and the
    /// tips under `Vox Populi Installer Files/`. What a Vox Populi install brings beside `(1)`
    /// and `(2)` changed from Release to Release (VPUI from 2.5, the tips from 3.2, Squads from
    /// 4.7, the Promotion Icons and Tree until they were folded into `(2)`), and each Release's
    /// installer deployed exactly the ones it had. So does this one.
    InstallerFiles,
    /// `Release-1.0` to `1.4.6`: the mods are ModBuddy projects in folders named after the
    /// project (`Community Patch`, `Community Balance Overhaul`), and Vox Populi - then the
    /// Community Balance Overhaul - comes as eight mods: City-State Diplomacy, Civ IV
    /// Diplomatic Features, More Luxuries, the Promotion Icons and Tree, and an interface mod
    /// for each of EUI (`(6a)`) and no EUI (`(6b)`) that carries all the Lua. Up to 1.1.4 the
    /// projects have no `.modinfo` committed at all: the release build ran ModBuddy outside the
    /// repository. This installer writes the one ModBuddy would have (ADR-0016).
    ModBuddyProjects,
}

/// The folder 2.0 to 4.8.1 keep their installer's own inputs in.
const INSTALLER_FILES: &str = "Vox Populi Installer Files";

impl SourceLayout {
    /// The layout of the source at `root`.
    ///
    /// A source that fits none of them reads as [`Self::Current`], so the missing folder is
    /// reported under the name a player of a current Version would look for.
    pub(crate) fn of(root: &Path) -> Self {
        if root.join("(1) Community Patch").is_dir() {
            // From 4.9 the DLC folders moved to the root; a leftover installer-files folder in
            // a Local Repo must not send a current Version looking for them in it.
            if !root.join("UI_bc1").is_dir() && root.join(INSTALLER_FILES).join("UI_bc1").is_dir() {
                Self::InstallerFiles
            } else {
                Self::Current
            }
        } else if root.join("Community Patch").is_dir() {
            Self::ModBuddyProjects
        } else {
            Self::Current
        }
    }

    /// Where `claimed` is in a source of this layout, relative to its root, in order of
    /// preference. Several, because upstream renamed folders within a layout too; the first one
    /// there is the one deployed.
    pub(crate) fn sources_of(self, claimed: ClaimedFolder) -> &'static [&'static str] {
        match (self, claimed) {
            (Self::InstallerFiles, ClaimedFolder::UiBc1) => &["Vox Populi Installer Files/UI_bc1"],
            (Self::InstallerFiles, ClaimedFolder::Vpui) => &["Vox Populi Installer Files/VPUI"],
            (Self::ModBuddyProjects, ClaimedFolder::CommunityPatch) => &["Community Patch"],
            // Renamed from Patch to Overhaul at 1.2; the mod ID is today's `(2)`'s.
            (Self::ModBuddyProjects, ClaimedFolder::VoxPopuli) => {
                &["Community Balance Overhaul", "Community Balance Patch"]
            }
            // Up to 1.1.4 the project sits one folder down, beside the solution file. The
            // nested one first: in those Versions the outer folder exists too.
            (Self::ModBuddyProjects, ClaimedFolder::EuiCompatibilityFiles) => &[
                "EUI Compatibility Files/EUI Compatibility Files",
                "EUI Compatibility Files",
            ],
            (Self::ModBuddyProjects, ClaimedFolder::NoEuiCompatibilityFiles) => &[
                "NoEUI Compatibility Files/Mod Template1",
                "NoEUI Compatibility Files",
            ],
            (Self::ModBuddyProjects, ClaimedFolder::UiBc1) => &[
                "Vox Populi Installer Files/UI_bc1",
                "Community Patch Project Installer Files/UI_bc1",
            ],
            // Everything else sits at the root under one of its names - CSD, C4DF, More
            // Luxuries and the Promotion mods in 1.x too, already built and committed.
            _ => claimed.folder_names(),
        }
    }

    /// Where `file` is in a source of this layout, if this layout has it at all. `None` too
    /// for a file the installer generates.
    ///
    /// Note the space in `VPUI Text`, and that it is a different folder from the `VPUI` that
    /// is deployed as DLC.
    pub(crate) fn source_of_file(self, file: ClaimedFile) -> Option<&'static str> {
        match (self, file) {
            (Self::Current, ClaimedFile::VpuiTips) => Some("VPUI Text/VPUI_tips_en_us.xml"),
            (Self::InstallerFiles, ClaimedFile::VpuiTips) => {
                Some("Vox Populi Installer Files/VPUI Text/VPUI_tips_en_us.xml")
            }
            (Self::ModBuddyProjects, ClaimedFile::VpuiTips)
            | (_, ClaimedFile::ModpackMapScriptText) => None,
        }
    }

    /// Whether a Version of this layout may lack `file` and still be installed - deploying
    /// without it, as its own installer did.
    pub(crate) fn file_is_optional(self, file: ClaimedFile) -> bool {
        match file {
            ClaimedFile::VpuiTips => self == Self::InstallerFiles,
            ClaimedFile::ModpackMapScriptText => true,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tree(dirs: &[&str]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for dir in dirs {
            std::fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        root
    }

    #[test]
    fn each_era_is_told_by_its_folders() {
        let current = tree(&["(1) Community Patch", "UI_bc1", "VPUI"]);
        assert_eq!(SourceLayout::of(current.path()), SourceLayout::Current);

        let installer_files = tree(&["(1) Community Patch", "Vox Populi Installer Files/UI_bc1"]);
        assert_eq!(
            SourceLayout::of(installer_files.path()),
            SourceLayout::InstallerFiles
        );

        let modbuddy = tree(&["Community Patch", "Community Balance Patch"]);
        assert_eq!(
            SourceLayout::of(modbuddy.path()),
            SourceLayout::ModBuddyProjects
        );
    }

    #[test]
    fn a_leftover_installer_files_folder_does_not_make_a_current_version_old() {
        let root = tree(&[
            "(1) Community Patch",
            "UI_bc1",
            "Vox Populi Installer Files/UI_bc1",
        ]);
        assert_eq!(SourceLayout::of(root.path()), SourceLayout::Current);
    }

    #[test]
    fn something_that_is_no_version_reads_as_current() {
        let root = tree(&["unrelated"]);
        assert_eq!(SourceLayout::of(root.path()), SourceLayout::Current);
    }
}
