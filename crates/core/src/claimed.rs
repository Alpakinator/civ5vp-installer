//! The exact set of folders and files the installer owns, and where they live in the game.

use std::path::{Path, PathBuf};

use crate::error::{GameFolderProblem, InstallError};

/// The resolved deployment targets. Detection resolves these; the Core is handed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFolders {
    /// `…/Documents/My Games/Sid Meier's Civilization 5/MODS`
    pub mods: PathBuf,
    /// `…/Sid Meier's Civilization V/Assets/DLC`
    pub dlc: PathBuf,
    /// `…/Documents/My Games/Sid Meier's Civilization 5/Text`
    pub text: PathBuf,
    /// `…/Sid Meier's Civilization V` - the Game Installation root.
    ///
    /// Held rather than derived from the DLC Folder's grandparent, because this is where the
    /// Replaced File is written (ADR-0006). A path that decides where a file belonging to the
    /// game gets overwritten must be one detection resolved, not one Sync inferred.
    pub game_root: PathBuf,
}

impl GameFolders {
    /// The Documents-side root - the `Sid Meier's Civilization 5` folder holding `MODS`,
    /// `Text`, `ModUserData`, `UserSettings.ini` and `cache`.
    ///
    /// Derived rather than stored, and deliberately only when the MODS and Text Folders agree
    /// on it. That agreement is checked before a Deployment runs, so by the time Sync asks for
    /// the `cache` folder the answer is a real location and not a guess - which matters,
    /// because clearing `cache` is the one write permitted outside a Claimed Folder.
    pub(crate) fn documents_root(&self) -> Option<&Path> {
        match (self.mods.parent(), self.text.parent()) {
            (Some(from_mods), Some(from_text)) if from_mods == from_text => Some(from_mods),
            _ => None,
        }
    }

    /// The game's `cache` folder, whose contents are cleared after every Deployment.
    ///
    /// `ModUserData` sits beside it and is never touched - that is the whole reason this
    /// returns one specific child rather than the Documents root itself.
    pub(crate) fn cache(&self) -> Option<PathBuf> {
        self.documents_root().map(|root| root.join("cache"))
    }

    /// The Documents-side `Maps` folder, which the game scans for map scripts at startup.
    ///
    /// Derived like [`Self::cache`]. Every caller runs after [`Self::check`], so the
    /// fallback beside the MODS Folder is the same place, spelled for an unchecked value.
    pub(crate) fn maps(&self) -> PathBuf {
        self.documents_root()
            .or_else(|| self.mods.parent())
            .unwrap_or(&self.mods)
            .join("Maps")
    }

    /// Refuse folders the installer cannot safely write to, before anything happens.
    ///
    /// Every destination path is derived from these roots, so they must be real absolute
    /// locations: a relative or empty root would aim Sync's deletes and copies at whatever the
    /// working directory happens to be. Both Deployment and Uninstall start here, because both
    /// delete things.
    pub(crate) fn check(&self) -> Result<(), InstallError> {
        for (which, path) in [
            ("MODS", &self.mods),
            ("DLC", &self.dlc),
            ("Text", &self.text),
            ("Game Installation", &self.game_root),
        ] {
            let problem = if path.as_os_str().is_empty() {
                Some(GameFolderProblem::NotChosen)
            } else if !path.is_absolute() {
                Some(GameFolderProblem::NotAbsolute)
            } else if !path.is_dir() {
                Some(GameFolderProblem::NotADirectory)
            } else {
                None
            };
            if let Some(problem) = problem {
                return Err(InstallError::UnusableGameFolder {
                    which,
                    path: path.clone(),
                    problem,
                });
            }
        }

        // Only once all three are real directories is it worth asking whether the Documents
        // side hangs together. Without this the `cache` folder Sync clears would be a guess.
        if self.documents_root().is_none() {
            return Err(InstallError::UnusableGameFolder {
                which: "Text",
                path: self.text.clone(),
                problem: GameFolderProblem::NotBesideTheOthers,
            });
        }

        Ok(())
    }
}

