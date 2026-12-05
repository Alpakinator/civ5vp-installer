//! Turning an Install Configuration into the list of folder operations it implies.

use std::path::PathBuf;

use crate::claimed::{ClaimedFile, ClaimedFolder, DeploymentTarget, GameFolders};
use crate::configuration::{Eui, Flavor, FortyThreeCivs, InstallConfiguration, InstallMode};
use crate::error::InstallError;
use crate::layout::SourceLayout;

/// The top-level `LUA` folder of `(1)` and `(2)`.
///
/// EUI ships its own Lua in `(3a)`, so when EUI is on these have to go - otherwise the game
/// loads both and the interface breaks. The official installer expresses this by excluding
/// `\LUA` from the bulk copy and adding it back only for the non-EUI configurations; the
/// leading backslash anchors it to the top level, so a nested `LUA` folder deeper in the tree
/// is untouched. `SourceSelection::Without` has the same top-level-only meaning.
const LUA: &[&str] = &["LUA"];

/// What `(3b) 43 Civs Community Patch` ships when 43 Civs is on: its modinfo and one Lua file
/// out of a folder that also holds a DLL. The DLL is deliberately left behind - the 43-civ
/// build is deployed into `(1)`, which is where the modinfo's `OnGetDLLPath` hook looks.
const FORTY_THREE_CIVS_FILES: &[&str] = &["*.modinfo", "AdvancedSetup.lua"];

/// Which part of a source folder a Deployment takes.
///
/// Two configurations deploy the same folder differently rather than deploying a different
/// folder, and this is that difference. Keeping it in the Plan means Sync stays a dumb
/// executor: every decision about what belongs in a Claimed Folder is made before a single
/// file moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SourceSelection {
    /// The whole folder, minus the standard exclusions.
    Everything,
    /// The whole folder minus these top-level entries. EUI replaces the Lua in `(1)` and `(2)`
    /// with its own, so the originals have to go or the game loads both.
    Without(&'static [&'static str]),
    /// Only these top-level entries. `(3b)` ships as two files out of a much larger folder
    /// when 43 Civs is on.
    ///
    /// An entry beginning `*.` matches every top-level file with that extension. That exists
    /// for one reason: `(3b)`'s modinfo carries its mod version in its file name, so the
    /// official installer's hardcoded `(v 1)` breaks the moment upstream bumps it. Matching
    /// by extension survives that.
    Only(&'static [&'static str]),
}

impl SourceSelection {
    /// Is this top-level entry of the source folder part of the Deployment?
    pub(crate) fn admits(&self, name: &str) -> bool {
        match self {
            Self::Everything => true,
            Self::Without(excluded) => !excluded.iter().any(|e| name.eq_ignore_ascii_case(e)),
            Self::Only(wanted) => wanted.iter().any(|entry| match entry.strip_prefix("*.") {
                Some(extension) => name
                    .rsplit_once('.')
                    .is_some_and(|(_, found)| found.eq_ignore_ascii_case(extension)),
                None => name.eq_ignore_ascii_case(entry),
            }),
        }
    }
}

/// One Claimed Folder, the folder in the Installation Source it is filled from, and how much
/// of that folder is taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderDeployment {
    pub(crate) claimed: ClaimedFolder,
    pub(crate) selection: SourceSelection,
    /// Where to look in the Installation Source, relative to its root, in order of preference
    /// ([`SourceLayout::sources_of`]).
    pub(crate) sources: &'static [&'static str],
    /// Whether the Version must have it. Only a layout whose Releases differed in what they
    /// shipped has folders that are not (see [`SourceLayout::InstallerFiles`]).
    pub(crate) required: bool,
}

/// A Deployment matched to the folder in this Installation Source that fills it.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedFolder {
    pub(crate) deployment: FolderDeployment,
    pub(crate) from: PathBuf,
}

/// What a Plan deploys from one Installation Source in hand: its folders and its files, each
/// with where in the source it comes from. A Plan is made before anything is fetched, and
/// which folders a Version has - and under which names - is a fact about that Version.
#[derive(Debug, Clone, Default)]
pub(crate) struct Resolved {
    pub(crate) folders: Vec<ResolvedFolder>,
    pub(crate) files: Vec<(ClaimedFile, PathBuf)>,
}

/// What a Deployment is going to do. Produced by [`crate::Core::plan`], executed by
/// [`crate::Core::execute`].
#[derive(Debug, Clone)]
pub struct Plan {
    pub(crate) configuration: InstallConfiguration,
    pub(crate) folders: GameFolders,
    pub(crate) files: Vec<ClaimedFile>,
}

