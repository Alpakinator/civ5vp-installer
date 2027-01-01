//! What a release of the patch says about itself in `vp64-package.json` (ADR-0050): which
//! files go where, which files of Vox Populi it changes, its options, the game builds it
//! knows and the keys its switch sets. The file is data: it names no program and no address,
//! and everything it asks for is one of the steps this installer has.
//!
//! The Core has no JSON parser; the source provider reads the file into [`Patch64Package`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{
    KnownExeBuild, Patch64GraphicsCaps, Patch64OptionGroup, Patch64Preset, Patch64SwitchKeys, layer,
};
use crate::{Core, GameFolders};

/// The copy of the file in the pack, beside the patch's own manifest: what is installed says
/// how it is taken out again, without the network.
pub(crate) const LAID_PACKAGE_FILE: &str = "VP64/vp64-package.json";

/// How the name of the patch's server ends.
const SERVER: &str = "server.exe";

/// What of the build of a release's x64 DLL can differ from one release to the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64DllBuild {
    /// The compiler's version, `19.1.7`.
    pub llvm: String,
    /// Header and defines: the defines go on where the source has the header.
    pub marker_defines: Vec<(String, Vec<String>)>,
}

/// A release's `vp64-package.json`, read and checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch64Package {
    /// The patch's version, and the Vox Populi Release it is for (`Release-5.5`).
    pub label: String,
    pub vp_release: String,
    /// The file as published: laid into the pack.
    pub text: String,
    /// One zip per variant of the Vox Populi DLL.
    pub zips: Vec<Patch64PackageZip>,
    pub options: Vec<Patch64OptionGroup>,
    /// Its presets, in the order they are shown.
    pub presets: Vec<Patch64Preset>,
    /// How its x64 DLL was compiled, where it says so: for "Compile the DLL myself".
    pub dll_build: Option<Patch64DllBuild>,
    /// It says so in a way this installer cannot read: a DLL compiled here would be another one
    /// than the release's, so none is.
    pub dll_build_unread: bool,
    /// What the 64-bit choice says of it, in the patch's own words; `None` for the page's.
    pub about: Option<String>,
    /// Where its problems are reported, a page on GitHub; `None` for the one known here.
    pub issues_page: Option<String>,
    /// The comment lines a new `VP64Options.ini` begins with, under the one that names its
    /// writer. Empty: the usual ones.
    pub options_file_head: Vec<String>,
    /// The graphics settings it holds down while it is in.
    pub graphics_caps: Patch64GraphicsCaps,
    /// Whether the patch takes a changed option while the game runs.
    pub options_live: bool,
    /// The game builds the release runs on.
    pub exe_builds: Vec<KnownExeBuild>,
    /// The oldest Visual C++ runtime its 64-bit files run on.
    pub runtime_minimum: Option<String>,
    /// The keys of `config.ini` its switch sets.
    pub switch: Patch64SwitchKeys,
    /// The files of Vox Populi it changes, in the order they are placed.
    pub file_changes: Vec<Patch64FileChange>,
    /// The SHA-256 of the Vox Populi DLLs those changes are for: with another, none is made.
    pub file_changes_dlls: Vec<String>,
}

/// The zip of one variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64PackageZip {
    /// For the 43-civ DLL, or the standard one.
    pub forty_three_civs: bool,
    pub asset_name: String,
    pub asset_url: String,
    pub size: u64,
    /// SHA-256, lowercase hex.
    pub sha256: String,
    /// The SHA-256 of every Vox Populi DLL it is made for.
    pub accepted_dlls: Vec<String>,
    /// Its files for the DLL's folder: the path there, with forward slashes, and the SHA-256.
    pub files: Vec<(String, String)>,
}

/// Where a file of Vox Populi the patch changes lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Patch64FileRoot {
    /// The folder holding `(1) Community Patch`: MODS, or the Modpack's `Mods`.
    Mods,
    /// The DLC Folder.
    Dlc,
    /// The Text Folder.
    Text,
}