/// Which game folder a Claimed Folder is deployed into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeploymentTarget {
    ModsFolder,
    DlcFolder,
    /// The Documents-side `Maps` folder - see [`ClaimedFolder::ModpackMaps`].
    MapsFolder,
}

/// A folder the installer owns and may create, sync, or delete.
///
/// This is the whole list. Nothing outside the Claimed Folders is ever written, moved, or
/// deleted; that holds because every destination path is derived from
/// [`ClaimedFolder::path_in`] and never from a string the caller supplied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClaimedFolder {
    CommunityPatch,
    VoxPopuli,
    EuiCompatibilityFiles,
    FortyThreeCivsCommunityPatch,
    SquadsForVoxPopuli,
    /// The mods older Versions ship beside `(1)` and `(2)` that later ones folded into `(2)`
    /// or dropped. Claimed even by an install of a Version that does not have them, as the
    /// official installer deletes them on every install: a player coming from an old Version
    /// must not keep, say, the old City-State Diplomacy mod active beside a newer Vox Populi.
    ///
    /// `(6b)`, the 1.x Vox Populi's interface without EUI. With EUI, `(6a)` - the same mod as
    /// today's `(3a)`, so that is [`Self::EuiCompatibilityFiles`].
    NoEuiCompatibilityFiles,
    /// `(3)` City-State Diplomacy, its own mod in 1.x.
    CityStateDiplomacy,
    /// `(4)` Civ IV Diplomatic Features, its own mod in 1.x.
    CivIvDiplomaticFeatures,
    /// `(5)` More Luxuries, its own mod in 1.x.
    MoreLuxuries,
    /// Promotion Icons for VP, its own mod from 1.0 to 3.7.3.
    PromotionIcons,
    /// The Promotion Tree, its own mod from 1.0 to 4.6.2.
    PromotionTree,
    Vpui,
    UiBc1,
    /// The generated Modpack. Unlike every other Claimed Folder it is not filled
    /// from the Installation Source - the Core assembles it in the App Data Store and Sync
    /// deploys the result.
    Modpack,
    /// The map scripts the Modpack carries that the game would not list otherwise, in the
    /// Documents-side `Maps` folder. A Modpack is not registered DLC, so the game ignores
    /// its map directories, and no mod is activated to offer them as Modder Map Scripts -
    /// but it scans `Maps` (ADR-0008). Generated with the Modpack, never from the source.
    ModpackMaps,
}

impl ClaimedFolder {
    /// Every Claimed Folder, in a fixed order. Iterating this - rather than a `HashSet` - is
    /// what keeps Sync's file operations deterministic.
    pub const ALL: [Self; 15] = [
        Self::CommunityPatch,
        Self::VoxPopuli,
        Self::EuiCompatibilityFiles,
        Self::FortyThreeCivsCommunityPatch,
        Self::SquadsForVoxPopuli,
        Self::NoEuiCompatibilityFiles,
        Self::CityStateDiplomacy,
        Self::CivIvDiplomaticFeatures,
        Self::MoreLuxuries,
        Self::PromotionIcons,
        Self::PromotionTree,
        Self::Vpui,
        Self::UiBc1,
        Self::Modpack,
        Self::ModpackMaps,
    ];

