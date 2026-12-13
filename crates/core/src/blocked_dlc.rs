//! The DLC a selected mod blocks, left out of a Modpack as the game leaves it out of a game
//! with the mod active (ADR-0039).
//!
//! A mod's `<Blocks><Dlc id="…"/>` switches that DLC off while the mod is active: the game
//! drops the package before it loads the mods, its data rows with it. Vox Populi blocks the
//! Explorer's Map Pack and adds back the maps' rows and its own versions of the pack's map
//! scripts. A Modpack activates no mod, so the game never switches the DLC off; the pack has
//! to do it, and does it the same whether or not the player owns the DLC, so that two players
//! who differ only in that DLC build the same pack:
//!
//! - its data files' rows are taken out of the copy of the game's data the pack starts from
//!   (the copy holds them only where the DLC is owned);
//! - its data files are emptied in the pack's `Override`, by name, owned or not: the game still
//!   loads an owned DLC beside a pack, and would add its rows over the dump.

use std::path::{Path, PathBuf};

use crate::modinfo;
use crate::xml_scan;

/// The data files of the DLC the selected mods block.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct BlockedDlc {
    /// The files in the game whose rows are taken out of the base: the blocked DLC the player
    /// owns.
    pub(crate) withdrawn: Vec<PathBuf>,
    /// The names of every blocked DLC's data files, owned or not, to be emptied in `Override`.
    pub(crate) emptied: Vec<String>,
}

/// The Explorer's Map Pack's GUID, and its folder in `Assets/DLC`.
const EXPLORERS_MAP_PACK: (&str, &str) = ("3F49DF54-68B6-44D1-A930-A168628FAA59", "DLC_SP_Maps");

/// The data files of a DLC as Firaxis shipped it, for a player who does not have it: the
/// names are what the pack empties, and they must not depend on what the player owns. Only
/// a DLC some mod is known to block needs a line.
const KNOWN_DATA_FILES: [(&str, &[&str]); 1] = [
    // The Explorer's Map Pack, blocked by Vox Populi.
    (EXPLORERS_MAP_PACK.0, &["Civ5Maps_DLC_SP_Maps.xml"]),
];

/// Is this DLC folder one of Firaxis's map packs: `DLC_SP_Maps`, `DLC_SP_Maps_2`,
/// `DLC_SP_Maps_3`? A pack is the same whether a game has them or not (ADR-0045), so having
/// them or not makes no difference to a shared pack's code.
pub fn is_map_pack(folder: &str) -> bool {
    folder.to_ascii_uppercase().starts_with(&EXPLORERS_MAP_PACK.1.to_ascii_uppercase())
}

/// The data files of the map packs in the game's `dlc_folder` that no selected mod blocks
/// (ADR-0045). Each adds only the maps it brings to the game setup's lists (`Maps`,
/// `Map_Folders`), which nothing in a game reads; their rows are left out of the pack's
/// database, and the files themselves are not emptied in `Override`, so the game still loads
/// them beside the pack and an owner keeps the maps. A blocked one is in `blocked` already.
pub(crate) fn map_pack_data(dlc_folder: &Path, blocked: &BlockedDlc) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for package in packages_in(dlc_folder) {
        let is_map_pack = package
            .folder
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_map_pack);
        if !is_map_pack {
            continue;
        }
        for name in &package.data_files {
            if blocked.emptied.iter().any(|out| out.eq_ignore_ascii_case(name)) {
                continue;
            }
            if let Some(file) = find_file(&package.folder, name) {
                files.push(file);
            }
        }
    }
    files
}

/// The DLC `modinfos` block, found in the game's `dlc_folder`. The modpack's own folder is not
/// a DLC anyone blocks, and is passed over.
pub(crate) fn blocked_by<'a>(
    modinfos: impl IntoIterator<Item = &'a str>,
    dlc_folder: &Path,
) -> BlockedDlc {
    let mut guids: Vec<String> = modinfos.into_iter().flat_map(modinfo::blocked_dlc).collect();
    guids.sort_unstable();
    guids.dedup();
    let mut blocked = BlockedDlc::default();
    if guids.is_empty() {
        return blocked;
    }
    let packages = packages_in(dlc_folder);
    for guid in &guids {
        let owned = packages.iter().find(|package| &package.guid == guid);
        let names: Vec<String> = match owned {
            Some(package) => package.data_files.clone(),
            None => KNOWN_DATA_FILES
                .iter()
                .find(|(known, _)| known == guid)
                .map(|(_, names)| names.iter().map(|name| (*name).to_owned()).collect())
                .unwrap_or_default(),
        };
        if let Some(package) = owned {
            blocked
                .withdrawn
                .extend(names.iter().filter_map(|name| find_file(&package.folder, name)));
        }
        blocked.emptied.extend(names);
    }
    blocked.emptied.sort_unstable_by_key(|name| name.to_ascii_lowercase());
    blocked.emptied.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    blocked
}

/// One content package in the DLC folder: its GUID as [`modinfo::package_guid`] writes it,
/// its folder, and the `<GameData>` files its `.Civ5Pkg` lists.
struct Package {
    guid: String,
    folder: PathBuf,
    data_files: Vec<String>,
}

/// Every package directly in the DLC folder's subfolders, as the game registers them.
fn packages_in(dlc_folder: &Path) -> Vec<Package> {
    let mut packages = Vec::new();
    for folder in sorted(dlc_folder) {
        let is_modpack = folder
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("VP_MODPACK"));
        if is_modpack || !folder.is_dir() {
            continue;
        }
        for file in sorted(&folder) {
            let is_package = file
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("civ5pkg"));
            let Some(text) = is_package
                .then(|| std::fs::read(&file).ok())
                .flatten()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            else {
                continue;
            };
            let xml = xml_scan::mask_comments(&text);
            let Some(root) = xml_scan::first(&xml, 0..xml.len(), "Civ5Package") else {
                continue;
            };
            let guid = modinfo::package_guid(xml_scan::child_text(&xml, &root, "GUID"));
            let data_files = xml_scan::elements(&xml, root.inner.clone(), "GameData")
                .iter()
                .map(|element| xml_scan::text(&xml, element).to_owned())
                .filter(|name| !name.is_empty())
                .collect();
            packages.push(Package {
                guid,
                folder: folder.clone(),
                data_files,
            });
        }
    }
    packages
}

/// The file named `name` anywhere under `folder`, its case aside: the game finds a package's
/// files by name, wherever in the package they are.
fn find_file(folder: &Path, name: &str) -> Option<PathBuf> {
    for entry in sorted(folder) {
        if entry.is_dir() {
            if let Some(found) = find_file(&entry, name) {
                return Some(found);
            }
        } else if entry
            .file_name()
            .is_some_and(|file| file.to_string_lossy().eq_ignore_ascii_case(name))
        {
            return Some(entry);
        }
    }
    None
}

/// The entries of `dir`, sorted; none where it cannot be read.
fn sorted(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|read| read.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    entries.sort();
    entries
}