impl Plan {
    pub(crate) fn build(
        configuration: &InstallConfiguration,
        folders: &GameFolders,
    ) -> Result<Self, InstallError> {
        folders.check()?;

        // These are folder names, never paths. Settings and callers of the headless Core
        // can bypass the picker; a traversal would escape staging, and duplicates would
        // run a mod's SQL twice. Apply Windows name rules on Linux too.
        if configuration.install_mode == InstallMode::Modpack {
            for (index, name) in configuration.extra_mods.iter().enumerate() {
                if name.is_empty()
                    || name.ends_with(['.', ' '])
                    || name
                        .chars()
                        .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
                {
                    return Err(InstallError::UnsupportedConfiguration {
                        message: format!(
                            "The extra mod \"{name}\" must be a folder directly inside MODS. Select it again from the mod list."
                        ),
                        detail: format!("extra mod is not a portable folder name: {name:?}"),
                    });
                }
                if configuration.extra_mods[..index]
                    .iter()
                    .any(|other| other.eq_ignore_ascii_case(name))
                {
                    return Err(InstallError::UnsupportedConfiguration {
                        message: format!(
                            "The extra mod \"{name}\" is selected more than once. Select each mod only once."
                        ),
                        detail: format!("duplicate extra mod folder: {name:?}"),
                    });
                }
            }
        }

        // A Debug DLL is a mod developer's tool. Outside Dev mode there is no way to choose
        // it, and a remembered or hand-edited configuration that says otherwise is refused
        // here rather than quietly built.
        if configuration.build_configuration == crate::BuildConfiguration::Debug
            && !matches!(
                configuration.source,
                crate::InstallationSource::LocalRepo { .. }
            )
        {
            return Err(InstallError::UnsupportedConfiguration {
                message: "Debug builds are only available in Dev mode, building from your \
                          own checkout. Pick Release, or point the installer at a local \
                          Vox Populi repository folder."
                    .to_owned(),
                detail: "build_configuration = Debug with a non-LocalRepo source".to_owned(),
            });
        }

        // Without the Community Patch, the player's own mods are the whole Deployment - so
        // there must be a Modpack to bake them into, and at least one of them to bake.
        if !configuration
            .flavor
            .is_legal_with(configuration.install_mode)
        {
            return Err(InstallError::UnsupportedConfiguration {
                message: "Without Community Patch or Vox Populi there is nothing to install as \
                          mods - your own mods are in the MODS folder already. Pick \"Install \
                          as a modpack\" to bake them into one, or pick Community Patch or Vox \
                          Populi."
                    .to_owned(),
                detail: format!(
                    "flavor {:?} with install mode {:?}",
                    configuration.flavor, configuration.install_mode
                ),
            });
        }
        if !configuration.flavor.includes_community_patch() && configuration.extra_mods.is_empty() {
            return Err(InstallError::UnsupportedConfiguration {
                message: "A modpack of only your own mods needs at least one of them. Tick the \
                          mods to bake in, or pick Community Patch or Vox Populi."
                    .to_owned(),
                detail: "own-mods-only modpack with no extra mods".to_owned(),
            });
        }

        Ok(Self {
            files: files_for(configuration),
            configuration: configuration.clone(),
            folders: folders.clone(),
        })
    }

    /// The Claimed Files that this Deployment does not install and that will be removed if
    /// they are present: those of another configuration, and those the Version does not have.
    pub(crate) fn removed_files(&self, resolved: &Resolved) -> Vec<ClaimedFile> {
        ClaimedFile::ALL
            .into_iter()
            .filter(|file| {
                !resolved.files.iter().any(|(deployed, _)| deployed == file)
                    && !self.generated_files().contains(file)
            })
            .collect()
    }

    /// The Claimed Files this Deployment generates rather than copies from the source. Sync
    /// replaces them itself, and leaves them out when there is nothing to put in them.
    pub(crate) fn generated_files(&self) -> Vec<ClaimedFile> {
        if self.modpack() {
            vec![ClaimedFile::ModpackMapScriptText]
        } else {
            Vec::new()
        }
    }

    /// Is this a Modpack Deployment?
    pub(crate) fn modpack(&self) -> bool {
        self.configuration.install_mode == InstallMode::Modpack
    }

    /// Does this Deployment replace the game's Lua engine?
    ///
    /// Independent of Install Mode: the engine is a file of the game, not of any mod, so a
    /// Modpack Deployment replaces it exactly as a Mods Deployment does.
    pub(crate) fn luajit(&self) -> bool {
        self.configuration.luajit == crate::LuaJitEngine::LuaJit
    }