    /// The mod ID this folder's `.modinfo` carries, for a Claimed Folder that is a mod. Stable
    /// across Versions: other mods name these in their `<Dependencies>`, and what the player's
    /// mods need has to be answerable before any source is in hand.
    pub(crate) fn mod_id(self) -> Option<&'static str> {
        match self {
            Self::CommunityPatch => Some("d1b6328c-ff44-4b0d-aad7-c657f83610cd"),
            Self::VoxPopuli => Some("8411a7a8-dad3-4622-a18e-fcc18324c799"),
            Self::EuiCompatibilityFiles => Some("24923240-e4fb-4bf6-8f0e-6e5b6cf4d3c2"),
            Self::FortyThreeCivsCommunityPatch => Some("6521c02b-1c78-4826-a5b0-faed86235e98"),
            Self::SquadsForVoxPopuli => Some("3645dbca-bdfb-4d86-bdc5-46cb5a426cc2"),
            _ => None,
        }
    }

    /// The mod IDs this folder's `.modinfo` lists under `<Blocks>`, as upstream ships it, for
    /// the same reason as [`Self::mod_id`]. The build does not go by this: it reads the modinfos
    /// staged, so a block newer than this list stops the build with the reason.
    pub(crate) fn blocks(self) -> &'static [&'static str] {
        match self {
            Self::CommunityPatch => &[
                "a4a8d2bb-cffd-4d8e-8893-d773f25b6fe1",
                "275db698-0c69-401e-89a8-7eab501b6bcf",
                "781d81cf-49e1-4acb-ae5f-b9e3713f98d3",
                "857405dd-7394-471e-8910-a875db36374f",
                "59c70c09-d8ec-4856-b012-33b43b4f98fc",
            ],
            Self::VoxPopuli => &[
                "eead0050-1e3f-4178-a91f-26cf1881ac39",
                "c7bf7064-d1b1-4708-9e93-7a1560868582",
                "be2d13ee-d18d-410e-8f04-7cd19cd99a98",
                "828b5b4b-7c62-4afb-a43f-034b596ef5e4",
                "0f1eab20-b84e-4277-a3cc-f772b952be54",
                "ba4d7977-e47e-4145-8577-bd562b0173a3",
                "f30c5651-8fce-44c8-abe6-4bc9bd582098",
                "10732c4a-9be6-4d41-8ca0-9ffea0dcb19c",
                "5e4c5a89-f4e0-44f1-9590-da744d7950d5",
                "675ba5ec-dc5a-400f-9864-8170568d04e5",
                "259c3593-34dd-4fdd-bd7d-8ed67cc0797c",
            ],
            Self::EuiCompatibilityFiles => &[
                "17498aae-f116-4961-83cf-2fc270dc56dc",
                "e5cc542a-1580-4ca1-b44f-c29c985cf990",
            ],
            Self::SquadsForVoxPopuli => &[
                "24923240-e4fb-4bf6-link-6e5b6cf4d3c2",
                "59c70c09-d8ec-4856-b012-33b43b4f98fc",
            ],
            _ => &[],
        }
    }

    /// Every name this folder has been known by in the game, the one it is deployed under
    /// first: the latest upstream used.
    ///
    /// Every name here is Claimed. That matters as much for removal as for deployment: a player
    /// who installs an old Release and then a new one must not be left with both folders, which
    /// is exactly the stale-install corruption Sync exists to prevent. The old names are the
    /// ones upstream's own installer deletes (`[InstallDelete]` in `VPSetupData.iss`).
    ///
    /// Where a Version keeps a folder in its repository is a different question, answered by
    /// [`crate::layout::SourceLayout`]: from `Release-2.0` on mostly one of these names, before
    /// that a ModBuddy project folder such as `Community Patch`.
    pub fn folder_names(self) -> &'static [&'static str] {
        match self {
            Self::CommunityPatch => &["(1) Community Patch"],
            Self::VoxPopuli => &[
                "(2) Vox Populi",
                "(2) Community Balance Overhaul",
                "(2) Community Balance Patch",
            ],
            // `(3a) EUI Compatibility Files` in the repository up to and including
            // `Release-5.1`; the official installer always deployed it under the VP name. In
            // 1.x it was `(6a)`, the same mod by ID.
            Self::EuiCompatibilityFiles => &[
                "(3a) VP - EUI Compatibility Files",
                "(3a) EUI Compatibility Files",
                "(6a) Vox Populi - Compatibility Files (EUI)",
                "(6a) Community Balance Overhaul - Compatibility Files (EUI)",
                "(6a) Community Balance Patch - Compatibility Files (EUI)",
            ],
            Self::FortyThreeCivsCommunityPatch => &[
                "(3b) 43 Civs Community Patch",
                "(6c) 43 Civs Community Patch",
                "(6c) 43 Civs CP",
            ],
            Self::SquadsForVoxPopuli => &["(4a) Squads for VP"],
            Self::NoEuiCompatibilityFiles => &[
                "(6b) Vox Populi - Compatibility Files (No-EUI)",
                "(6b) Community Balance Overhaul - Compatibility Files (No-EUI)",
                "(6b) Community Balance Patch - Compatibility Files (No-EUI)",
            ],
            Self::CityStateDiplomacy => &["(3) CSD for VP", "(3) CSD for CBP"],
            Self::CivIvDiplomaticFeatures => &["(4) Civ IV Diplomatic Features"],
            Self::MoreLuxuries => &["(5) More Luxuries"],
            Self::PromotionIcons => &["(4a) Promotion Icons for VP", "(7a) Promotion Icons for VP"],
            Self::PromotionTree => &[
                "(4a) UI - Promotion Tree for VP",
                "(4b) UI - Promotion Tree for VP",
                "(7b) UI - Promotion Tree for VP",
            ],
            Self::Vpui => &["VPUI"],
            Self::UiBc1 => &["UI_bc1"],
            // The name is the Community Patch DLL's own (`CvGame::CreateMPMP`), and the
            // in-game Modpack Maker writes the same folder - so a Deployment that removes
            // this also cleans up a modpack the player made by hand, which is exactly the
            // conflict removal exists to prevent.
            Self::Modpack => &["VP_MODPACK"],
            // Named after the pack it belongs to; it lives in a different folder.
            Self::ModpackMaps => &["VP_MODPACK"],
        }
    }

    /// The name this folder is deployed under: the current one, whatever the source called it.
    pub fn folder_name(self) -> &'static str {
        // `folder_names` is never empty - every arm above is a non-empty literal - so this
        // cannot fall through. The crate denies `unwrap`, hence the explicit arm.
        match self.folder_names() {
            [current, ..] => current,
            [] => "",
        }
    }

    /// How the player is told about this folder: its name, and where that is ambiguous,
    /// the folder it sits in too.
    pub fn label(self) -> String {
        match self {
            Self::ModpackMaps => format!("Maps/{}", self.folder_name()),
            _ => self.folder_name().to_owned(),
        }
    }

    pub fn target(self) -> DeploymentTarget {
        match self {
            Self::CommunityPatch
            | Self::VoxPopuli
            | Self::EuiCompatibilityFiles
            | Self::FortyThreeCivsCommunityPatch
            | Self::SquadsForVoxPopuli
            | Self::NoEuiCompatibilityFiles
            | Self::CityStateDiplomacy
            | Self::CivIvDiplomaticFeatures
            | Self::MoreLuxuries
            | Self::PromotionIcons
            | Self::PromotionTree => DeploymentTarget::ModsFolder,
            Self::Vpui | Self::UiBc1 | Self::Modpack => DeploymentTarget::DlcFolder,
            Self::ModpackMaps => DeploymentTarget::MapsFolder,
        }
    }

    /// Where this Claimed Folder lives in the user's game.
    pub fn path_in(self, folders: &GameFolders) -> PathBuf {
        self.root_in(folders).join(self.folder_name())
    }

    /// Every place in the game this folder could be, old names included. What Sync removes.
    pub(crate) fn every_path_in(self, folders: &GameFolders) -> Vec<PathBuf> {
        let root = self.root_in(folders);
        self.folder_names().iter().map(|n| root.join(n)).collect()
    }

    fn root_in(self, folders: &GameFolders) -> PathBuf {
        match self.target() {
            DeploymentTarget::ModsFolder => folders.mods.clone(),
            DeploymentTarget::DlcFolder => folders.dlc.clone(),
            DeploymentTarget::MapsFolder => folders.maps(),
        }
    }
}