/// One file of Vox Populi the patch replaces, or adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64FileChange {
    pub root: Patch64FileRoot,
    /// Under `root`, with forward slashes.
    pub path: String,
    /// The SHA-256 of Vox Populi's own file, the only one replaced. `None`: Vox Populi has no
    /// such file, and it is added where there is none.
    pub before: Option<String>,
    /// The SHA-256 of the changed file.
    pub after: String,
    /// The name of the copy the Modpack holds in its `UI` folder: changed with it, or neither.
    pub modpack_ui_copy: Option<String>,
    /// The changed file, under [`super::Patch64Payload::changes_root`].
    pub from: String,
    /// The Vox Populi pull requests it is from, by number; empty for the patch's own change.
    pub pull_requests: Vec<String>,
}

impl Patch64FileChange {
    /// The file as the patch's own installer names it in its notes.
    pub(crate) fn name(&self) -> String {
        self.from.replace('/', "\\")
    }
}

impl Patch64Package {
    /// The zip for a 43-civ install, or a standard one.
    pub fn zip(&self, forty_three_civs: bool) -> Option<&Patch64PackageZip> {
        self.zips
            .iter()
            .find(|zip| zip.forty_three_civs == forty_three_civs)
    }
}

impl Core {
    /// What the release of the patch in `home` said about itself, from the copy in its pack.
    /// `None` for a release from before `vp64-package.json`, and where the notice beside it names
    /// another: the patch's own installer can put a release over this one's, and leave the copy.
    pub(crate) fn laid_patch64_package(&self, home: &Path) -> Option<Arc<Patch64Package>> {
        let text = std::fs::read_to_string(home.join(LAID_PACKAGE_FILE)).ok()?;
        self.source_provider.read_patch64_package(&text).filter(|package| {
            layer::installed_names(home)
                .is_none_or(|(label, _)| package.label.is_empty() || label == package.label)
        })
    }

    /// The patch's version in `home` and the Vox Populi Release it is for: from the release's own
    /// description there, and for one from before it from the first line of its notice.
    pub(crate) fn installed_patch64_names(&self, home: &Path) -> Option<(String, String)> {
        self.laid_patch64_package(home)
            .filter(|package| !package.label.is_empty())
            .map(|package| (package.label.clone(), package.vp_release.clone()))
            .or_else(|| layer::installed_names(home))
    }

    /// The program of the patch's server in the game, where the patch is in it: the files directly
    /// in the pack's `VP64` folder that its own description lists and whose names end in
    /// `server.exe`. For a patch without a description there, those that are in the folder.
    pub fn patch64_servers(&self, folders: &GameFolders) -> Vec<PathBuf> {
        let Some((_, home)) = super::install::installed_home(folders) else {
            return Vec::new();
        };
        let pack = home.join("VP64");
        let mut names: Vec<String> = match self.laid_patch64_package(&home) {
            Some(package) => package
                .zips
                .iter()
                .flat_map(|zip| &zip.files)
                .filter_map(|(path, _)| path.split_once('/'))
                .filter(|(folder, name)| folder.eq_ignore_ascii_case("VP64") && !name.contains('/'))
                .map(|(_, name)| name.to_owned())
                .collect(),
            None => std::fs::read_dir(&pack)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect(),
        };
        names.retain(|name| name.to_ascii_lowercase().ends_with(SERVER));
        names.sort();
        names.dedup();
        names.into_iter().map(|name| pack.join(name)).collect()
    }

    /// The 64-bit patch as it is in the game, whatever any record says: the patch's own
    /// installer can add it, and Vox Populi's can remove it, behind this one's back.
    pub(crate) fn patch64_on_disk(&self, folders: &GameFolders) -> crate::Patch64Choice {
        match super::install::installed_home(folders) {
            Some((_, home)) => crate::Patch64Choice::SixtyFourBit {
                release: self
                    .installed_patch64_names(&home)
                    .map(|(label, _)| label)
                    .unwrap_or_default(),
            },
            None => crate::Patch64Choice::ThirtyTwoBit,
        }
    }

    /// The keys the switch of the patch in `home` sets; without a patch there, or for one that
    /// does not say, those every release before `vp64-package.json` sets.
    pub(crate) fn patch64_switch_keys(&self, home: Option<&Path>) -> Patch64SwitchKeys {
        home.filter(|home| layer::is_in(home))
            .and_then(|home| self.laid_patch64_package(home))
            .map(|package| package.switch.clone())
            .unwrap_or_default()
    }
}

/// `path`, written with forward slashes, under `root`.
pub(crate) fn under(root: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(root.to_path_buf(), |at, part| at.join(part))
}