    /// Does this deployment go straight into the game, rather than into the Modpack stage?
    ///
    /// In Mods mode, every deployment does. In Modpack mode the MODS-target folders are
    /// staged inside the Modpack instead, while the DLC-target folders (VPUI, EUI's
    /// `UI_bc1`) are still real DLC and deploy as usual.
    pub(crate) fn deploys_directly(&self, deployment: &FolderDeployment) -> bool {
        !self.modpack() || deployment.claimed.target() == DeploymentTarget::DlcFolder
    }

    /// The Claimed Folders this Deployment will create or refresh in the game, in a fixed
    /// order. In Modpack mode that includes the Modpack itself and not the folders staged
    /// inside it.
    pub(crate) fn deployed_folders(&self, resolved: &Resolved) -> Vec<ClaimedFolder> {
        let mut folders: Vec<_> = resolved
            .folders
            .iter()
            .map(|folder| &folder.deployment)
            .filter(|d| self.deploys_directly(d))
            .map(|d| d.claimed)
            .collect();
        if self.modpack() {
            folders.push(ClaimedFolder::Modpack);
            folders.push(ClaimedFolder::ModpackMaps);
        }
        folders.sort_unstable();
        folders
    }

    /// The Claimed Folders that do not belong to this configuration and will be removed if
    /// they are present. This is the Sync half that keeps a switched configuration clean.
    ///
    /// Two asymmetric rules, both deliberate:
    /// - A Mods-mode Deployment removes the Modpack. A baked-in Modpack loads at every
    ///   startup, so activating the same mods on top of it corrupts the game.
    /// - A Modpack-mode Deployment does *not* remove the MODS folders. Inactive mods in the
    ///   Mods menu conflict with nothing, and deleting them would destroy a working install
    ///   the player may want to keep.
    pub(crate) fn removed_folders(&self, resolved: &Resolved) -> Vec<ClaimedFolder> {
        let deployed = self.deployed_folders(resolved);
        ClaimedFolder::ALL
            .into_iter()
            .filter(|folder| !deployed.contains(folder))
            .filter(|folder| !(self.modpack() && folder.target() == DeploymentTarget::ModsFolder))
            .collect()
    }
}