/// A single file the installer owns, deployed beside content it does not own.
///
/// The Claimed *Folders* are replaced wholesale, which is what makes Sync exact. That is not
/// available in the Text Folder: it belongs to the game and holds the player's other text
/// files, so the installer has to name the one file in it that is its own. The path is
/// still derived here and never from anything a caller supplied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClaimedFile {
    /// The loading-screen tips, deployed by every Vox Populi configuration.
    VpuiTips,
    /// The text the Modpack's map scripts look up while the game scans them, generated with
    /// the Modpack. The scan runs before the pack's own text is loaded, so without this a
    /// script that builds its name from a key shows the raw key (ADR-0008).
    ModpackMapScriptText,
}

impl ClaimedFile {
    /// Every Claimed File, in a fixed order.
    pub const ALL: [Self; 2] = [Self::VpuiTips, Self::ModpackMapScriptText];

    /// The file's name in the game folder.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::VpuiTips => "VPUI_tips_en_us.xml",
            Self::ModpackMapScriptText => "VP_MODPACK_MapScripts.xml",
        }
    }

    /// Where it lives in the user's game.
    pub fn path_in(self, folders: &GameFolders) -> PathBuf {
        folders.text.join(self.file_name())
    }
}

#[cfg(test)]
#[allow(clippy::unreachable)]
mod tests {
    use super::*;