/// The deployment matrix.
///
/// This function is the whole of "what does this configuration install", and it is the only place
/// that knows. Its reference is the official InnoSetup script, `VPSetupData.iss` in
/// `VoxPopuliTeam/Vox-Populi` (`LoneGazebo/Community-Patch-DLL` until 2026) - the spec names that
/// script as the behavioural authority for file placement. That script models six mutually
/// exclusive components; the same six fall out of the two axes below, which is the cross-check that
/// this table is complete:
///
/// | Flavor          | EUI | 43 Civs | InnoSetup component |
/// | --------------- | --- | ------- | ------------------- |
/// | Community Patch | -   | off     | `Core`              |
/// | Community Patch | -   | on      | `Civ43CPOnly`       |
/// | Vox Populi      | off | off     | `FullNoEUI`         |
/// | Vox Populi      | on  | off     | `FullEUI`           |
/// | Vox Populi      | off | on      | `Civ43NoEUI`        |
/// | Vox Populi      | on  | on      | `Civ43EUI`          |
///
/// There is no seventh row: EUI with Community Patch only is the one illegal combination, and
/// [`Flavor`] makes it unrepresentable rather than rejecting it here.
///
/// [`Flavor::OwnModsOnly`] is outside the table - the official installer has no such
/// component - because it deploys nothing from the Installation Source at all: its Modpack
/// is the player's own mods alone. 43 Civs has nothing to apply to without `(1)`, whose DLL
/// it changes, so it is ignored there.
///
/// The rows are the same for every Version; what fills them is the `layout`'s, after that
/// era's own script ([`SourceLayout`]). Before 2.0 a Vox Populi install is eight mods, and
/// with or without EUI the interface Lua is `(6a)`'s or `(6b)`'s alone, so `(1)` and `(2)`
/// always lose theirs. 43 Civs is not offered for those Versions at all
/// ([`refused_for`]).
pub(crate) fn deployments_for(
    configuration: &InstallConfiguration,
    layout: SourceLayout,
) -> Vec<FolderDeployment> {
    let eui = match configuration.flavor {
        Flavor::VoxPopuli { eui } => eui,
        Flavor::CommunityPatch => Eui::Disabled,
        Flavor::OwnModsOnly => return Vec::new(),
    };
    let vox_populi = matches!(configuration.flavor, Flavor::VoxPopuli { .. });
    // With EUI on, `(3a)` supplies the Lua for `(1)` and `(2)`, so theirs is left behind - and
    // before 2.0 the interface mods supply it either way.
    let base_selection = match (eui, layout) {
        (Eui::Enabled, _) => SourceSelection::Without(LUA),
        (Eui::Disabled, SourceLayout::ModBuddyProjects) if vox_populi => {
            SourceSelection::Without(LUA)
        }
        (Eui::Disabled, _) => SourceSelection::Everything,
    };
    let deploy = |claimed: ClaimedFolder, selection: SourceSelection| FolderDeployment {
        claimed,
        selection,
        sources: layout.sources_of(claimed),
        required: true,
    };
    // What only some Releases of the layout have: deployed when this one does.
    let deploy_if_there = |claimed: ClaimedFolder| FolderDeployment {
        required: false,
        ..deploy(claimed, SourceSelection::Everything)
    };

    // Every Flavor left includes the Community Patch - Vox Populi implies it.
    let mut deployments = vec![deploy(
        ClaimedFolder::CommunityPatch,
        base_selection.clone(),
    )];

    if vox_populi {
        deployments.push(deploy(ClaimedFolder::VoxPopuli, base_selection));
        // What comes with Vox Populi and is never a user-facing choice.
        match layout {
            SourceLayout::Current => {
                deployments.push(deploy(
                    ClaimedFolder::SquadsForVoxPopuli,
                    SourceSelection::Everything,
                ));
                deployments.push(deploy(ClaimedFolder::Vpui, SourceSelection::Everything));
            }
            SourceLayout::InstallerFiles => {
                for claimed in [
                    ClaimedFolder::SquadsForVoxPopuli,
                    ClaimedFolder::PromotionIcons,
                    ClaimedFolder::PromotionTree,
                    ClaimedFolder::Vpui,
                ] {
                    deployments.push(deploy_if_there(claimed));
                }
            }
            SourceLayout::ModBuddyProjects => {
                for claimed in [
                    ClaimedFolder::CityStateDiplomacy,
                    ClaimedFolder::CivIvDiplomaticFeatures,
                    ClaimedFolder::MoreLuxuries,
                    ClaimedFolder::PromotionIcons,
                    ClaimedFolder::PromotionTree,
                ] {
                    deployments.push(deploy(claimed, SourceSelection::Everything));
                }
                if eui == Eui::Disabled {
                    deployments.push(deploy(
                        ClaimedFolder::NoEuiCompatibilityFiles,
                        SourceSelection::Everything,
                    ));
                }
            }
        }
    }

    if eui == Eui::Enabled {
        deployments.push(deploy(
            ClaimedFolder::EuiCompatibilityFiles,
            SourceSelection::Everything,
        ));
        deployments.push(deploy(ClaimedFolder::UiBc1, SourceSelection::Everything));
    }

    if configuration.forty_three_civs == FortyThreeCivs::Enabled
        && layout != SourceLayout::ModBuddyProjects
    {
        deployments.push(deploy(
            ClaimedFolder::FortyThreeCivsCommunityPatch,
            SourceSelection::Only(FORTY_THREE_CIVS_FILES),
        ));
    }

    deployments
}

/// Why `configuration` cannot be installed from a Version of `layout`, if it cannot.
///
/// 43 Civs before 2.0 was a mod with a folder per interface and its own map script for the
/// Community Patch alone, put together by hand at release time; nothing here reproduces that.
pub(crate) fn refused_for(
    configuration: &InstallConfiguration,
    layout: SourceLayout,
) -> Option<InstallError> {
    let refused = layout == SourceLayout::ModBuddyProjects
        && configuration.forty_three_civs == FortyThreeCivs::Enabled
        && configuration.flavor.includes_community_patch();
    refused.then(|| InstallError::UnsupportedConfiguration {
        message: "43 Civs is not available for versions before 2.0, which packaged it \
                  differently. Turn 43 Civs off, or pick version 2.0 or later."
            .to_owned(),
        detail: "43 Civs with a ModBuddy-projects (1.x) source".to_owned(),
    })
}

/// The Claimed Files this configuration installs.
///
/// One entry today: every Vox Populi configuration deploys the loading-screen tips into the
/// Text Folder, and no other configuration does.
fn files_for(configuration: &InstallConfiguration) -> Vec<ClaimedFile> {
    match configuration.flavor {
        Flavor::VoxPopuli { .. } => vec![ClaimedFile::VpuiTips],
        Flavor::CommunityPatch | Flavor::OwnModsOnly => Vec::new(),
    }
}