    /// Three real directories and one caller-supplied Game Installation root, so a test can
    /// vary the fourth without the first three failing the check ahead of it.
    fn folders_with_game_root(root: &Path, game_root: PathBuf) -> Option<GameFolders> {
        for name in ["MODS", "DLC", "Text"] {
            std::fs::create_dir_all(root.join(name)).ok()?;
        }
        Some(GameFolders {
            mods: root.join("MODS"),
            dlc: root.join("DLC"),
            text: root.join("Text"),
            game_root,
        })
    }

    /// The Game Installation root decides where the Replaced File is written, so it is held
    /// to exactly the standard the other three are - an unset one must stop a Deployment
    /// before it starts, not surface as a write to a relative path.
    #[test]
    fn an_unset_game_root_is_refused() {
        let Ok(dir) = tempfile::tempdir() else {
            unreachable!("a temp dir")
        };
        let Some(folders) = folders_with_game_root(dir.path(), PathBuf::new()) else {
            unreachable!("the fixture directories")
        };

        let Err(InstallError::UnusableGameFolder { which, problem, .. }) = folders.check() else {
            unreachable!("an unset Game Installation root must be refused")
        };
        assert_eq!(which, "Game Installation");
        assert_eq!(problem, GameFolderProblem::NotChosen);
    }

    /// A relative root would aim the Replaced File's write at whatever the working directory
    /// happens to be.
    #[test]
    fn a_relative_game_root_is_refused() {
        let Ok(dir) = tempfile::tempdir() else {
            unreachable!("a temp dir")
        };
        let Some(folders) = folders_with_game_root(dir.path(), PathBuf::from("game")) else {
            unreachable!("the fixture directories")
        };

        let Err(InstallError::UnusableGameFolder { which, problem, .. }) = folders.check() else {
            unreachable!("a relative Game Installation root must be refused")
        };
        assert_eq!(which, "Game Installation");
        assert_eq!(problem, GameFolderProblem::NotAbsolute);
    }

    /// The ordinary case still passes, so the new check cannot be satisfied by refusing
    /// everything.
    #[test]
    fn a_real_game_root_is_accepted() {
        let Ok(dir) = tempfile::tempdir() else {
            unreachable!("a temp dir")
        };
        let Some(folders) = folders_with_game_root(dir.path(), dir.path().to_path_buf()) else {
            unreachable!("the fixture directories")
        };

        assert!(folders.check().is_ok());
    }
}
