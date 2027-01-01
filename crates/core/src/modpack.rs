//! Assembling the Modpack.
//!
//! Everything here is plain file work: the Civ5Pkg manifest, the mods copied inside the
//! pack, the UI entry files and their addin hooks, and the emptied overrides of the game's
//! own GameData XML. The one part that needs a database engine - merging the mods' updates
//! into the game's databases and dumping the result - crosses the
//! [`ModpackAssembler`] boundary.
//!
//! The reference for every choice in this file is the Community Patch DLL's own modpack
//! creation (`CvGame::CreateMPMP` and friends) driven by the in-game "Modpack Maker for VP".
//! Where this module and that code disagree, this module is wrong.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::BUILT_DLL_FILE_NAME;
use crate::boundaries::{CacheState, LocalizedText, ModpackAssembler, ModpackDatabaseJob};
use crate::claimed::{ClaimedFolder, GameFolders};
use crate::completion::ManagedModinfo;
use crate::configuration::InstallConfiguration;
use crate::dll_mods::DllMod;
use crate::error::InstallError;
use crate::lua_replacements::{self, LuaFacts, LuaFile};
use crate::modinfo;
use crate::plan::Plan;
use crate::progress::{ProgressReporter, Stage};
use crate::tree;

/// The manifest the game requires of every DLC package, byte-for-byte what
/// `CvGame::CreateMPMP` writes. The GUID and Key are the ones every VP modpack in the wild
/// carries; the game checks the pair, so they are not ours to regenerate.
const CIV5PKG_FILE_NAME: &str = "MPModsPack.Civ5Pkg";
const CIV5PKG_CONTENTS: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<Civ5Package>\n\
\x20 <GUID>{b5932ae4-0f4f-498f-9333-e2d31b20e095}</GUID>\n\
\x20 <SteamApp>235580</SteamApp>\n\
\x20 <Version>1</Version>\n\
\x20 <Priority>300</Priority>\n\
\x20 <Key>bf6d34a0074b7ad4b1d1716475f7f7fe</Key>\n\
\x20 <PTags>\n\
\x20   <Tag>Version</Tag>\n\
\x20 </PTags>\n\
\x20 <Name>\n\
\x20   <Value language=\"en_US\">VP Modpack</Value>\n\
\x20 </Name>\n\
\x20 <Description>\n\
\x20   <Value language=\"en_US\">Modpack compatible with VP</Value>\n\
\x20 </Description>\n\
\x20 <UISkin name=\"Expansion2Primary\" set=\"Expansion2\" platform=\"Common\">\n\
\x20   <GameplaySkin>\n\
\x20     <Directory>Mods</Directory>\n\
\x20     <Directory>UI</Directory>\n\
\x20   </GameplaySkin>\n\
\x20 </UISkin>\n\
</Civ5Package>\n";

/// The folder of the pack with the screens its mods change before a game starts, and the lines
/// that have the main menu look there. A `<GameplaySkin>` is read once a game starts, a `<Skin>`
/// from the start, as EUI's packages have theirs. Only a pack that needs the folder gets the
/// lines, so any other pack's manifest stays what upstream writes.
const FRONT_END_FOLDER: &str = "FrontEnd";
const FRONT_END_SKIN: &str = "\x20   <Skin>\n\
\x20     <Directory>FrontEnd</Directory>\n\
\x20   </Skin>\n";

/// The two Override dumps. The names are historical - the game will believe any GameData
/// file name, and the Modpack Maker picked these - but they are what every VP modpack uses,
/// so they stay.
const GAMEPLAY_DUMP_FILE_NAME: &str = "CIV5Units.xml";
pub(crate) const TEXT_DUMP_FILE_NAME: &str = "CIV5Units_Mongol.xml";

/// The UI entry files the game loads from a DLC, and the addin type whose entry points are
/// hooked into each. A mod file with one of these names, at any depth, is copied into `UI/`
/// over the base copy - both facts straight from `CvGame::CopyModFiles`.
const UI_ENTRY_FILES: [(&str, &str); 5] = [
    ("InGame.lua", "InGameUIAddin"),
    ("CityView.lua", "CityViewUIAddin"),
    ("LeaderHeadRoot.lua", "DiplomacyUIAddin"),
    ("MiniMapPanel.lua", "MiniMapOverlayAddin"),
    ("MapGenerator.lua", "PreMapGenScript"),
];

/// The entry file that is not a UI: it has no context to load anything into, and runs the
/// scripts in its `g_uiAddins` itself, later, while the map is generated.
const MAP_GENERATOR_FILE: &str = "MapGenerator.lua";

/// The base-game copies the UI entry files start from, relative to the DLC folder.
const BASE_UI_FILES: [(&str, &str); 3] = [
    ("Expansion2/UI/InGame/InGame.lua", "InGame.lua"),
    ("Expansion2/UI/InGame/CityView/CityView.lua", "CityView.lua"),
    (
        "Expansion2/UI/InGame/LeaderHead/LeaderHeadRoot.lua",
        "LeaderHeadRoot.lua",
    ),
];

/// The entry point type of a map script. Not a UI addin: the game lists these in game setup,
/// and a Modpack gets them there through the Documents-side `Maps` folder (ADR-0008).
const MAP_SCRIPT_ADDIN: &str = "MapScript";

/// The in-game Modpack Maker's own mod ID. Excluded from the extra-mod offer the same way
/// that tool excludes itself from its packs: a hotkey listener for building modpacks is
/// dead weight inside one.
const MODPACK_MAKER_ID: &str = "eb8f6ed3-109d-4f2f-a81d-516c8d2f91c1";

/// The hook targets the Community Patch brings into a Modpack, as upstream ships it:
/// `Core Files/Overrides/MiniMapPanel.lua` and `Core Files/Overrides/Includes/MapGenerator.lua`.
///
/// What the offer counts on for the managed set, because it is shown before the sources are
/// in hand - a first run has fetched nothing yet. The build does not trust it: it counts what
/// is really staged, so a Version whose copies lack the file or take no hooks
/// ([`consumes_hooks`]) stops the build with the reason rather than baking in a mod whose hook
/// has nowhere to go.
const COMMUNITY_PATCH_BRINGS: [&str; 2] = ["MiniMapPanel.lua", MAP_GENERATOR_FILE];

/// The UI entry files a hook can target that the game itself does not supply: a Modpack has
/// them only when something in it brings them.
fn brought_ui_files() -> Vec<&'static str> {
    UI_ENTRY_FILES
        .iter()
        .map(|(file, _)| *file)
        .filter(|file| !BASE_UI_FILES.iter().any(|(_, base)| base == file))
        .collect()
}

/// The kinds of file that can shadow a file of the same bare name in another mod. The game's
/// VFS finds these by name; art is not worth a player's attention. Not a database update - a
/// `.sql`, or an `.xml` of `<GameData>`: each mod's run, whatever they are called, and where
/// two change the same value the merge says so value by value.
const SHADOWING_EXTENSIONS: [&str; 2] = ["lua", "xml"];

/// A mod's files that can shadow another's: lowercase bare name to the name as spelled.
type ShadowingFiles = BTreeMap<String, String>;

/// Should a file of this name be compared across mods? Not the UI entry files: staging replaces
/// those deliberately, in mod order, and hooks whichever copy ends up in the pack.
fn can_shadow(name: &str) -> bool {
    let lowercase = name.to_ascii_lowercase();
    SHADOWING_EXTENSIONS
        .iter()
        .any(|extension| lowercase.ends_with(&format!(".{extension}")))
        && !UI_ENTRY_FILES
            .iter()
            .any(|(file, _)| file.eq_ignore_ascii_case(name))
}

/// Every file under `dir` (respecting top-level `selection`) that [`can_shadow`] whose
/// lowercase bare name appears in `only_names` (if `Some`), leaving out what a Deployment
/// leaves out. Filtering by `only_names` avoids opening thousands of managed XML files when
/// checking overlaps against a handful of player mods. A file in `not_imported` shadows nothing.
fn add_shadowing_files_filtered(
    dir: &Path,
    selection: &crate::plan::SourceSelection,
    only_names: Option<&BTreeSet<&str>>,
    not_imported: Option<&NotImported>,
    files: &mut ShadowingFiles,
) {
    for entry in sorted_dir(dir).unwrap_or_default() {
        let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if tree::is_excluded(name) || !selection.admits(name) {
            continue;
        }
        if entry.is_dir() {
            add_shadowing_files_filtered(
                &entry,
                &crate::plan::SourceSelection::Everything,
                only_names,
                not_imported,
                files,
            );
        } else if can_shadow(name) && !not_imported.is_some_and(|files| files.has(&entry)) {
            let lower = name.to_ascii_lowercase();
            if only_names.is_some_and(|wanted| !wanted.contains(lower.as_str())) {
                continue;
            }
            if !holds_gamedata(&entry) {
                files.entry(lower).or_insert_with(|| name.to_owned());
            }
        }
    }
}

/// Every file under `dir` that [`can_shadow`], leaving out what a Deployment leaves out.
fn add_shadowing_files(
    dir: &Path,
    not_imported: Option<&NotImported>,
    files: &mut ShadowingFiles,
) {
    add_shadowing_files_filtered(
        dir,
        &crate::plan::SourceSelection::Everything,
        None,
        not_imported,
        files,
    );
}

/// The files of one mod that the game does not find by their names: those its `.modinfo` lists
/// without `import="1"`, and those it does not list at all.
///
/// A pack is a DLC, where the game finds every file by its name, so there the mark says nothing
/// unless the build reads it. The files of an entry point are not among these, imported or not:
/// Vox Populi's own addins are not, the game loads them by path, and the pack loads them by
/// name. A `.modinfo` without a single `<File>` says nothing about any file, so there is none.
struct NotImported {
    root: PathBuf,
    /// Relative path in lower case with `/`, and whether it is imported.
    listed: BTreeMap<String, bool>,
    /// The entry points' files, without their extension: a context is a `.lua` and an `.xml`.
    entry_stems: BTreeSet<String>,
}

impl NotImported {
    /// For the mod at `root`, by its own `.modinfo`.
    fn of(root: &Path) -> Result<Self, InstallError> {
        let text = match modinfo::find(root)? {
            Some(path) => read_file(&path)?,
            None => String::new(),
        };
        Ok(Self::by(root, &text))
    }

    fn by(root: &Path, modinfo: &str) -> Self {
        Self {
            root: root.to_path_buf(),
            listed: modinfo::imports(modinfo)
                .into_iter()
                .map(|(file, imported)| (as_listed(&file), imported))
                .collect(),
            entry_stems: modinfo::entry_points(modinfo)
                .iter()
                .map(|point| file_stem_of(&point.file).to_lowercase())
                .collect(),
        }
    }

    fn has(&self, path: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        if self.listed.is_empty()
            || path
                .file_stem()
                .is_some_and(|stem| self.entry_stems.contains(&stem.to_string_lossy().to_lowercase()))
        {
            return false;
        }
        !self
            .listed
            .get(&as_listed(&relative.to_string_lossy()))
            .is_some_and(|imported| *imported)
    }
}

/// A path as [`NotImported`] compares it: the game takes either slash and any case.
fn as_listed(relative: &str) -> String {
    relative.trim().replace('\\', "/").to_lowercase()
}

/// Does this copy of an entry file do anything with the hooks appended to it?
///
/// A UI file does when, as in the Community Patch's copies, a `__newindex` on `g_uiAddins` loads
/// the context the moment one is assigned. The game's own copies have a plain table: an
/// assignment there is just a table entry nobody reads. MapGenerator.lua does when it walks the
/// list. Read from the text because that is all a mod's copy offers; spacing varies, so it is
/// compared without any.
fn consumes_hooks(file: &str, lua: &str) -> bool {
    let code: String = lua.split_whitespace().collect();
    if file == MAP_GENERATOR_FILE {
        code.contains("ipairs(g_uiAddins)")
    } else {
        code.contains("setmetatable(g_uiAddins") && code.contains("__newindex")
    }
}

/// The player's own mods in the MODS folder, as the extra-mod picker shows them for
/// `configuration`. One-shot: [`ExtraModScan`] keeps the disk work for a picker that asks
/// again at every tick.
pub fn extra_mod_offer(mods_folder: &Path, configuration: &InstallConfiguration) -> ExtraModOffer {
    ExtraModScan::of(mods_folder).offer(configuration)
}

/// The release of the 64-bit patch that goes in because a mod is made for it
/// ([`ExtraModScan::patch64_for_a_mod`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64ForMod {
    /// The mod's folder in MODS.
    pub folder: String,
    /// The mod, as the Mods menu shows it.
    pub name: String,
    /// The patch's own version (`0.1b9h3`).
    pub release: String,
    /// The same, as an install takes it.
    pub choice: crate::Patch64Choice,
}

/// Everything the extra-mod picker needs to know about the MODS folder, read from disk once:
/// every folder holding a mod - its `.modinfo` at the top or further down - minus the
/// Claimed Folders, which are the managed set governed by the configuration. Each comes with
/// what the per-mod rules said and what the cross-mod rules need.
///
/// Reading it means reading every `.modinfo` and walking every mod, so it is kept and
/// re-read now and then; [`ExtraModScan::offer`] is the cheap part, asked again whenever the
/// selection changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtraModScan {
    /// Sorted by folder name.
    mods: Vec<ScannedMod>,
    /// The managed mods' files, for those whose source was on disk.
    managed: Vec<ManagedFiles>,
    /// How that source lays its mods out; the current way when none was on disk.
    layout: crate::layout::SourceLayout,
    /// What the Lua files say, by the folder in MODS they are in: only of the mods that have a
    /// file of a managed mod's name. The managed mods' are in [`Self::managed`], and read only
    /// when there is such a mod: most players have none, and they are hundreds of files.
    lua: BTreeMap<String, LuaFiles>,
}

/// Lua files by bare name in lower case: the name as spelled, and what the file says.
type LuaFiles = BTreeMap<String, (String, LuaFacts)>;

/// Every Lua file under `dir` that the game finds by its name, by that name in lower case.
fn lua_files(dir: &Path, not_imported: Option<&NotImported>, found: &mut Vec<PathBuf>) {
    for entry in sorted_dir(dir).unwrap_or_default() {
        let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if tree::is_excluded(name) {
            continue;
        }
        if entry.is_dir() {
            lua_files(&entry, not_imported, found);
        } else if name.to_ascii_lowercase().ends_with(".lua")
            && !not_imported.is_some_and(|files| files.has(&entry))
        {
            found.push(entry);
        }
    }
}

/// The bare name of `path`, as spelled.
fn bare_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read_lua(files: &[PathBuf]) -> LuaFiles {
    files
        .iter()
        .filter_map(|path| {
            let bytes = std::fs::read(path).ok()?;
            let name = bare_name(path);
            let facts = LuaFacts::of(&String::from_utf8_lossy(&bytes));
            Some((name.to_lowercase(), (name, facts)))
        })
        .collect()
}

/// One managed mod's files as they sit at the source, by top-level entry: which entries a
/// Deployment takes depends on the configuration, and the scan does not know that yet.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ManagedFiles {
    claimed: ClaimedFolder,
    by_top_level: Vec<(String, ShadowingFiles)>,
    /// The same for what the Lua files say; empty when no mod has a file of their names.
    lua: Vec<(String, LuaFiles)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScannedMod {
    name: String,
    /// What the cross-mod rules need of it, or the per-mod reason it cannot be baked in.
    facts: Result<ModFacts, String>,
    /// Its files that can shadow another mod's - also of a mod no pack can carry, which the
    /// Mods menu still loads.
    files: ShadowingFiles,
    /// What it changes in the game's DLL, or why that cannot be used (ADR-0048).
    dll: Option<Result<DllMod, String>>,
}

impl ExtraModScan {
    /// Read the MODS folder.
    pub fn of(mods_folder: &Path) -> Self {
        let mut mods = Vec::new();
        let Ok(entries) = std::fs::read_dir(mods_folder) else {
            return Self::default();
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !path.is_dir() || is_claimed_name(&name) {
                continue;
            }
            let facts = match bakeable_mod_roots(&path) {
                Ok((_, facts)) => Ok(facts),
                Err(Unbakeable::Refused(reason)) => Err(reason),
                Err(Unbakeable::NotOffered(_)) => continue,
            };
            let files = match &facts {
                Ok(facts) => facts.files.clone(),
                Err(_) => {
                    let mut files = ShadowingFiles::new();
                    // By each mod in the folder; without a readable one, every file counts.
                    let roots = modinfo::mod_roots(&path).unwrap_or_default();
                    for root in &roots {
                        add_shadowing_files(root, NotImported::of(root).ok().as_ref(), &mut files);
                    }
                    if roots.is_empty() {
                        add_shadowing_files(&path, None, &mut files);
                    }
                    files
                }
            };
            let dll = crate::dll_mods::read(mods_folder, &name);
            mods.push(ScannedMod { name, facts, files, dll });
        }
        mods.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        Self {
            mods,
            managed: Vec::new(),
            layout: crate::layout::SourceLayout::Current,
            lua: BTreeMap::new(),
        }
    }

    /// Add the managed mods' file names from a source already on disk, and what the Lua files
    /// say where a mod in `mods_folder` has one of a managed mod's name.
    pub(crate) fn with_managed_files(
        mut self,
        mods_folder: &Path,
        source_root: Option<&Path>,
    ) -> Self {
        let Some(source_root) = source_root else {
            return self;
        };
        let layout = crate::layout::SourceLayout::of(source_root);
        self.layout = layout;
        let mut managed_lua: Vec<Vec<(String, Vec<PathBuf>)>> = Vec::new();
        for claimed in ClaimedFolder::ALL {
            let folder = layout
                .sources_of(claimed)
                .iter()
                .map(|name| source_root.join(name))
                .find(|folder| folder.is_dir());
            let (Some(folder), Some(_)) = (folder, claimed.mod_id()) else {
                continue;
            };
            let mut by_top_level = Vec::new();
            let mut lua_by_top_level = Vec::new();
            for entry in sorted_dir(&folder).unwrap_or_default() {
                let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                let mut files = ShadowingFiles::new();
                let mut lua = Vec::new();
                if entry.is_dir() {
                    add_shadowing_files(&entry, None, &mut files);
                    lua_files(&entry, None, &mut lua);
                } else if name.to_ascii_lowercase().ends_with(".lua") {
                    lua.push(entry.clone());
                }
                lua_by_top_level.push((name.to_owned(), lua));
                if entry.is_file()
                    && can_shadow(name)
                    && !tree::is_excluded(name)
                    && !holds_gamedata(&entry)
                {
                    files.insert(name.to_ascii_lowercase(), name.to_owned());
                }
                by_top_level.push((name.to_owned(), files));
            }
            self.managed.push(ManagedFiles {
                claimed,
                by_top_level,
                lua: Vec::new(),
            });
            managed_lua.push(lua_by_top_level);
        }

        let managed_names: BTreeSet<String> = managed_lua
            .iter()
            .flatten()
            .flat_map(|(_, files)| files)
            .map(|path| bare_name(path).to_lowercase())
            .collect();
        for scanned in &self.mods {
            let mut files = Vec::new();
            for root in modinfo::mod_roots(&mods_folder.join(&scanned.name)).unwrap_or_default() {
                lua_files(&root, NotImported::of(&root).ok().as_ref(), &mut files);
            }
            if files
                .iter()
                .any(|path| managed_names.contains(&bare_name(path).to_lowercase()))
            {
                self.lua.insert(scanned.name.clone(), read_lua(&files));
            }
        }
        if !self.lua.is_empty() {
            for (managed, lua) in self.managed.iter_mut().zip(managed_lua) {
                managed.lua = lua
                    .into_iter()
                    .map(|(entry, files)| (entry, read_lua(&files)))
                    .collect();
            }
        }
        self
    }

    /// The managed mods `configuration` deploys whose files are known, with the parts of them
    /// it takes. By reference: this runs every frame, and these lists are long.
    fn managed_carriers(&self, configuration: &InstallConfiguration) -> Vec<Carrier<'_>> {
        crate::plan::deployments_for(configuration, self.layout)
            .iter()
            .filter_map(|deployment| {
                let scanned = self
                    .managed
                    .iter()
                    .find(|managed| managed.claimed == deployment.claimed)?;
                Some(Carrier {
                    name: without_load_order(deployment.claimed.folder_name()),
                    folder: deployment.claimed.folder_name(),
                    managed: true,
                    parts: scanned
                        .by_top_level
                        .iter()
                        .filter(|(entry, _)| deployment.selection.admits(entry))
                        .map(|(_, files)| files)
                        .collect(),
                })
            })
            .collect()
    }

    /// Which mods `configuration` can bake in, and why not the others.
    ///
    /// Only the offered ones can be picked. A player must never believe a mod is in their
    /// Modpack when part of it is not, so a mod the rules refuse is never offered - but it is
    /// listed, with the reason, so it does not just vanish from the list.
    ///
    /// The answer depends on the whole selection: the managed mods the configuration puts in
    /// the pack and the ticked ones. A ticked mod that the rest of the selection no longer
    /// supports - its provider unticked, or the Community Patch dropped - comes back refused,
    /// which is the picker's cue to untick it.
    pub fn offer(&self, configuration: &InstallConfiguration) -> ExtraModOffer {
        self.offer_with(configuration, crate::Patch64Lookup::Pending)
    }

    /// [`Self::offer`], knowing the releases of the 64-bit patch, one of which a DLL mod can be
    /// made for.
    pub fn offer_with(
        &self,
        configuration: &InstallConfiguration,
        patch64_lookup: crate::Patch64Lookup<'_>,
    ) -> ExtraModOffer {
        let dll_refusals = self.dll_mod_refusals(configuration, patch64_lookup);
        let candidates: Vec<(&str, &ModFacts)> = self
            .mods
            .iter()
            .filter_map(|scanned| Some((scanned.name.as_str(), scanned.facts.as_ref().ok()?)))
            .collect();
        let managed = Selection::managed_by(configuration);
        let settled = settle_selection(&candidates, &configuration.extra_mods, &managed);

        let mut offer = ExtraModOffer::default();
        for scanned in &self.mods {
            let refusal = match &scanned.facts {
                Err(reason) => Some(reason.clone()),
                Ok(facts) => settled
                    .reason_dropped(&scanned.name)
                    .map(str::to_owned)
                    .or_else(|| facts.missing(&scanned.name, &settled.selection))
                    .or_else(|| {
                        dll_refusals
                            .iter()
                            .find(|refused| refused.name == scanned.name)
                            .map(|refused| refused.reason.clone())
                    }),
            };
            match refusal {
                None => offer.offered.push(scanned.name.clone()),
                Some(reason) => offer.refused.push(RefusedMod {
                    name: scanned.name.clone(),
                    reason,
                }),
            }
        }

        let mut carriers = self.managed_carriers(configuration);
        carriers.extend(settled.carriers());
        for overlap in overlaps(carriers.iter()) {
            offer.notes.extend(overlap.notes());
        }
        let kept: Vec<&str> = settled.kept.iter().map(|(name, _)| *name).collect();
        offer.breaking = self.breaking(configuration, &kept);
        offer
    }

    /// The mods that change the game's DLL and cannot in an install of `configuration`, each
    /// with the reason: for a pack and for the Mods menu alike, since either way the DLL is
    /// built with them (ADR-0048). Whether two of them change the same code shows only when
    /// their source is merged, in the install.
    pub fn dll_mod_refusals(
        &self,
        configuration: &InstallConfiguration,
        patch64_lookup: crate::Patch64Lookup<'_>,
    ) -> Vec<RefusedMod> {
        let ticked = self.ticked_dll_mods(configuration);
        self.mods
            .iter()
            .filter_map(|scanned| {
                let reason = match scanned.dll.as_ref()? {
                    Err(reason) => reason.clone(),
                    Ok(dll) => {
                        let before: Vec<&DllMod> = ticked
                            .iter()
                            .take_while(|(name, _)| *name != scanned.name)
                            .map(|(_, other)| *other)
                            .collect();
                        crate::dll_mods::why_not(
                            dll,
                            &before,
                            configuration,
                            patch64_lookup.catalog(),
                        )?
                    }
                };
                Some(RefusedMod {
                    name: scanned.name.clone(),
                    reason,
                })
            })
            .collect()
    }

    /// The usable DLL mods among those `configuration` has ticked, by folder.
    fn ticked_dll_mods(&self, configuration: &InstallConfiguration) -> Vec<(&str, &DllMod)> {
        configuration
            .extra_mods
            .iter()
            .filter_map(|name| {
                let scanned = self.mods.iter().find(|scanned| scanned.name == *name)?;
                Some((scanned.name.as_str(), scanned.dll.as_ref()?.as_ref().ok()?))
            })
            .collect()
    }

    /// Those of the `ticked` MODS folders that replace a Lua file of what `configuration`
    /// installs with a copy the rest of it cannot work with, each with what is wrong
    /// (ADR-0049). The same in a pack and through the Mods menu: the later folder's copy is
    /// the one used in both.
    pub fn breaking(
        &self,
        configuration: &InstallConfiguration,
        ticked: &[impl AsRef<str>],
    ) -> Vec<ModNote> {
        let mut folders: Vec<(&str, bool, Vec<&LuaFiles>)> = ticked
            .iter()
            .filter_map(|name| self.lua.get_key_value(name.as_ref()))
            .map(|(name, files)| (name.as_str(), false, vec![files]))
            .collect();
        if folders.is_empty() {
            return Vec::new();
        }
        for deployment in crate::plan::deployments_for(configuration, self.layout) {
            if let Some(managed) = self
                .managed
                .iter()
                .find(|managed| managed.claimed == deployment.claimed)
            {
                let files = managed
                    .lua
                    .iter()
                    .filter(|(entry, _)| deployment.selection.admits(entry))
                    .map(|(_, files)| files)
                    .collect();
                folders.push((deployment.claimed.folder_name(), true, files));
            }
        }
        folders.sort_by_cached_key(|(folder, ..)| windows_order(Path::new(folder)));
        let files: Vec<LuaFile> = folders
            .iter()
            .flat_map(|(owner, managed, files)| {
                files.iter().copied().flatten().map(|(name, (spelled, facts))| LuaFile {
                    owner,
                    managed: *managed,
                    name,
                    spelled,
                    facts,
                })
            })
            .collect();
        let mut by_mod: BTreeMap<&str, Vec<&lua_replacements::Unmet>> = BTreeMap::new();
        let unmet = lua_replacements::unmet(&files);
        for one in &unmet {
            by_mod.entry(one.owner).or_default().push(one);
        }
        by_mod
            .iter()
            .map(|(name, unmet)| ModNote {
                name: (*name).to_owned(),
                note: lua_replacements::note(unmet),
            })
            .collect()
    }

    /// The older release of the 64-bit patch that goes in instead of the newest, because a
    /// ticked mod brings programs made for it (ADR-0048). `None` where the newest does, and
    /// where the player picked a release by name.
    pub fn patch64_for_a_mod(
        &self,
        configuration: &InstallConfiguration,
        lookup: crate::Patch64Lookup<'_>,
    ) -> Option<Patch64ForMod> {
        let ticked = self.ticked_dll_mods(configuration);
        let (this, choice) = crate::dll_mods::release_for(
            ticked.iter().map(|(_, this)| *this),
            configuration,
            lookup.catalog()?,
        )?;
        Some(Patch64ForMod {
            folder: this.folder.clone(),
            name: this.name.clone(),
            release: this.made_for.clone(),
            choice,
        })
    }

    /// Whether an install of `configuration` compiles a DLL for the sake of its ticked DLL mods:
    /// not without any, and not where the only one brings the very DLL ready-made (ADR-0048).
    pub fn compiles_for_dll_mods(
        &self,
        configuration: &InstallConfiguration,
        lookup: crate::Patch64Lookup<'_>,
    ) -> bool {
        let ticked = self.ticked_dll_mods(configuration);
        let mods: Vec<&DllMod> = ticked.iter().map(|(_, this)| *this).collect();
        !mods.is_empty() && crate::dll_mods::compiles(&mods, configuration, lookup.catalog())
    }

    /// The folders in MODS that hold a mod that changes the game's DLL, usable or not.
    pub fn dll_mods(&self) -> Vec<&str> {
        self.mods
            .iter()
            .filter(|scanned| scanned.dll.is_some())
            .map(|scanned| scanned.name.as_str())
            .collect()
    }

    /// For mods ticked in the Mods menu rather than baked into a pack: the same notes on files
    /// of the same name, between the `ticked` MODS folders and what `configuration` installs.
    /// The copy the game uses is the later folder's there too: Launch writes the ticked mods'
    /// rows in folder order, as the game's scan does (ADR-0019).
    pub fn mods_menu_notes(
        &self,
        configuration: &InstallConfiguration,
        ticked: &[String],
    ) -> Vec<ModNote> {
        let mut carriers = self.managed_carriers(configuration);
        carriers.extend(
            self.mods
                .iter()
                .filter(|scanned| ticked.contains(&scanned.name))
                .map(|scanned| Carrier {
                    name: &scanned.name,
                    folder: &scanned.name,
                    managed: false,
                    parts: vec![&scanned.files],
                }),
        );
        overlaps(carriers.iter()).iter().flat_map(Overlap::notes).collect()
    }
}

/// What [`ExtraModScan::offer`] found for a configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtraModOffer {
    /// The mods a Modpack can bake in whole, by folder name, sorted. The pack applies them with
    /// the managed set in the order the game does: every folder by name as Windows sorts it,
    /// each mod after the mods it names (ADR-0042).
    pub offered: Vec<String>,
    /// The mods it cannot, sorted by folder name.
    pub refused: Vec<RefusedMod>,
    /// Things worth knowing about the ticked mods, which change nothing about what can be
    /// ticked: mods often replace each other's files on purpose.
    pub notes: Vec<ModNote>,
    /// The ticked mods that break what is installed ([`ExtraModScan::breaking`]). They stay
    /// tickable, as the game takes them too, but the player is told before playing.
    pub breaking: Vec<ModNote>,
}

/// Something to say under a ticked mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModNote {
    /// Its folder name.
    pub name: String,
    /// In the player's words, as a clause.
    pub note: String,
}

/// A mod in the MODS folder that a Modpack cannot carry whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedMod {
    /// Its folder name.
    pub name: String,
    /// Why, in the player's words: a clause that reads after "cannot be baked in:".
    pub reason: String,
}

/// What one of the player's mods means to the rules that look across the whole selection,
/// gathered once from disk so that asking them again costs nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ModFacts {
    /// Its mod IDs, lowercase, and their versions - more than one when a folder holds several
    /// mods.
    ids: Vec<(String, Option<u32>)>,
    /// What it cannot do without, as ID and title.
    needs: Vec<(String, String)>,
    /// What it is activated after when it is active too ([`modinfo::loads_after`]).
    after: Vec<String>,
    /// What it cannot run beside.
    blocks: Vec<modinfo::NamedMod>,
    /// Its files that can shadow another mod's.
    files: ShadowingFiles,
    /// The hook targets it carries ([`brought_ui_files`]) in a form that takes hooks
    /// ([`consumes_hooks`]), at any depth in any of its mod roots - the pack copies such a file
    /// into `UI/` from wherever it is.
    brings: Vec<&'static str>,
    /// Each entry point whose target only a mod can bring: the entry point's file, and the
    /// target it plugs into.
    plugs_into: Vec<(String, &'static str)>,
    /// The game DLL it carries, relative to its folder. At most one: more is a per-mod refusal.
    dll: Option<PathBuf>,
}

impl ModFacts {
    /// Whether the mod `id` is in its folder.
    fn is(&self, id: &str) -> bool {
        self.ids.iter().any(|(own, _)| own == id)
    }

    /// Why the mod `name` cannot go into the pack beside the rest of `selection` - `None` when
    /// it can. What it carries itself counts too.
    fn missing(&self, name: &str, selection: &Selection) -> Option<String> {
        self.lacks(selection)
            .or_else(|| self.clash(name, selection))
    }

    /// What it needs that `selection` does not hold. A smaller selection can only lack more.
    fn lacks(&self, selection: &Selection) -> Option<String> {
        self.missing_dependencies(selection)
            .or_else(|| self.missing_hook_target(selection))
    }

    /// Who in `selection` the mod `name` cannot run beside.
    fn clash(&self, name: &str, selection: &Selection) -> Option<String> {
        self.blocked(selection)
            .or_else(|| self.second_dll(name, selection))
    }

    /// Who blocks it, whichever of the two says so. Its own `<Blocks>` name the other by a
    /// title; the other's name it by ID, so there it is called what the selection calls it.
    fn blocked(&self, selection: &Selection) -> Option<String> {
        let declared = self
            .blocks
            .iter()
            .find(|named| !self.is(&named.id) && names_one_of(named, &selection.mod_ids))
            .map(|named| without_load_order(&named.title));
        let against = declared.or_else(|| {
            selection
                .blocked
                .iter()
                .find(|(named, _)| names_one_of(named, &self.ids))
                .map(|(_, by)| by.as_str())
        })?;
        Some(format!("it can't run alongside {against}"))
    }

    /// The game loads one DLL: is that place taken by something other than this mod?
    fn second_dll(&self, name: &str, selection: &Selection) -> Option<String> {
        self.dll.as_ref()?;
        match selection.dll_owner.as_ref()? {
            DllOwner::CommunityPatch => Some(
                "it brings a game core DLL, and the pack already runs the one from the \
                 Community Patch"
                    .to_owned(),
            ),
            DllOwner::Mod(owner) if owner != name => Some(format!(
                "it brings a game core DLL, and so does {owner}: only one can load"
            )),
            DllOwner::Mod(_) => None,
        }
    }

    fn missing_dependencies(&self, selection: &Selection) -> Option<String> {
        let mut absent: Vec<&str> = Vec::new();
        for (id, title) in &self.needs {
            let title = without_load_order(title);
            if !self.is(id) && !selection.holds(id) && !absent.contains(&title) {
                absent.push(title);
            }
        }
        let (last, others) = absent.split_last()?;
        Some(if others.is_empty() {
            format!("it needs {last}")
        } else {
            format!("it needs {} and {last}", others.join(", "))
        })
    }

    fn missing_hook_target(&self, selection: &Selection) -> Option<String> {
        self.plugs_into
            .iter()
            .find(|(_, target)| {
                !selection.brought.contains(target) && !self.brings.contains(target)
            })
            .map(|(file, target)| {
                format!(
                    "part of it ({file}) needs a {target} that takes hooks, and no ticked mod \
                     has one"
                )
            })
    }
}

/// Whether `named` means one of `mods`: its ID, in a version that is meant.
fn names_one_of(named: &modinfo::NamedMod, mods: &[(String, Option<u32>)]) -> bool {
    mods.iter()
        .any(|(id, version)| *id == named.id && named.versions.holds(*version))
}

/// `(2) Vox Populi` as a player says it. The number is the load order mod authors put in
/// the name; `(UI) Religion Spread` keeps its bracket, which is part of the name.
fn without_load_order(title: &str) -> &str {
    title
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(") "))
        .filter(|(order, _)| order.starts_with(|c: char| c.is_ascii_digit()))
        .map_or(title, |(_, name)| name)
}

/// Whose game DLL a pack runs, when it is not the game's own. A kind and not a name, so a
/// player's mod in a folder called "Community Patch" is not taken for the real thing.
#[derive(Debug, Clone)]
enum DllOwner {
    CommunityPatch,
    Mod(String),
}

/// What a selection puts in the pack, as far as the cross-mod rules care.
#[derive(Debug, Clone, Default)]
struct Selection {
    /// The hook targets it brings, in a form that takes hooks.
    brought: Vec<&'static str>,
    /// The mod IDs in it, lowercase, and their versions: `None` for the installer's own mods
    /// before the sources are in hand.
    mod_ids: Vec<(String, Option<u32>)>,
    /// What its mods block, each with the name of the mod that does.
    blocked: Vec<(modinfo::NamedMod, String)>,
    /// Who brings the game DLL. The first to bring one keeps the place.
    dll_owner: Option<DllOwner>,
}

/// The IDs of the installer's own mods an install of `configuration` puts in.
pub(crate) fn managed_mod_ids(configuration: &InstallConfiguration) -> Vec<String> {
    Selection::managed_by(configuration)
        .mod_ids
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

impl Selection {
    /// Whether the mod `id` is in it.
    fn holds(&self, id: &str) -> bool {
        self.mod_ids.iter().any(|(held, _)| held == id)
    }

    /// A selection of nothing yet: only the Flavor has a say in it. The offer and the build
    /// agree on this part, because a Flavor with the Community Patch has a DLL whichever way
    /// it arrives, built or Shipped, and at offer time it may not have arrived.
    fn for_flavor(flavor: &crate::Flavor) -> Self {
        Self {
            dll_owner: flavor
                .includes_community_patch()
                .then_some(DllOwner::CommunityPatch),
            ..Self::default()
        }
    }

    /// What the managed set of `configuration` will bring, told from the configuration alone
    /// because the offer is shown before the sources are in hand. See
    /// [`COMMUNITY_PATCH_BRINGS`] for why the build does not go by this.
    fn managed_by(configuration: &InstallConfiguration) -> Self {
        let mut selection = Self::for_flavor(&configuration.flavor);
        if configuration.flavor.includes_community_patch() {
            selection.add_targets(&COMMUNITY_PATCH_BRINGS);
        }
        // The current layout's: the offer cannot know which Version's mods it is about, and
        // an older one brings no mod a player's own could need that a current one lacks.
        for deployment in
            crate::plan::deployments_for(configuration, crate::layout::SourceLayout::Current)
        {
            let claimed = deployment.claimed;
            selection
                .mod_ids
                .extend(claimed.mod_id().map(|id| (id.to_owned(), None)));
            let name = without_load_order(claimed.folder_name());
            for id in claimed.blocks() {
                // Upstream blocks every version of these (0 to 999).
                let blocked = modinfo::NamedMod {
                    id: (*id).to_owned(),
                    title: String::new(),
                    versions: modinfo::VersionRange::ANY,
                };
                selection.blocked.push((blocked, name.to_owned()));
            }
        }
        selection
    }

    /// What these resolved managed folders of a `flavor` really bring, read directly from the
    /// source tree (respecting each deployment's top-level selection and completed `.modinfo`)
    /// without waiting for files to be copied to the stage directory.
    fn from_managed_sources(
        plan: &Plan,
        resolved: &[crate::plan::ResolvedFolder],
        modinfos: &[ManagedModinfo],
    ) -> Result<Self, InstallError> {
        let targets = brought_ui_files();
        let mut selection = Self::for_flavor(&plan.configuration.flavor);
        for crate::plan::ResolvedFolder { deployment, from } in resolved {
            if plan.deploys_directly(deployment) {
                continue;
            }
            selection.add_targets(&ui_files_brought_by_selected(
                from,
                &deployment.selection,
                None,
                &targets,
            ));
            let text = match modinfos
                .iter()
                .find(|m| m.claimed == deployment.claimed)
                .map(|m| m.text.clone())
            {
                Some(text) => text,
                None => match modinfo::find(from)? {
                    Some(path)
                        if path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| deployment.selection.admits(n)) =>
                    {
                        read_file(&path)?
                    }
                    _ => continue,
                },
            };
            selection.mod_ids.extend(
                modinfo::mod_id(&text)
                    .map(|id| (id.to_ascii_lowercase(), modinfo::mod_version(&text))),
            );
            let name = without_load_order(deployment.claimed.folder_name());
            for blocked in modinfo::blocks(&text) {
                selection.blocked.push((blocked, name.to_owned()));
            }
        }
        Ok(selection)
    }

    fn add_targets(&mut self, files: &[&'static str]) {
        for file in files {
            if !self.brought.contains(file) {
                self.brought.push(file);
            }
        }
    }

    fn add(&mut self, name: &str, facts: &ModFacts) {
        self.add_targets(&facts.brings);
        self.mod_ids.extend(facts.ids.iter().cloned());
        for named in &facts.blocks {
            if !facts.is(&named.id) {
                self.blocked.push((named.clone(), name.to_owned()));
            }
        }
        if facts.dll.is_some() {
            self.dll_owner
                .get_or_insert_with(|| DllOwner::Mod(name.to_owned()));
        }
    }
}

/// What a selection settles into under the cross-mod rules.
struct Settled<'a> {
    /// The ticked mods the pack can carry beside each other, in `ticked` order: by folder name,
    /// the order the game takes their files in (ADR-0042).
    kept: Vec<(&'a str, &'a ModFacts)>,
    /// The ticked mods the pack cannot carry beside the rest, each with the reason it had when it went. A clash can stop
    /// being true once the other mod goes too, and a mod dropped for one is still dropped.
    dropped: Vec<(&'a str, String)>,
    /// The managed set and the kept mods together.
    selection: Selection,
}

impl<'a> Settled<'a> {
    fn reason_dropped(&self, name: &str) -> Option<&str> {
        self.dropped
            .iter()
            .find(|(dropped, _)| *dropped == name)
            .map(|(_, reason)| reason.as_str())
    }

    fn carriers(&self) -> Vec<Carrier<'a>> {
        self.kept
            .iter()
            .map(|(name, facts)| Carrier {
                name,
                folder: name,
                managed: false,
                parts: vec![&facts.files],
            })
            .collect()
    }
}

/// A mod going into the pack, as far as same-named files go.
struct Carrier<'a> {
    name: &'a str,
    /// Its folder in MODS, which puts it in the game's order.
    folder: &'a str,
    managed: bool,
    parts: Vec<&'a ShadowingFiles>,
}

/// Two mods going into the pack with files of the same bare name.
struct Overlap<'a> {
    earlier: &'a Carrier<'a>,
    later: &'a Carrier<'a>,
    /// As the later mod spells them, in name order.
    files: Vec<&'a str>,
}

impl Overlap<'_> {
    /// One note for each of the two, leaving out a managed mod, which has no row to put it
    /// under. The later folder's copy wins: the game finds these files by name, and of two it
    /// takes the one of the mod whose row comes later - in folder order, after a cleared cache
    /// and from every Launch (ADR-0019) - and a pack holds only that copy
    /// ([`leave_out_replaced_copies`]).
    fn notes(&self) -> Vec<ModNote> {
        let (copies, win) = if self.files.len() == 1 {
            ("copy", "wins")
        } else {
            ("copies", "win")
        };
        let files = named_list(&self.files, 3);
        let winner = self.later.name;
        let note = |this: &Carrier, other: &Carrier| ModNote {
            name: this.name.to_owned(),
            note: format!(
                "it shares {files} with {}: the {copies} from {winner} {win}",
                other.name
            ),
        };
        [(self.earlier, self.later), (self.later, self.earlier)]
            .into_iter()
            .filter(|(this, _)| !this.managed)
            .map(|(this, other)| note(this, other))
            .collect()
    }

    /// The whole of it, for the log.
    fn log_line(&self) -> String {
        format!(
            "{} and {} both have {}: {}'s {}.",
            self.earlier.name,
            self.later.name,
            named_list(&self.files, self.files.len()),
            self.later.name,
            if self.files.len() == 1 {
                "copy wins"
            } else {
                "copies win"
            },
        )
    }
}

/// One line for each two mods that change the same values: how many, a few of them, and whose
/// the game gets - where that is known: in a pack, whose order is the installer's, and not in
/// the Mods menu, whose order is the game's. Never a reason to stop - a mod may mean to change
/// what another did - but the player should know.
fn overwritten_lines(overwritten: &[crate::OverwrittenValue], order_known: bool) -> Vec<String> {
    let mut pairs: Vec<((&str, &str), Vec<String>)> = Vec::new();
    for value in overwritten {
        let pair = (value.earlier.as_str(), value.later.as_str());
        let described = format!("{} of {} ({})", value.column, value.row, value.table);
        match pairs.iter_mut().find(|(known, _)| *known == pair) {
            Some((_, values)) => values.push(described),
            None => pairs.push((pair, vec![described])),
        }
    }
    pairs
        .into_iter()
        .map(|((earlier, later), values)| {
            let names: Vec<&str> = values.iter().map(String::as_str).collect();
            let (count, theirs) = if values.len() == 1 {
                ("the same value".to_owned(), "value")
            } else {
                (format!("{} of the same values", values.len()), "values")
            };
            let outcome = if order_known {
                format!("the game gets the {theirs} from {later}")
            } else {
                format!("the game gets the {theirs} from only one of them")
            };
            format!(
                "{earlier} and {later} both change {count}: {outcome} - {}.",
                named_list(&names, 3)
            )
        })
        .collect()
}

/// A sentence for each database file that failed (ADR-0046): whose it is, why, that the game
/// loads it only that far, as the pack does, and what to do. Each goes to the log first as the
/// game writes it in Database.log, the file and what SQLite or the reader said, for whoever
/// fixes it.
///
/// A file of what the launcher installs, from a published Version, comes with the step that
/// rules out the copy of the game data the merge starts from - the usual cause, since a
/// published Vox Populi has no such failure in the game. From a checkout (`developing`), the
/// usual cause is a change in the checkout, so there is no such step. `installed` names the
/// folders of the installed mods by where their files are.
fn failed_lines(
    failed: &[crate::FailedUpdate],
    installed: &[(&Path, &str)],
    stage: Stage,
    developing: bool,
    progress: &ProgressReporter,
) -> Vec<String> {
    let (pack_too, built_on, again) = match stage {
        Stage::Modpack => (
            ", and so does the pack",
            "the pack is built on",
            "build the modpack again",
        ),
        _ => ("", "the check starts from", "try again"),
    };
    failed
        .iter()
        .map(|update| {
            progress.report(stage, format!("{}: {}", update.path.display(), update.detail));
            let file = update.path.file_name().map_or_else(
                || update.path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            let reason = if update.reason.is_empty() {
                String::new()
            } else {
                format!(": {}", update.reason)
            };
            let game = if update.kept_before {
                "The game skips the rest of that file"
            } else {
                "The game leaves out the whole file"
            };
            match &update.owner {
                Some(owner) => format!(
                    "{file} in the mod \"{owner}\" failed{reason}. {game}{pack_too}. If the mod \
                     does not work as it should, untick it or ask its author for an update."
                ),
                None => {
                    let whose = installed
                        .iter()
                        .find(|(root, _)| update.path.starts_with(root))
                        .map_or_else(
                            || "what the launcher installs".to_owned(),
                            |(_, name)| format!("\"{name}\""),
                        );
                    if developing {
                        format!(
                            "{file} in {whose} of the checkout failed{reason}. {game}{pack_too}."
                        )
                    } else {
                        format!(
                            "{file} in {whose} failed{reason}. {game}{pack_too}. That file is not \
                             from a mod you ticked: most often this means the copy of the game \
                             data {built_on} is not clean. Press 'Clear stored data' under 'More \
                             options', 'Storage', then {again}. If the file fails again, it fails \
                             in the game too."
                        )
                    }
                }
            }
        })
        .collect()
}

/// What the DLL the pack runs does to the database at load, for the merge to do first: the
/// Community Patch's, for its number of majors; the game's own, where nothing brings one; and
/// nothing for a player's mod that brings its own DLL, whose doings are not known.
fn pack_post_processing(
    configuration: &InstallConfiguration,
    settled: &Settled<'_>,
) -> Option<crate::DllPostProcessing> {
    match settled.selection.dll_owner {
        Some(DllOwner::CommunityPatch) => Some(crate::DllPostProcessing::community_patch(
            match configuration.forty_three_civs {
                crate::FortyThreeCivs::Enabled => 43,
                crate::FortyThreeCivs::Disabled => 22,
            },
        )),
        Some(DllOwner::Mod(_)) => None,
        None => Some(crate::DllPostProcessing::stock()),
    }
}

/// `A, B and C`, or `A, B and 3 more` past `limit` names.
pub(crate) fn named_list(names: &[&str], limit: usize) -> String {
    if names.len() > limit {
        let more = names.len() - limit;
        return format!("{} and {more} more", names[..limit].join(", "));
    }
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
        None => String::new(),
    }
}

/// Every pair going into the pack that shares a file name, but for two managed mods: sharing a
/// name is how upstream is built, and nothing a player can act on. The `carriers` go in the
/// game's order, their folders by name as Windows sorts them, so of each pair the later is the
/// one whose copy the game uses.
fn overlaps<'a>(carriers: impl Iterator<Item = &'a Carrier<'a>>) -> Vec<Overlap<'a>> {
    let mut carriers: Vec<&Carrier> = carriers.collect();
    carriers.sort_by_cached_key(|carrier| windows_order(Path::new(carrier.folder)));
    let mut found = Vec::new();
    for (index, later) in carriers.iter().enumerate() {
        for earlier in &carriers[..index] {
            if earlier.managed && later.managed {
                continue;
            }
            let files: Vec<&str> = later
                .parts
                .iter()
                .flat_map(|part| part.iter())
                .filter(|(key, _)| earlier.parts.iter().any(|part| part.contains_key(*key)))
                .map(|(_, name)| name.as_str())
                .collect();
            if !files.is_empty() {
                found.push(Overlap {
                    earlier,
                    later,
                    files,
                });
            }
        }
    }
    found
}

/// The cross-mod rules, applied to a whole selection: which of the `ticked` mods the pack can
/// carry whole beside the `managed` set, and what they all add up to.
///
/// Only a mod that is kept counts for the others, so dropping one can drop another that leant
/// on it: repeated until nothing changes. Two mods that each bring what the other plugs into
/// are both kept, because both files will be in the pack. `candidates` are the mods the per-mod
/// rules let through; a ticked mod they refused is not among them and counts for nothing.
///
/// What a mod lacks ([`ModFacts::lacks`]) has one answer, however the mods are ordered: losing
/// a mod can only make others lack more. A clash ([`ModFacts::clash`]) does not - dropping
/// either side settles it - so `ticked` order decides: a mod goes if it clashes with the managed
/// set or an earlier mod, and managed mods always win. Clashes go one at a time, each after
/// what lacks has settled, so a mod that was going anyway takes no neighbour with it and a chain
/// loses only its middle. Every pass drops a mod or returns, so this ends. A second game DLL
/// ([`ModFacts::second_dll`]) is a clash like any other: either side going settles it.
///
/// The offer and the build both go by this, so a pick the offer showed as whole is one the
/// build will carry whole. Another rule would join [`ModFacts`] and [`Selection`], as a lack if
/// it only gets worse as the selection shrinks and otherwise as a clash.
fn settle_selection<'a>(
    candidates: &[(&'a str, &'a ModFacts)],
    ticked: &[String],
    managed: &Selection,
) -> Settled<'a> {
    let mut kept: Vec<(&str, &ModFacts)> = ticked
        .iter()
        .filter_map(|picked| candidates.iter().find(|(name, _)| name == picked))
        .copied()
        .collect();
    let mut dropped = Vec::new();
    loop {
        let mut selection = managed.clone();
        for (name, facts) in &kept {
            selection.add(name, facts);
        }
        let before = kept.len();
        kept.retain(|(name, facts)| match facts.lacks(&selection) {
            Some(reason) => {
                dropped.push((*name, reason));
                false
            }
            None => true,
        });
        if kept.len() != before {
            continue;
        }
        let Some((index, reason)) = first_clash(&kept, managed) else {
            return Settled {
                kept,
                dropped,
                selection,
            };
        };
        let (name, _) = kept.remove(index);
        dropped.push((name, reason));
    }
}

/// The first of `kept` to clash with the managed set or a mod before it.
fn first_clash(kept: &[(&str, &ModFacts)], managed: &Selection) -> Option<(usize, String)> {
    let mut before = managed.clone();
    for (index, (name, facts)) in kept.iter().enumerate() {
        if let Some(reason) = facts.clash(name, &before) {
            return Some((index, reason));
        }
        before.add(name, facts);
    }
    None
}

/// A mod's `.modinfo`, as [`modinfo::activation_order`] sees it.
fn activated_of(text: &str) -> modinfo::Activated {
    modinfo::Activated {
        ids: modinfo::mod_id(text)
            .map(|id| id.to_ascii_lowercase())
            .into_iter()
            .collect(),
        after: modinfo::loads_after(text),
    }
}

/// Why a folder in MODS cannot be baked into a Modpack.
enum Unbakeable {
    /// Not a mod to show the player at all: a folder with no `.modinfo`, or the Modpack Maker.
    NotOffered(String),
    /// A mod the pack cannot carry whole.
    Refused(String),
}

impl Unbakeable {
    fn reason(&self) -> &str {
        match self {
            Self::NotOffered(reason) | Self::Refused(reason) => reason,
        }
    }
}

/// The mod roots inside one of the player's MODS folders and what the cross-mod rules need
/// of them, if every one of them passes the per-mod rules; otherwise why not. The offer and
/// the build both go by this, so what the picker shows is exactly what the build can deliver.
fn bakeable_mod_roots(folder: &Path) -> Result<(Vec<PathBuf>, ModFacts), Unbakeable> {
    let roots =
        modinfo::mod_roots(folder).map_err(|error| Unbakeable::Refused(error.user_message()))?;
    if roots.is_empty() {
        return Err(Unbakeable::NotOffered("it holds no .modinfo".to_owned()));
    }
    let mut facts = ModFacts::default();
    for root in &roots {
        let root_facts = why_not_bakeable(root)?;
        for file in root_facts.brings {
            if !facts.brings.contains(&file) {
                facts.brings.push(file);
            }
        }
        facts.plugs_into.extend(root_facts.plugs_into);
        facts.ids.extend(root_facts.ids);
        facts.needs.extend(root_facts.needs);
        facts.after.extend(root_facts.after);
        facts.blocks.extend(root_facts.blocks);
        facts.files.extend(root_facts.files);
    }
    // Over the whole folder, because that is what gets staged. Which DLL can load depends on
    // the rest of the selection; several in one mod is no choice the installer could make.
    let mut dlls = Vec::new();
    find_files_named(folder, &[BUILT_DLL_FILE_NAME], &mut dlls)
        .map_err(|error| Unbakeable::Refused(error.user_message()))?;
    // The 64-bit patch's proxy among a DLL mod's programs has the game DLL's name, and is not one.
    dlls.retain(|dll| {
        !dll.components().any(|part| {
            part.as_os_str()
                .eq_ignore_ascii_case(crate::dll_mods::DLL_SOURCE_FOLDER)
        })
    });
    if dlls.len() > 1 {
        return Err(Unbakeable::Refused(
            "it carries more than one copy of the game core DLL, and only one can load".to_owned(),
        ));
    }
    facts.dll = dlls
        .first()
        .and_then(|dll| dll.strip_prefix(folder).ok())
        .map(Path::to_path_buf);
    Ok((roots, facts))
}

/// The per-mod rules for one mod root: why it cannot be baked in whole, if it cannot, and
/// otherwise what the cross-mod rules need of it. A Modpack has no Mods menu: only the
/// database updates and the UI addins the pack hooks reach the game, so a mod asking for
/// anything else would arrive partly.
///
/// "Whole" means everything the game would run with the mod activated. A file the `.modinfo`
/// names that the mod does not carry is not part of that - the game skips it and runs the rest
/// (ADR-0013) - so it is no reason here; the build says which in the log.
///
/// Whether a hook's target or a dependency will be in the pack is not decided here: that
/// depends on the rest of the selection ([`settle_selection`]).
///
/// The reasons are shown to the player beside the mod, so they are in a player's words.
fn why_not_bakeable(root: &Path) -> Result<ModFacts, Unbakeable> {
    use Unbakeable::{NotOffered, Refused};
    let modinfo = match modinfo::find(root) {
        Ok(Some(modinfo)) => modinfo,
        Ok(None) => return Err(NotOffered("it holds no .modinfo".to_owned())),
        Err(error) => return Err(Refused(error.user_message())),
    };
    let Ok(text) = std::fs::read_to_string(&modinfo) else {
        return Err(Refused("its .modinfo file cannot be read".to_owned()));
    };
    let id = modinfo::mod_id(&text).map(|id| id.to_ascii_lowercase());
    if id.as_deref() == Some(MODPACK_MAKER_ID) {
        return Err(NotOffered("it is the in-game Modpack Maker".to_owned()));
    }
    if let Some(action) = modinfo::activation_actions(&text)
        .into_iter()
        .find(|action| action != "UpdateDatabase")
    {
        return Err(Refused(format!(
            "it needs the Mods menu to run its {action} step when it is activated"
        )));
    }
    // A file the modinfo names but the mod lacks is no reason: the game skips it - a database
    // update, a `<File>`, an entry point - and runs the rest, and so does the pack (ADR-0013).
    let carries = |relative: &str| modinfo::resolve_case_insensitive(root, relative).is_some();
    let brought = brought_ui_files();
    let mut facts = ModFacts {
        ids: id
            .into_iter()
            .map(|id| (id, modinfo::mod_version(&text)))
            .collect(),
        needs: modinfo::dependencies(&text)
            .into_iter()
            .map(|named| (named.id, named.title))
            .collect(),
        after: modinfo::loads_after(&text),
        blocks: modinfo::blocks(&text),
        ..ModFacts::default()
    };
    for point in modinfo::entry_points(&text) {
        // Pointing at nothing, it does nothing in the game either, whatever its type.
        if !carries(&point.file) || point.addin_type.eq_ignore_ascii_case(MAP_SCRIPT_ADDIN) {
            continue;
        }
        let Some((ui_file, _)) = UI_ENTRY_FILES
            .iter()
            .find(|(_, addin_type)| addin_type.eq_ignore_ascii_case(&point.addin_type))
        else {
            return Err(Refused(format!(
                "part of it ({}) only runs when the mod is activated in the Mods menu",
                point.file
            )));
        };
        // InGame, CityView and LeaderHeadRoot come from the game; the other entry files
        // exist in a Modpack only if something in it brings them.
        if brought.contains(ui_file) {
            facts.plugs_into.push((point.file.clone(), ui_file));
        }
    }
    let not_imported = NotImported::by(root, &text);
    facts.brings = ui_files_brought_by(root, &not_imported, &brought);
    add_shadowing_files(root, Some(&not_imported), &mut facts.files);
    Ok(facts)
}

/// Keep a line in the log naming the files a picked mod's `.modinfo` lists but the mod does not
/// carry. Not a refusal - the game skips them, and so does the pack (ADR-0013) - but the first
/// thing worth knowing when a baked-in mod seems to be missing something.
fn say_what_the_mod_lacks(name: &str, root: &Path, progress: &ProgressReporter) {
    let Ok(Some(modinfo)) = modinfo::find(root) else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(&modinfo) else {
        return;
    };
    let mut seen = BTreeSet::new();
    let lacked: Vec<String> = modinfo::listed_files(&text)
        .into_iter()
        .chain(modinfo::update_database_entries(&text))
        .chain(
            modinfo::entry_points(&text)
                .into_iter()
                .map(|point| point.file),
        )
        .filter(|relative| seen.insert(relative.replace('\\', "/").to_ascii_lowercase()))
        .filter(|relative| modinfo::resolve_case_insensitive(root, relative).is_none())
        .collect();
    if lacked.is_empty() {
        return;
    }
    progress.heads_up(
        Stage::Modpack,
        format!(
            "The .modinfo of {name} lists {} file(s) that the mod does not have. The game skips \
             them, and so does the modpack: {}",
            lacked.len(),
            modinfo::first_few(&lacked, 5)
        ),
    );
}

/// Which of `wanted` (canonical names) are somewhere under `dir` (respecting top-level
/// `selection` and standard exclusions) in a form that takes hooks.
fn ui_files_brought_by_selected(
    dir: &Path,
    selection: &crate::plan::SourceSelection,
    not_imported: Option<&NotImported>,
    wanted: &[&'static str],
) -> Vec<&'static str> {
    let mut found = Vec::new();
    if find_files_named_selected(dir, selection, wanted, &mut found).is_err() {
        return Vec::new();
    }
    if let Some(not_imported) = not_imported {
        found.retain(|path| !not_imported.has(path));
    }
    wanted
        .iter()
        .copied()
        .filter(|name| {
            found.iter().any(|path| {
                path.file_name()
                    .and_then(|file| file.to_str())
                    .is_some_and(|file| file.eq_ignore_ascii_case(name))
                    && std::fs::read(path)
                        .is_ok_and(|bytes| consumes_hooks(name, &String::from_utf8_lossy(&bytes)))
            })
        })
        .collect()
}

/// Which of `wanted` (canonical names) are somewhere under `dir` in a form that takes hooks,
/// matched the way the pack copies them into `UI/`: at any depth, ignoring case, imported.
fn ui_files_brought_by(
    dir: &Path,
    not_imported: &NotImported,
    wanted: &[&'static str],
) -> Vec<&'static str> {
    ui_files_brought_by_selected(
        dir,
        &crate::plan::SourceSelection::Everything,
        Some(not_imported),
        wanted,
    )
}

/// The sentence for a pick the build cannot carry whole. The game is untouched when it is
/// said: every pick is checked before anything is staged for Sync.
fn not_bakeable(name: &str, from: &Path, reason: &str) -> InstallError {
    InstallError::UnsupportedConfiguration {
        message: format!(
            "The mod \"{name}\" cannot be built into the modpack: {reason}. Untick it and try \
             again. The game is unchanged."
        ),
        detail: format!("extra mod not bakeable at {}: {reason}", from.display()),
    }
}

/// Is this folder name one of the Claimed Folders, under any of its spellings?
/// The name the in-game Modpack Maker gives the pack it builds.
const MODPACK_MAKER_PACK: &str = "MP_MODSPACK";

/// How deep a pack's game core DLL is looked for: at its top, or inside the mod folder that
/// brought it (`Mods/(1) Community Patch`).
const PACK_DLL_DEPTH: usize = 3;

/// The packs in the game's DLC folder that are not the installer's and bring a game core DLL:
/// a modpack built by something else - the Modpack Maker's `MP_MODSPACK`, another project's -
/// by folder name, sorted.
///
/// The game loads such a pack at every start, under whatever is installed here. Vox Populi
/// through the Mods menu on top of a pack that already holds it loads its data twice - every
/// civilization's unique building listed twice, every adjusted number adjusted twice - and a
/// second pack beside the installer's does the same. They are not Claimed, so never removed:
/// the page says they are there (owner, 2026-11-30, after a pack of another project's made
/// Rome show two of one building).
pub fn other_packs(folders: &GameFolders) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(&folders.dlc) else {
        return Vec::new();
    };
    let mut packs: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| !is_claimed_name(name))
        // Brave New World's own folder is where the game keeps the DLL every pack replaces.
        .filter(|name| !name.eq_ignore_ascii_case(GAMES_OWN_DLL_FOLDER))
        .filter(|name| {
            name.eq_ignore_ascii_case(MODPACK_MAKER_PACK)
                || holds_a_game_dll(&folders.dlc.join(name), PACK_DLL_DEPTH)
        })
        .collect();
    packs.sort_unstable();
    packs
}

/// The game's own DLC folder that holds its game core DLL: Brave New World's. Not a pack
/// (2026-11-30: it was named as one on every real game, which the test's game did not have).
const GAMES_OWN_DLL_FOLDER: &str = "Expansion2";

fn holds_a_game_dll(folder: &Path, depth: usize) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            depth > 1 && holds_a_game_dll(&path, depth - 1)
        } else {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(BUILT_DLL_FILE_NAME))
        }
    })
}

pub(crate) fn is_claimed_name(name: &str) -> bool {
    ClaimedFolder::ALL.iter().any(|folder| {
        folder
            .folder_names()
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    })
}

/// The game cache files a Modpack build starts from, and the snapshot they are kept under
/// in the App Data Store. Snapshotted because the caches do not survive: Sync clears the
/// game's cache folder, and once a Modpack is deployed every later launch rebuilds the
/// caches with the Modpack already applied - only a copy taken while they were pristine
/// lets a second Modpack build (an upgrade) run without asking the player to undo anything.
const GAMEPLAY_BASE_FILE_NAME: &str = "Civ5DebugDatabase.db";
const TEXT_BASE_FILE_NAME: &str = "Localization-Merged.db";

/// What [`assemble`] leaves in the App Data Store for Sync to deploy.
pub(crate) struct AssembledModpack {
    /// The pack itself, deployed as the `VP_MODPACK` Claimed Folder.
    pub(crate) stage: PathBuf,
    /// The map scripts deployed to `Maps/VP_MODPACK` - possibly none.
    pub(crate) map_scripts: PathBuf,
    /// The Text file their scan-time strings go into, if they look any up.
    pub(crate) map_script_text: Option<String>,
    /// What the Database Validation found that the mods brought.
    pub(crate) validation: Vec<String>,
    /// Which of the player's mods brought it, and which left out would add what is missing.
    pub(crate) causes: Vec<String>,
    /// Two of the player's mods changing the same values, a sentence for each two.
    pub(crate) overwritten: Vec<String>,
    /// Each database file that failed, a sentence each (ADR-0046).
    pub(crate) failed: Vec<String>,
}

/// What a Modpack takes from the Installation Source. None of it for a Flavor that takes
/// nothing from there: the pack is then the player's own mods alone, on the bare game.
pub(crate) struct PackSource<'a> {
    /// [`crate::Core`]'s resolve of the plan's deployments against the source - the same list Sync
    /// uses, so what lands inside the Modpack is exactly what a Mods-mode Deployment would have
    /// put in MODS.
    pub(crate) resolved: &'a crate::plan::Resolved,
    /// The managed mods' `.modinfo` files as deployed - completed from their `.civ5proj` where
    /// needed (ADR-0014) - written over each copy before anything reads it.
    pub(crate) modinfos: &'a [ManagedModinfo],
    /// The DLL that goes into `(1)`.
    pub(crate) dll: &'a Path,
}

/// Assemble the complete Modpack in the App Data Store, ready for Sync to deploy.
/// Where assembling stops for a player who cancelled the install: between its steps, with
/// only the staged pack in the App Data Store half made - which the next run starts over.
fn cancel_point(progress: &ProgressReporter) -> Result<(), InstallError> {
    if progress.is_cancelled() {
        Err(InstallError::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) fn assemble(
    plan: &Plan,
    source: Option<PackSource<'_>>,
    work_dir: &Path,
    assembler: &dyn ModpackAssembler,
    progress: &ProgressReporter,
) -> Result<AssembledModpack, InstallError> {
    let (gameplay_base, text_base) =
        ensure_base_snapshot(work_dir, &plan.folders, assembler, Stage::Modpack, progress)?;

    cancel_point(progress)?;
    progress.report(Stage::Modpack, "Assembling the Modpack.");

    let (resolved, modinfos) = source.as_ref().map_or((&[][..], &[][..]), |source| {
        (&source.resolved.folders[..], source.modinfos)
    });
    let packed_managed: Vec<&crate::plan::ResolvedFolder> = resolved
        .iter()
        .filter(|folder| !plan.deploys_directly(&folder.deployment))
        .collect();

    // Validate every extra-mod pick before doing any heavy file work or database merging.
    let mut picks = Vec::new();
    for name in &plan.configuration.extra_mods {
        if is_claimed_name(name) {
            progress.report(
                Stage::Modpack,
                format!("Skipped \"{name}\": it is already part of the install."),
            );
            continue;
        }
        let from = plan.folders.mods.join(name);
        if !from.is_dir() {
            return Err(InstallError::UnsupportedConfiguration {
                message: format!(
                    "The mod \"{name}\" is no longer in the MODS folder. Untick it, or put \
                     it back and try again. The game is unchanged."
                ),
                detail: format!("extra mod missing at {}", from.display()),
            });
        }
        let (roots, facts) = bakeable_mod_roots(&from)
            .map_err(|unbakeable| not_bakeable(name, &from, unbakeable.reason()))?;
        picks.push((name, from, roots, facts));
    }
    let managed = Selection::from_managed_sources(plan, resolved, modinfos)?;
    let candidates: Vec<(&str, &ModFacts)> = picks
        .iter()
        .map(|(name, _, _, facts)| (name.as_str(), facts))
        .collect();
    let settled = settle_selection(&candidates, &plan.configuration.extra_mods, &managed);
    for (name, from, _, _) in &picks {
        if let Some(reason) = settled.reason_dropped(name) {
            return Err(not_bakeable(name, from, reason));
        }
    }
    // Settled here, while the selection is: which DLL the pack runs decides it.
    let post_processing = pack_post_processing(&plan.configuration, &settled);

    // Check file-name overlaps only when the player actually picked extra mods, and only
    // open managed XML files whose bare name actually appears in a picked mod.
    let kept_carriers = settled.carriers();
    if !kept_carriers.is_empty() {
        let wanted_names: BTreeSet<&str> = kept_carriers
            .iter()
            .flat_map(|c| c.parts.iter())
            .flat_map(|part| part.keys())
            .map(String::as_str)
            .collect();
        let managed_files: Vec<(&str, ShadowingFiles)> = packed_managed
            .iter()
            .map(|folder| {
                let mut files = ShadowingFiles::new();
                add_shadowing_files_filtered(
                    &folder.from,
                    &folder.deployment.selection,
                    Some(&wanted_names),
                    None,
                    &mut files,
                );
                (folder.deployment.claimed.folder_name(), files)
            })
            .collect();
        let managed_carriers: Vec<Carrier> = managed_files
            .iter()
            .map(|(folder, files)| Carrier {
                name: without_load_order(folder),
                folder,
                managed: true,
                parts: vec![files],
            })
            .collect();
        for overlap in overlaps(managed_carriers.iter().chain(&kept_carriers)) {
            progress.heads_up(Stage::Modpack, overlap.log_line());
        }
    }

    // Gather in-memory modinfo texts once for blocked-DLC detection, map-script staging,
    // and database-update collection directly from the source trees - so the database merge
    // can start immediately while heavy file staging runs concurrently.
    struct ModMeta {
        source_root: PathBuf,
        staged_root: PathBuf,
        mod_name: String,
        owner: Option<String>,
        selection: crate::plan::SourceSelection,
        modinfo_text: Option<String>,
    }

    let stage = work_dir.join("modpack-stage");
    let mods_dir = stage.join("Mods");
    let mut all_mods: Vec<ModMeta> = Vec::new();
    for folder in &packed_managed {
        let modinfo_text = match modinfos
            .iter()
            .find(|m| m.claimed == folder.deployment.claimed)
        {
            Some(m) => Some(m.text.clone()),
            None => match modinfo::find(&folder.from)? {
                Some(path)
                    if path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| folder.deployment.selection.admits(n)) =>
                {
                    Some(read_file(&path)?)
                }
                _ => None,
            },
        };
        let folder_name = folder.deployment.claimed.folder_name();
        all_mods.push(ModMeta {
            source_root: folder.from.clone(),
            staged_root: mods_dir.join(folder_name),
            mod_name: folder_name.to_owned(),
            owner: None,
            selection: folder.deployment.selection.clone(),
            modinfo_text,
        });
    }
    for (name, from, roots, _) in &picks {
        for root in roots {
            say_what_the_mod_lacks(name, root, progress);
            let inner = root.strip_prefix(from).unwrap_or(Path::new(""));
            let staged_root = mods_dir.join(name).join(inner);
            let modinfo_text = match modinfo::find(root)? {
                Some(path) => Some(read_file(&path)?),
                None => None,
            };
            let mod_name = staged_root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            all_mods.push(ModMeta {
                source_root: root.clone(),
                staged_root,
                mod_name,
                owner: Some((*name).clone()),
                selection: crate::plan::SourceSelection::Everything,
                modinfo_text,
            });
        }
    }
    // The game's order (ADR-0042): every mod's folder by name, as Windows sorts it - the
    // order of the rows after a cleared cache, and from every Launch (ADR-0019). Of two files
    // the game finds by name, the later mod's is used; the database updates start from this
    // order too, each mod moved after the ones it names.
    all_mods.sort_by_cached_key(|m| {
        windows_order(m.staged_root.strip_prefix(&mods_dir).unwrap_or(&m.staged_root))
    });

    let blocked = crate::blocked_dlc::blocked_by(
        all_mods
            .iter()
            .filter_map(|m| m.modinfo_text.as_deref()),
        &plan.folders.dlc,
    );
    say_blocked_dlc(&blocked, Stage::Modpack, progress);
    let map_packs = crate::blocked_dlc::map_pack_data(&plan.folders.dlc, &blocked);
    let left_loaded: Vec<String> = map_packs
        .iter()
        .filter_map(|file| file.file_name().and_then(|name| name.to_str()).map(str::to_owned))
        .collect();
    if !map_packs.is_empty() {
        progress.report(
            Stage::Modpack,
            "The map packs stay beside the modpack as they are, and their maps are left out \
             of its data, so players with other map packs build the same modpack.",
        );
    }

    let map_scripts = work_dir.join("modpack-maps");
    let map_sources: Vec<(&Path, Option<&str>, &crate::plan::SourceSelection)> = all_mods
        .iter()
        .map(|m| (m.source_root.as_path(), m.modinfo_text.as_deref(), &m.selection))
        .collect();
    let staged_scripts =
        stage_map_scripts_from_sources(&map_scripts, &map_sources, &plan.folders, progress)?;

    // Collect database updates directly from source trees in exact activation order.
    let mut updates: Vec<PathBuf> = match &source {
        Some(source) => source
            .resolved
            .files
            .iter()
            .map(|(_, from)| from.clone())
            .collect(),
        None => Vec::new(),
    };
    let mut owners: Vec<Option<String>> = vec![None; updates.len()];
    let activated: Vec<modinfo::Activated> = all_mods
        .iter()
        .map(|m| activated_of(m.modinfo_text.as_deref().unwrap_or("")))
        .collect();
    for at in modinfo::activation_order(&activated) {
        let m = &all_mods[at];
        if let Some(text) = &m.modinfo_text {
            let deployed = |relative: &Path| is_deployed(&m.selection, relative);
            database_updates_of(
                &m.source_root,
                text,
                &m.mod_name,
                &deployed,
                Stage::Modpack,
                &mut updates,
                progress,
            );
        }
        owners.resize(updates.len(), m.owner.clone());
    }

    // Prepare the stage root and `Override/` directory before spawning concurrent work so
    // `merge_and_dump` can write its dumps and audio overrides without racing `stage_overrides`.
    tree::create_dir_all(&stage)?;
    prune_stage_top_level(&stage)?;
    let overrides_dir = stage.join("Override");
    tree::create_dir_all(&overrides_dir)?;
    for audio_file in [
        "AudioDefinesExpansion1.xml",
        "Audio2DScriptsExpansion1.xml",
        "Audio3DScriptsExpansion1.xml",
    ] {
        tree::remove_file_if_present(&overrides_dir.join(audio_file))?;
    }

    progress.report(
        Stage::Modpack,
        format!(
            "Merging {} database updates into the game data.",
            updates.len()
        ),
    );
    let job = ModpackDatabaseJob {
        gameplay_base,
        text_base,
        updates,
        gameplay_dump: overrides_dir.join(GAMEPLAY_DUMP_FILE_NAME),
        text_dump: overrides_dir.join(TEXT_DUMP_FILE_NAME),
        scratch_dir: work_dir.join("modpack-scratch"),
        kept: Some(work_dir.join("modpack-kept")),
        text_tags: text_tags_in(&staged_scripts)?,
        owners,
        withdrawn: blocked.withdrawn.iter().chain(&map_packs).cloned().collect(),
        post_processing,
        stage: Stage::Modpack,
        audio: Some(crate::AudioOverrides {
            game_files: plan.folders.dlc.join("Expansion").join("Sounds").join("XML"),
            out_dir: overrides_dir.clone(),
        }),
    };

    let staged_mods: Vec<PathBuf> = all_mods.iter().map(|m| m.staged_root.clone()).collect();
    let built_dll = source.as_ref().map(|source| source.dll);

    // Run heavy file staging (syncing Mods/, UI/, and scanning Assets/ for Override/) in
    // parallel with the database merge + validation + XML dumps.
    let (merge_result, stage_result) = std::thread::scope(|scope| {
        let stage_handle = scope.spawn(|| -> Result<(), InstallError> {
            // Sync Mods/ and scan Assets/ for Override/ concurrently with each other too.
            let (mods_res, overrides_res) = std::thread::scope(|inner| {
                let ov_handle = inner.spawn(|| {
                    stage_overrides_parallel(&stage, &plan.folders, &blocked.emptied, &left_loaded)
                });
                let mods_res = (|| -> Result<(), InstallError> {
                    tree::create_dir_all(&mods_dir)?;
                    let mut keep_folders: BTreeSet<String> = BTreeSet::new();
                    for folder in &packed_managed {
                        keep_folders.insert(folder.deployment.claimed.folder_name().to_owned());
                    }
                    for (name, _, _, _) in &picks {
                        keep_folders.insert((*name).clone());
                    }
                    prune_stale_children(&mods_dir, &keep_folders)?;

                    for folder in &packed_managed {
                        let destination = mods_dir.join(folder.deployment.claimed.folder_name());
                        tree::copy_selected(
                            &folder.from,
                            &destination,
                            &folder.deployment.selection,
                        )?;
                        crate::completion::write_completed(
                            modinfos,
                            folder.deployment.claimed,
                            &destination,
                        )?;
                    }
                    for (name, from, _, facts) in &picks {
                        let destination = mods_dir.join(name);
                        tree::copy_selected(
                            from,
                            &destination,
                            &crate::plan::SourceSelection::Everything,
                        )?;
                        if let Some(dll) = &facts.dll {
                            let packed = destination.join(dll);
                            if let Some(parent) = packed.parent() {
                                tree::create_dir_all(parent)?;
                            }
                            tree::copy_file(&from.join(dll), &packed)?;
                        }
                        progress.report(Stage::Modpack, format!("Added {name} to the modpack."));
                        cancel_point(progress)?;
                    }
                    if let Some(built_dll) = built_dll {
                        let dll_home =
                            mods_dir.join(ClaimedFolder::CommunityPatch.folder_name());
                        tree::create_dir_all(&dll_home)?;
                        tree::copy_file(built_dll, &dll_home.join(BUILT_DLL_FILE_NAME))?;
                    }
                    stage_ui(&stage, &staged_mods, &plan.folders, progress)?;
                    let picked: Vec<PathBuf> =
                        picks.iter().map(|(name, _, _, _)| mods_dir.join(name)).collect();
                    stage_front_end(&stage, &picked, &plan.folders, progress)?;
                    leave_out_replaced_copies(&staged_mods, progress)
                })();
                let ov_res = ov_handle.join().unwrap_or_else(|_| {
                    Err(InstallError::Deployment {
                        action: "stage overrides",
                        path: overrides_dir.clone(),
                        cause: std::io::Error::other("override staging thread panicked"),
                    })
                });
                (mods_res, ov_res)
            });
            mods_res?;
            overrides_res
        });

        let merge_result = assembler
            .merge_and_dump(&job, progress)
            .map_err(InstallError::Modpack);
        let stage_result = stage_handle.join().unwrap_or_else(|_| {
            Err(InstallError::Deployment {
                action: "stage modpack",
                path: stage.clone(),
                cause: std::io::Error::other("file staging thread panicked"),
            })
        });
        (merge_result, stage_result)
    });

    stage_result?;
    let merged = merge_result?;
    let installed: Vec<(&Path, &str)> = all_mods
        .iter()
        .filter(|m| m.owner.is_none())
        .map(|m| (m.source_root.as_path(), m.mod_name.as_str()))
        .collect();
    let developing = matches!(
        plan.configuration.source,
        crate::InstallationSource::LocalRepo { .. }
    );
    let failed = failed_lines(&merged.failed, &installed, Stage::Modpack, developing, progress);
    for line in &failed {
        progress.heads_up(Stage::Modpack, line.clone());
    }
    let causes = crate::validation_causes::causes(
        &merged.validation,
        &merged.written_by,
        crate::validation_causes::Selected::Pack,
        &plan.folders.mods,
        &plan.configuration.extra_mods,
    );
    report_validation(Stage::Modpack, &merged.validation, &causes, progress);
    let overwritten = overwritten_lines(&merged.overwritten, true);
    for line in &overwritten {
        progress.heads_up(Stage::Modpack, line.clone());
    }
    let validation = merged.validation;
    let added_texts = merged.added_texts;

    progress.report(Stage::Modpack, "Modpack assembled.");
    Ok(AssembledModpack {
        stage,
        map_scripts,
        map_script_text: (!added_texts.is_empty()).then(|| map_script_text(&added_texts)),
        validation,
        causes,
        overwritten,
        failed,
    })
}

fn prune_stage_top_level(stage: &Path) -> Result<(), InstallError> {
    let keep: BTreeSet<String> = [CIV5PKG_FILE_NAME, "Mods", "UI", FRONT_END_FOLDER, "Override"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    prune_stale_children(stage, &keep)
}

fn prune_stale_children(dir: &Path, keep: &BTreeSet<String>) -> Result<(), InstallError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(cause) => {
            return Err(InstallError::Deployment {
                action: "read directory",
                path: dir.to_path_buf(),
                cause,
            });
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let keep_entry = name.to_str().is_some_and(|n| keep.contains(n));
        if !keep_entry {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                tree::remove_if_present(&path)?;
            } else {
                tree::remove_file_if_present(&path)?;
            }
        }
    }
    Ok(())
}

fn write_file_if_changed(path: &Path, bytes: &[u8]) -> Result<(), InstallError> {
    if std::fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Ok(());
    }
    tree::write_file(path, bytes)
}

/// The Database Validation of a Mods Deployment from a Local Repo (ticket 23).
///
/// A Mods Deployment builds no database - the game does, when the mods are activated - so a
/// broken reference would first show in the game, as a raw `TXT_KEY_`. For a developer's
/// checkout that is too late: it is how upstream found the Master Shipwright's text missing
/// at release time. So the merge a Modpack would run is run here, of exactly the files this
/// Deployment puts in MODS (completed modinfos, selections and exclusions included), and kept
/// only for what the game's own check would find.
///
/// Never a reason to stop: the game loads the data all the same. Whatever keeps the check
/// from running is said, and the Deployment goes on. Returns what it found.
///
/// The player's mods ticked for the Mods menu (`extra_mods`, outside a pack) are merged on
/// top, as the game loads them beside the install: what they break is found too, and values
/// two of them both change. Returns the findings and those values' sentences.
pub(crate) fn check_mods_deployment(
    plan: &Plan,
    source: &PackSource<'_>,
    work_dir: &Path,
    assembler: &dyn ModpackAssembler,
    progress: &ProgressReporter,
) -> CheckedMods {
    match check_data(
        plan,
        source.resolved,
        source.modinfos,
        &plan.configuration.extra_mods,
        work_dir,
        assembler,
        progress,
    ) {
        Ok(checked) => {
            let overwritten = overwritten_lines(&checked.overwritten, false);
            for line in &overwritten {
                progress.heads_up(Stage::Check, line.clone());
            }
            CheckedMods {
                validation: checked.lines,
                causes: checked.causes,
                overwritten,
                failed: checked.failed,
            }
        }
        Err(skipped) => {
            progress.heads_up(Stage::Check, skipped);
            CheckedMods::default()
        }
    }
}

/// What the check of a Mods Deployment found, for the install's outcome.
#[derive(Debug, Default)]
pub(crate) struct CheckedMods {
    /// The Database Validation's lines, in the game's words.
    pub(crate) validation: Vec<String>,
    /// Which ticked mods brought them, and which not ticked would add what is missing.
    pub(crate) causes: Vec<String>,
    /// Two ticked mods changing the same values, a sentence for each two.
    pub(crate) overwritten: Vec<String>,
    /// Each database file that failed, a sentence each (ADR-0046).
    pub(crate) failed: Vec<String>,
}

/// What the data check merged and what the game's own check found in it.
pub(crate) struct DataChecked {
    /// The findings, in the game's words: what the mods brought.
    pub(crate) lines: Vec<String>,
    /// Which of the `players` mods brought them, and which left out would add what is missing.
    pub(crate) causes: Vec<String>,
    /// Every file the merge read, in the order it read them.
    pub(crate) updates: Vec<PathBuf>,
    /// Values two of the player's mods both change.
    pub(crate) overwritten: Vec<crate::OverwrittenValue>,
    /// Each database file that failed, a sentence each, said in the log already (ADR-0046).
    pub(crate) failed: Vec<String>,
}

/// Merge what a Mods Deployment of `resolved` puts in MODS onto the game's own data - and the
/// `players` MODS folders after it, the player's mods ticked beside it - run the game's check
/// on it, report the findings, and throw the merge away. `Err` is the sentence saying why the
/// check did not run.
pub(crate) fn check_data(
    plan: &Plan,
    resolved: &crate::plan::Resolved,
    modinfos: &[ManagedModinfo],
    players: &[String],
    work_dir: &Path,
    assembler: &dyn ModpackAssembler,
    progress: &ProgressReporter,
) -> Result<DataChecked, String> {
    let scratch = work_dir.join("data-check");
    let checked = run_data_check(
        plan, resolved, modinfos, players, &scratch, work_dir, assembler, progress,
    );
    // Hundreds of megabytes of working copies, of no use once read. A failure to remove them
    // is no reason to fail the install: the next check replaces them.
    let _ = tree::remove_if_present(&scratch);
    match checked {
        Ok(checked) => {
            for line in &checked.failed {
                progress.heads_up(Stage::Check, line.clone());
            }
            report_validation(Stage::Check, &checked.lines, &checked.causes, progress);
            Ok(checked)
        }
        Err(InstallError::ModpackBaseUnavailable { .. }) => Err(
            "Skipped the database check: it needs a fresh copy of the game data first. \
             Start Civilization V without mods, quit at the main menu, and try again."
                .to_owned(),
        ),
        Err(error) => Err(format!(
            "Skipped the database check: {} ({})",
            error.user_message(),
            error.log_detail()
        )),
    }
}

#[expect(clippy::too_many_arguments, reason = "the data check's inputs, each its own")]
fn run_data_check(
    plan: &Plan,
    resolved: &crate::plan::Resolved,
    modinfos: &[ManagedModinfo],
    players: &[String],
    scratch: &Path,
    work_dir: &Path,
    assembler: &dyn ModpackAssembler,
    progress: &ProgressReporter,
) -> Result<DataChecked, InstallError> {
    // A Modpack in the game also means no base can be taken. Its wording is about building
    // one; for the check, it is one more case of the base being unavailable.
    let (gameplay_base, text_base) =
        ensure_base_snapshot(work_dir, &plan.folders, assembler, Stage::Check, progress).map_err(
            |error| match error {
                InstallError::ModpackInTheWay { detail } => {
                    InstallError::ModpackBaseUnavailable { detail }
                }
                other => other,
            },
        )?;
    // The Text Folder's files first, as the game loads them before any mod - and as
    // `assemble` does.
    let mut updates: Vec<PathBuf> = resolved
        .files
        .iter()
        .map(|(_, from)| from.clone())
        .collect();
    // Every mod the game will activate: the managed ones the configuration deploys, with the
    // parts of them it takes, and the player's ticked mods, each named for the value check -
    // every mod in each folder, as the Mods menu lists every one; a folder since removed is no
    // longer ticked anywhere.
    struct Active<'a> {
        /// Its folder in MODS, down to its modinfo's.
        folder: PathBuf,
        root: PathBuf,
        text: String,
        name: &'a str,
        player: bool,
        selection: Option<&'a crate::plan::SourceSelection>,
    }
    let mut active: Vec<Active> = Vec::new();
    for crate::plan::ResolvedFolder { deployment, from } in &resolved.folders {
        if let Some(modinfo) = modinfos
            .iter()
            .find(|modinfo| modinfo.claimed == deployment.claimed)
        {
            active.push(Active {
                folder: PathBuf::from(deployment.claimed.folder_name()),
                root: from.clone(),
                text: modinfo.text.clone(),
                name: deployment.claimed.folder_name(),
                player: false,
                selection: Some(&deployment.selection),
            });
        }
    }
    for name in players {
        if is_claimed_name(name) {
            continue;
        }
        let mut found = Vec::new();
        find_modinfos(&plan.folders.mods.join(name), &mut found);
        for modinfo in found {
            let (Some(root), Ok(text)) = (modinfo.parent(), std::fs::read_to_string(&modinfo))
            else {
                continue;
            };
            active.push(Active {
                folder: root.strip_prefix(&plan.folders.mods).unwrap_or(root).to_path_buf(),
                root: root.to_path_buf(),
                text,
                name,
                player: true,
                selection: None,
            });
        }
    }
    // In the game's order, as `assemble` takes it (ADR-0042): every folder by name as Windows
    // sorts it, each mod after the ones it names.
    active.sort_by_cached_key(|mod_| windows_order(&mod_.folder));
    let activated: Vec<modinfo::Activated> =
        active.iter().map(|mod_| activated_of(&mod_.text)).collect();
    let mut owners: Vec<Option<String>> = vec![None; updates.len()];
    // Every modinfo the game will activate, for the DLC they block (ADR-0039).
    let mut active_modinfos: Vec<String> = Vec::new();
    for at in modinfo::activation_order(&activated) {
        let mod_ = &active[at];
        active_modinfos.push(mod_.text.clone());
        // What `tree::copy_selected` would copy: a top-level entry the selection admits, and
        // no part of the path among the standard exclusions.
        let deployed = |relative: &Path| {
            let mut parts = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy());
            mod_.selection.is_none_or(|selection| {
                parts.next().is_some_and(|top| selection.admits(&top) && !tree::is_excluded(&top))
            }) && parts.all(|part| !tree::is_excluded(&part))
        };
        database_updates_of(
            &mod_.root,
            &mod_.text,
            mod_.name,
            &deployed,
            Stage::Check,
            &mut updates,
            progress,
        );
        owners.resize(updates.len(), mod_.player.then(|| mod_.name.to_owned()));
    }
    let blocked = crate::blocked_dlc::blocked_by(
        active_modinfos.iter().map(String::as_str),
        &plan.folders.dlc,
    );
    say_blocked_dlc(&blocked, Stage::Check, progress);
    progress.report(
        Stage::Check,
        format!(
            "Merging {} database updates to check the data of this install, as the game does.",
            updates.len()
        ),
    );
    let job = ModpackDatabaseJob {
        gameplay_base,
        text_base,
        updates: updates.clone(),
        gameplay_dump: scratch.join(GAMEPLAY_DUMP_FILE_NAME),
        text_dump: scratch.join(TEXT_DUMP_FILE_NAME),
        scratch_dir: scratch.join("databases"),
        kept: Some(work_dir.join("data-check-kept")),
        text_tags: Vec::new(),
        owners,
        withdrawn: blocked.withdrawn,
        post_processing: None,
        stage: Stage::Check,
        audio: None,
    };
    tree::create_dir_all(scratch)?;
    let merged = assembler
        .merge_and_dump(&job, progress)
        .map_err(InstallError::Modpack)?;
    let causes = crate::validation_causes::causes(
        &merged.validation,
        &merged.written_by,
        crate::validation_causes::Selected::Ticked,
        &plan.folders.mods,
        players,
    );
    let installed: Vec<(&Path, &str)> = active
        .iter()
        .filter(|mod_| !mod_.player)
        .map(|mod_| (mod_.root.as_path(), mod_.name))
        .collect();
    let developing = matches!(
        plan.configuration.source,
        crate::InstallationSource::LocalRepo { .. }
    );
    let failed = failed_lines(&merged.failed, &installed, Stage::Check, developing, progress);
    Ok(DataChecked {
        lines: merged.validation,
        causes,
        updates,
        overwritten: merged.overwritten,
        failed,
    })
}

/// Every `.modinfo` under `dir`, at any depth, sorted - each one mod, as the Mods menu has it.
pub(crate) fn find_modinfos(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in sorted_dir(dir).unwrap_or_default() {
        let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if tree::is_excluded(name) {
            continue;
        }
        if entry.is_dir() {
            find_modinfos(&entry, found);
        } else if name.to_ascii_lowercase().ends_with(".modinfo") {
            found.push(entry);
        }
    }
}

/// Say what the Database Validation found, as heads-ups so the log keeps them. Not a
/// refusal: the game loads the data all the same, and shows a broken text reference as its
/// raw `TXT_KEY_`.
fn report_validation(stage: Stage, lines: &[String], causes: &[String], progress: &ProgressReporter) {
    if lines.is_empty() {
        progress.report(
            stage,
            "The database check finds nothing the mods broke.",
        );
        return;
    }
    progress.heads_up(
        stage,
        format!(
            "The database check (ValidateGameDatabase) finds {} problem{} from the mods. The \
             game still loads the pack, and a missing text shows as its TXT_KEY:",
            lines.len(),
            if lines.len() == 1 { "" } else { "s" },
        ),
    );
    // Every one: the log is where the whole list is kept, and the shell shows the findings
    // where the result is (`InstallOutcome::validation`).
    for line in lines {
        progress.heads_up(stage, format!("  {line}"));
    }
    for cause in causes {
        progress.heads_up(stage, cause.clone());
    }
}

/// Stage the map scripts the game would not list for a Modpack: every staged mod's
/// `MapScript` entry point, unless a map of the same file name is already among the game's.
///
/// The pack is not registered DLC and activates no mods, so the game finds map scripts only
/// in its own map directories and the Documents-side `Maps` folder. A pack script named like
/// one of the game's own needs nothing: it overrides that file by name (the "... for VP"
/// entries), and a copy would list it twice. A same-named file in the player's own `Maps`
/// is theirs and stays the one listed. Later mods win a name, as their files do in the pack.
fn stage_map_scripts_from_sources(
    destination: &Path,
    mods: &[(&Path, Option<&str>, &crate::plan::SourceSelection)],
    folders: &GameFolders,
    progress: &ProgressReporter,
) -> Result<Vec<PathBuf>, InstallError> {
    tree::remove_if_present(destination)?;
    tree::create_dir_all(destination)?;

    let mut scripts: BTreeMap<String, PathBuf> = BTreeMap::new();
    for &(root, modinfo_text, selection) in mods {
        let Some(text) = modinfo_text else {
            continue;
        };
        for point in modinfo::entry_points(text) {
            if !point.addin_type.eq_ignore_ascii_case(MAP_SCRIPT_ADDIN) {
                continue;
            }
            // Read from the source, so only what the folder deploys: a script its selection
            // or the standard exclusions leave out is not in the pack.
            if let Some(path) = modinfo::resolve_case_insensitive(root, &point.file)
                && path.strip_prefix(root).is_ok_and(|relative| is_deployed(selection, relative))
                && let Some(name) = path.file_name().and_then(|name| name.to_str())
            {
                scripts.insert(name.to_lowercase(), path);
            }
        }
    }

    let game_maps = folders
        .dlc
        .parent()
        .map(|assets| assets.join("Maps"))
        .into_iter()
        .chain(dlc_map_directories(&folders.dlc)?);
    let mut games = BTreeSet::new();
    for directory in game_maps {
        map_file_names(&directory, &mut games)?;
    }
    let mut players = BTreeSet::new();
    map_file_names(&folders.maps(), &mut players)?;

    let mut staged = Vec::new();
    for (key, from) in scripts {
        let Some(name) = from.file_name() else {
            continue;
        };
        if games.contains(&key) {
            continue;
        }
        if players.contains(&key) {
            progress.report(
                Stage::Modpack,
                format!(
                    "Left out the map script {}: the Maps folder already has one with that \
                     name, and the game lists that one.",
                    name.to_string_lossy()
                ),
            );
            continue;
        }
        let to = destination.join(name);
        tree::copy_file(&from, &to)?;
        staged.push(to);
    }
    if !staged.is_empty() {
        let names: Vec<String> = staged
            .iter()
            .filter_map(|path| path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .collect();
        progress.report(
            Stage::Modpack,
            format!(
                "Listed the map scripts {} for game setup.",
                names.join(", ")
            ),
        );
    }
    Ok(staged)
}

/// Each DLC package's `Maps` folder - where the game's own map packs keep theirs.
fn dlc_map_directories(dlc: &Path) -> Result<Vec<PathBuf>, InstallError> {
    let mut found = Vec::new();
    if !dlc.is_dir() {
        return Ok(found);
    }
    for package in sorted_dir(dlc)? {
        if !package.is_dir() || is_modpack_folder(&package) {
            continue;
        }
        for child in sorted_dir(&package)? {
            if child.is_dir()
                && child
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Maps"))
            {
                found.push(child);
            }
        }
    }
    Ok(found)
}

/// The lowercased names of every map file under `dir`, skipping the Modpack's own folders -
/// a previous Deployment's copies are not the game's.
fn map_file_names(dir: &Path, names: &mut BTreeSet<String>) -> Result<(), InstallError> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in sorted_dir(dir)? {
        if entry.is_dir() {
            if !is_modpack_folder(&entry) {
                map_file_names(&entry, names)?;
            }
        } else if let Some(name) = entry.file_name().and_then(|name| name.to_str()) {
            names.insert(name.to_lowercase());
        }
    }
    Ok(())
}

fn is_modpack_folder(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        ClaimedFolder::Modpack
            .folder_names()
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
    })
}

/// Every `TXT_KEY_...` literal in these files, sorted and unique. Which of them the game
/// really looks up at scan time does not matter: the assembler returns only strings the
/// merge added, so a tag the game already knows is never written over.
fn text_tags_in(files: &[PathBuf]) -> Result<Vec<String>, InstallError> {
    const PREFIX: &[u8] = b"TXT_KEY_";
    let mut tags = BTreeSet::new();
    for file in files {
        let bytes = std::fs::read(file).map_err(|cause| InstallError::Deployment {
            action: "read",
            path: file.clone(),
            cause,
        })?;
        let mut rest = bytes.as_slice();
        while let Some(start) = rest.windows(PREFIX.len()).position(|w| w == PREFIX) {
            let tail = &rest[start..];
            let length = tail
                .iter()
                .position(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_'))
                .unwrap_or(tail.len());
            tags.insert(String::from_utf8_lossy(&tail[..length]).into_owned());
            rest = &tail[length..];
        }
    }
    Ok(tags.into_iter().collect())
}

/// The Text Folder file carrying the map scripts' scan-time strings: one `Replace` per
/// string, grouped by language in the order the assembler returned them.
/// Whether a file at `relative` in a source folder is among what the folder deploys with
/// `selection`, as `tree::copy_selected` copies it.
fn is_deployed(selection: &crate::plan::SourceSelection, relative: &Path) -> bool {
    let mut parts = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy());
    parts
        .next()
        .is_some_and(|top| selection.admits(&top) && !tree::is_excluded(&top))
        && parts.all(|part| !tree::is_excluded(&part))
}

fn map_script_text(texts: &[LocalizedText]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <!-- Written by the Civ 5 VP Installer with the Modpack: the text its map scripts \
         look up while the game lists them. -->\n\
         <GameData>\n",
    );
    let mut open: Option<&str> = None;
    for text in texts {
        if open != Some(text.language.as_str()) {
            if let Some(language) = open {
                xml.push_str(&format!("\t</Language_{language}>\n"));
            }
            xml.push_str(&format!("\t<Language_{}>\n", text.language));
            open = Some(text.language.as_str());
        }
        xml.push_str(&format!(
            "\t\t<Replace Tag=\"{}\">\n\t\t\t<Text>{}</Text>\n\t\t</Replace>\n",
            escape_xml(&text.tag),
            escape_xml(&text.text)
        ));
    }
    if let Some(language) = open {
        xml.push_str(&format!("\t</Language_{language}>\n"));
    }
    xml.push_str("</GameData>\n");
    xml
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The snapshot of the game's pristine databases, taking it now if the game's cache can
/// provide one and it has not been taken before.
///
/// A snapshot that exists is not questioned: it has no mod database beside it to ask. So one
/// taken by a build older than ADR-0011 from a cache modded without the Community Patch stays in
/// use until it is deleted.
fn ensure_base_snapshot(
    work_dir: &Path,
    folders: &GameFolders,
    assembler: &dyn ModpackAssembler,
    stage: Stage,
    progress: &ProgressReporter,
) -> Result<(PathBuf, PathBuf), InstallError> {
    let snapshot = work_dir.join("modpack-base");
    let gameplay = snapshot.join(GAMEPLAY_BASE_FILE_NAME);
    let text = snapshot.join(TEXT_BASE_FILE_NAME);
    if gameplay.is_file() && text.is_file() {
        return Ok((gameplay, text));
    }

    // Sync clears the cache, so anything in it now was written with this pack loaded - and a
    // pack leaves no mark a database check can see: it activates no mod, and without the
    // Community Patch it adds no table of its. Launching the game again would change nothing.
    let deployed = ClaimedFolder::Modpack.path_in(folders);
    if deployed.is_dir() {
        return Err(InstallError::ModpackInTheWay {
            detail: format!("no base snapshot, and a Modpack at {}", deployed.display()),
        });
    }

    let Some(cache) = folders.cache() else {
        // `GameFolders::check` ran before planning, so this cannot happen - but it must be
        // an error, not a panic, if it somehow does.
        return Err(InstallError::ModpackBaseUnavailable {
            detail: "documents root unresolved after check".to_owned(),
        });
    };
    let cached_gameplay = cache.join(GAMEPLAY_BASE_FILE_NAME);
    let cached_text = cache.join(TEXT_BASE_FILE_NAME);
    if !cached_gameplay.is_file() || !cached_text.is_file() {
        return Err(InstallError::ModpackBaseUnavailable {
            detail: format!("no cache databases at {}", cache.display()),
        });
    }
    match assembler
        .cache_state(&cached_gameplay)
        .map_err(InstallError::Modpack)?
    {
        CacheState::Modded => Err(InstallError::ModpackBaseUnavailable {
            detail: format!(
                "{} was written by a modded session",
                cached_gameplay.display()
            ),
        }),
        CacheState::Pristine => {
            tree::create_dir_all(&snapshot)?;
            tree::copy_file(&cached_gameplay, &gameplay)?;
            tree::copy_file(&cached_text, &text)?;
            progress.report(
                stage,
                "Saved a copy of the game data for future modpack builds and data checks.",
            );
            Ok((gameplay, text))
        }
    }
}

/// How the lines begin that `stage_ui` puts at the end of a UI entry file.
const ADDIN_HOOK: &str = "g_uiAddins[#g_uiAddins + 1] = \"";
const CONTEXT_HOOK: &str = "ContextPtr:LoadNewContext(\"";

/// Whether `line` is one of them.
pub(crate) fn is_hook_line(line: &[u8]) -> bool {
    [(ADDIN_HOOK, "\";"), (CONTEXT_HOOK, "\");")]
        .iter()
        .any(|(begin, end)| {
            line.strip_prefix(begin.as_bytes())
                .and_then(|rest| rest.strip_suffix(end.as_bytes()))
                .is_some_and(|stem| !stem.contains(&b'"'))
        })
}

/// The `UI/` folder: base entry files, mod overrides of them, then the addin hooks. A copy the
/// mod does not import overrides nothing in the game, so it is only taken out of the pack.
fn stage_ui(
    stage: &Path,
    staged_mods: &[PathBuf],
    folders: &GameFolders,
    progress: &ProgressReporter,
) -> Result<(), InstallError> {
    let ui = stage.join("UI");
    tree::remove_if_present(&ui)?;
    tree::create_dir_all(&ui)?;

    for (source, name) in BASE_UI_FILES {
        let from = join_relative(&folders.dlc, source);
        if !from.is_file() {
            return Err(InstallError::UnsupportedConfiguration {
                message: format!(
                    "{} is missing from the game, and the modpack is built from it. Verify \
                     the game files in Steam, then try again.",
                    from.display()
                ),
                detail: format!("base UI file missing: {}", from.display()),
            });
        }
        tree::copy_file(&from, &ui.join(name))?;
    }

    for staged in staged_mods {
        let not_imported = NotImported::of(staged)?;
        let mut found = Vec::new();
        find_files_named(staged, &UI_ENTRY_FILES.map(|(name, _)| name), &mut found)?;
        for file in found {
            let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some((canonical_name, _)) = UI_ENTRY_FILES
                .iter()
                .find(|(canonical, _)| canonical.eq_ignore_ascii_case(name))
            else {
                continue;
            };
            if !not_imported.has(&file) {
                tree::copy_file(&file, &ui.join(canonical_name))?;
            }
            tree::remove_file_if_present(&file)?;
        }
    }

    // Load each UI target file at most once, append hook lines in memory, and write back once.
    let mut loaded_ui: BTreeMap<&'static str, (PathBuf, String, bool, bool)> = BTreeMap::new();
    for staged in staged_mods {
        let Some(modinfo) = modinfo::find(staged)? else {
            continue;
        };
        let text = read_file(&modinfo)?;
        for point in modinfo::entry_points_in_game_order(&text) {
            let Some((file, target)) = UI_ENTRY_FILES
                .iter()
                .find(|(_, addin_type)| addin_type.eq_ignore_ascii_case(&point.addin_type))
                .map(|(file, _)| (*file, ui.join(file)))
            else {
                continue;
            };
            let stem = file_stem_of(&point.file);
            let moved_to_ui = UI_ENTRY_FILES
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(&file_name_of(&point.file)));
            if !moved_to_ui && modinfo::resolve_case_insensitive(staged, &point.file).is_none() {
                progress.report(
                    Stage::Modpack,
                    format!(
                        "Skipped the {stem} hook: its file {} is not in the mod, and the game \
                         skips it too.",
                        point.file
                    ),
                );
                continue;
            }
            if !loaded_ui.contains_key(file) {
                if !target.is_file() {
                    progress.report(
                        Stage::Modpack,
                        format!("Skipped the {stem} hook: there is no UI file to hook it into."),
                    );
                    continue;
                }
                let contents = read_file(&target)?;
                let uses_addins = file == MAP_GENERATOR_FILE || consumes_hooks(file, &contents);
                loaded_ui.insert(file, (target, contents, uses_addins, false));
            }
            if let Some((_, contents, uses_addins, dirty)) = loaded_ui.get_mut(file) {
                let begin = if *uses_addins { ADDIN_HOOK } else { CONTEXT_HOOK };
                let end = if *uses_addins { "\";" } else { "\");" };
                let line = format!("{begin}{stem}{end}");
                if !contents.contains(&line) {
                    contents.push('\n');
                    contents.push_str(&line);
                    contents.push('\n');
                    *dirty = true;
                }
            }
        }
    }
    for (_, (path, contents, _, dirty)) in loaded_ui {
        if dirty {
            write_file(&path, &contents)?;
        }
    }

    Ok(())
}

/// The `FrontEnd/` folder: the screens of the main menu and of a game's setup that a mod
/// replaces. With the mod ticked in the Mods menu they are the mod's once its mods are active;
/// in a pack they would come only with the game itself, too late to set one up. So a mod that
/// imports a file of that name has the `.lua` and `.xml` it imports copied here, as the screen
/// may include any of them. Only the player's mods: Vox Populi's own setup screens come with
/// EUI's and VPUI's packages.
fn stage_front_end(
    stage: &Path,
    picked: &[PathBuf],
    folders: &GameFolders,
    progress: &ProgressReporter,
) -> Result<(), InstallError> {
    let front_end = stage.join(FRONT_END_FOLDER);
    tree::remove_if_present(&front_end)?;
    let mut screens = Vec::new();
    found_by_name(
        &folders.game_root.join("Assets").join("UI").join("FrontEnd"),
        &mut screens,
    )?;
    let screens: BTreeSet<String> = screens.into_iter().map(|(name, _)| name).collect();
    let is_ui = |name: &str| name.ends_with(".lua") || name.ends_with(".xml");

    let mut any = false;
    for staged in picked {
        let not_imported = NotImported::of(staged)?;
        let mut files = Vec::new();
        found_by_name(staged, &mut files)?;
        files.retain(|(name, path)| is_ui(name) && !not_imported.has(path));
        if !files.iter().any(|(name, _)| screens.contains(name)) {
            continue;
        }
        any = true;
        tree::create_dir_all(&front_end)?;
        for (_, path) in &files {
            if let Some(name) = path.file_name() {
                tree::copy_file(path, &front_end.join(name))?;
            }
        }
        if let Some(name) = staged.file_name() {
            progress.report(
                Stage::Modpack,
                format!("{} changes the setup of a game: its screens are in the main menu too.", name.to_string_lossy()),
            );
        }
    }
    let manifest = if any {
        CIV5PKG_CONTENTS.replace("    <GameplaySkin>\n", &format!("{FRONT_END_SKIN}    <GameplaySkin>\n"))
    } else {
        CIV5PKG_CONTENTS.to_owned()
    };
    write_file_if_changed(&stage.join(CIV5PKG_FILE_NAME), manifest.as_bytes())
}

/// Leaves one copy in the pack of each file the game finds by its bare name: of a name more than
/// one staged mod has, the later mod's, as [`Overlap::notes`] tells the player; of a name one
/// mod has twice, the copy Windows lists last, the one the game uses there.
///
/// With two copies in the pack, the game uses the one it comes to last, and that follows the
/// order the drive lists folders in (checked in game, 2026-12-13: with the Community Patch's
/// folder renamed to sort after Vox Populi's, its `WorldView.lua` was the one loaded). Windows
/// on NTFS and Wine list them by name, which puts `(2) Vox Populi` after `(1) Community Patch`;
/// a drive formatted exFAT or FAT32 lists them as they were written, and the pack is written in
/// parallel. A player's game lost Vox Populi's Optimize buttons in the Culture Overview and the
/// rebasing of trade units by right-click (2026-12-13): the Community Patch's copies of
/// `CultureOverview` and `WorldView` had won. The UI entry files are already one copy each
/// ([`stage_ui`]), and this runs after it, whose hooks look for each mod's files in the mod.
///
/// A copy the game does not find in its own mod ([`NotImported`]) never replaces one it does,
/// however late its mod comes: a map with an `AssignStartingPlots.lua` of its own marked
/// `import="0"` took Vox Populi's out of the pack, and maps that need Vox Populi's could start
/// with no civilization on them (2026-12-25).
fn leave_out_replaced_copies(
    staged_mods: &[PathBuf],
    progress: &ProgressReporter,
) -> Result<(), InstallError> {
    // Every such file in the order the game comes to them on Windows: the mods in staging
    // order, each mod's files as NTFS sorts them. The last of each name stays.
    let mut in_order = Vec::new();
    for staged in staged_mods {
        let mut files = Vec::new();
        found_by_name(staged, &mut files)?;
        files.sort_by_cached_key(|(_, path)| windows_order(path));
        let not_imported = NotImported::of(staged)?;
        in_order.extend(files.into_iter().map(|(name, path)| {
            let imported = !not_imported.has(&path);
            (imported, name, path)
        }));
    }
    // Stable: the copies the game finds come after all it does not, each in the order above.
    in_order.sort_by_key(|(imported, _, _)| *imported);
    let mut later: BTreeSet<String> = BTreeSet::new();
    let mut left_out = 0;
    for (_, name, path) in in_order.into_iter().rev() {
        if later.contains(&name) {
            tree::remove_file_if_present(&path)?;
            left_out += 1;
        } else {
            later.insert(name);
        }
    }
    if left_out > 0 {
        progress.report(
            Stage::Modpack,
            format!(
                "Left out {left_out} files that another copy in the modpack replaces, so the \
                 game finds only the copy it uses."
            ),
        );
    }
    Ok(())
}

/// A path as NTFS orders it: by its folders and name, each compared as Windows compares names,
/// in upper case (Wine lowers them, which orders `_` against letters the other way round).
pub(crate) fn windows_order(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().to_uppercase())
        .collect()
}

/// Every file under `dir` that the game finds by its bare name, by that name in lower case: not
/// a database update (a `.sql`, or an `.xml` of `<GameData>`), which the pack merges by path
/// into its database, nor a mod's description, its DLL or its documentation, which the game
/// never looks up by name.
fn found_by_name(dir: &Path, found: &mut Vec<(String, PathBuf)>) -> Result<(), InstallError> {
    const NOT_LOOKED_UP: [&str; 7] = ["sql", "modinfo", "civ5proj", "dll", "pdb", "md", "txt"];
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in sorted_dir(dir)? {
        let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if entry.is_dir() {
            found_by_name(&entry, found)?;
            continue;
        }
        let lowercase = name.to_ascii_lowercase();
        let extension = lowercase.rsplit_once('.').map_or("", |(_, extension)| extension);
        if NOT_LOOKED_UP.contains(&extension) || (extension == "xml" && holds_gamedata(&entry)) {
            continue;
        }
        found.push((lowercase, entry));
    }
    Ok(())
}

/// The `Override/` folder: an empty file for every GameData XML the game would otherwise
/// load, scanned in parallel across `Assets/` subdirectories and written incrementally.
/// Skips `CIV5Units.xml` and `CIV5Units_Mongol.xml` (plus audio override files) so this runs
/// race-free concurrently with `merge_and_dump`.
fn stage_overrides_parallel(
    stage: &Path,
    folders: &GameFolders,
    blocked: &[String],
    left_loaded: &[String],
) -> Result<(), InstallError> {
    const DUMP_AND_AUDIO_FILES: [&str; 5] = [
        GAMEPLAY_DUMP_FILE_NAME,
        TEXT_DUMP_FILE_NAME,
        "AudioDefinesExpansion1.xml",
        "Audio2DScriptsExpansion1.xml",
        "Audio3DScriptsExpansion1.xml",
    ];
    let is_reserved = |name: &str| {
        DUMP_AND_AUDIO_FILES
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(name))
    };

    let overrides = stage.join("Override");
    tree::create_dir_all(&overrides)?;

    let mut desired: BTreeSet<String> = blocked
        .iter()
        .filter(|name| !is_reserved(name))
        .cloned()
        .collect();

    if let Some(assets) = folders.dlc.parent() {
        let mut roots = Vec::new();
        for entry in sorted_dir(assets)? {
            let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if entry.is_dir() {
                if name.eq_ignore_ascii_case("VP_MODPACK") {
                    continue;
                }
                if name.eq_ignore_ascii_case("DLC") {
                    for dlc_entry in sorted_dir(&entry)? {
                        if let Some(dn) = dlc_entry.file_name().and_then(|n| n.to_str())
                            && dn.eq_ignore_ascii_case("VP_MODPACK")
                        {
                            continue;
                        }
                        if dlc_entry.is_dir() {
                            roots.push(dlc_entry);
                        } else if dlc_entry
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
                            && holds_gamedata(&dlc_entry)
                            && let Some(dn) = dlc_entry.file_name().and_then(|n| n.to_str())
                            && !is_reserved(dn)
                        {
                            desired.insert(dn.to_owned());
                        }
                    }
                } else {
                    roots.push(entry);
                }
            } else if entry
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
                && holds_gamedata(&entry)
                && !is_reserved(name)
            {
                desired.insert(name.to_owned());
            }
        }

        // Scan top-level Assets & DLC subtrees in parallel.
        let workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(1)
            .min(roots.len().max(1));
        if workers <= 1 {
            for root in &roots {
                collect_gamedata_names(root, &is_reserved, &mut desired)?;
            }
        } else {
            let next = std::sync::atomic::AtomicUsize::new(0);
            let collected: std::sync::Mutex<Result<Vec<BTreeSet<String>>, InstallError>> =
                std::sync::Mutex::new(Ok(Vec::new()));
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    scope.spawn(|| {
                        let mut local = BTreeSet::new();
                        loop {
                            let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if idx >= roots.len() {
                                break;
                            }
                            if let Err(err) =
                                collect_gamedata_names(&roots[idx], &is_reserved, &mut local)
                            {
                                if let Ok(mut guard) = collected.lock()
                                    && guard.is_ok()
                                {
                                    *guard = Err(err);
                                }
                                return;
                            }
                        }
                        if let Ok(mut guard) = collected.lock()
                            && let Ok(sets) = guard.as_mut()
                        {
                            sets.push(local);
                        }
                    });
                }
            });
            let sets = collected
                .into_inner()
                .unwrap_or_else(|p| p.into_inner())?;
            for set in sets {
                desired.extend(set);
            }
        }
    }

    // The map packs' data files stay loaded beside the pack, their maps with them (ADR-0045);
    // their rows are not in its database. Their text files are emptied like any other: the
    // pack's text holds them already.
    desired.retain(|name| !left_loaded.iter().any(|kept| kept.eq_ignore_ascii_case(name)));

    // Prune stale files in `Override/` (never touching the 5 dump/audio outputs).
    let mut already_empty: BTreeSet<String> = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(&overrides) {
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if is_reserved(&name) {
                continue;
            }
            if !desired.contains(&name) {
                let path = entry.path();
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    tree::remove_if_present(&path)?;
                } else {
                    tree::remove_file_if_present(&path)?;
                }
            } else if entry
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() == 0)
            {
                already_empty.insert(name);
            }
        }
    }

    for name in desired {
        if !already_empty.contains(&name) {
            write_file(&overrides.join(name), "")?;
        }
    }
    Ok(())
}

/// A line for the DLC a selected mod blocks, when there is one: which data files the merge
/// leaves out, or that the game has none of them.
fn say_blocked_dlc(
    blocked: &crate::blocked_dlc::BlockedDlc,
    stage: Stage,
    progress: &ProgressReporter,
) {
    if blocked.emptied.is_empty() {
        return;
    }
    let names = blocked.emptied.join(", ");
    let line = if blocked.withdrawn.is_empty() {
        format!(
            "A ticked mod blocks a DLC that this game does not have ({names}), so there is \
             nothing to leave out."
        )
    } else {
        format!("A ticked mod blocks a DLC, so it is left out, as the game does: {names}.")
    };
    progress.report(stage, line);
}

fn collect_gamedata_names(
    dir: &Path,
    is_reserved: &dyn Fn(&str) -> bool,
    out: &mut BTreeSet<String>,
) -> Result<(), InstallError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(cause) => {
            return Err(InstallError::Deployment {
                action: "read directory",
                path: dir.to_path_buf(),
                cause,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|cause| InstallError::Deployment {
            action: "read directory entry in",
            path: dir.to_path_buf(),
            cause,
        })?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name.eq_ignore_ascii_case("VP_MODPACK") {
                continue;
            }
            collect_gamedata_names(&path, is_reserved, out)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
            && !is_reserved(name)
            && holds_gamedata(&path)
        {
            out.insert(name.to_owned());
        }
    }
    Ok(())
}

/// Does the first stretch of this file contain a `<GameData>` tag?
///
/// Mirrors `OverrideGamePlayFiles`: it checks the first 50 lines. Reads a 4 KB stack buffer
/// first (which covers >99% of game XML files with zero heap allocation) and only falls back
/// to 64 KB if fewer than 50 lines fit in 4 KB.
fn holds_gamedata(path: &Path) -> bool {
    use std::io::Read as _;
    const NEEDLE: &[u8] = b"<GameData>";
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut stack_buf = [0u8; 4096];
    let mut read_len = 0;
    while read_len < stack_buf.len() {
        match file.read(&mut stack_buf[read_len..]) {
            Ok(0) => break,
            Ok(n) => read_len += n,
            Err(_) => return false,
        }
    }
    let prefix = &stack_buf[..read_len];
    let mut newlines = 0usize;
    let mut limit = prefix.len();
    for (i, &b) in prefix.iter().enumerate() {
        if b == b'\n' {
            newlines += 1;
            if newlines == 50 {
                limit = i;
                break;
            }
        }
    }
    if prefix[..limit].windows(NEEDLE.len()).any(|w| w == NEEDLE) {
        return true;
    }
    if newlines >= 50 || read_len < stack_buf.len() {
        return false;
    }
    // Rare case: first 4 KB had fewer than 50 lines and no `<GameData>` yet; read up to 64 KB.
    let mut bytes = Vec::with_capacity(64 * 1024);
    bytes.extend_from_slice(prefix);
    if file.take((64 * 1024 - read_len) as u64).read_to_end(&mut bytes).is_err() {
        return false;
    }
    let prefix_end = bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .nth(49)
        .map_or(bytes.len(), |(index, _)| index);
    bytes[..prefix_end]
        .windows(NEEDLE.len())
        .any(|w| w == NEEDLE)
}

/// Every `OnModActivated > UpdateDatabase` file of a mod whose modinfo is `modinfo`, with
/// its files under `root`, taking only those `deployed` says the Deployment puts in the game.
///
/// An entry naming a file that is not there is skipped with a progress line, not an error:
/// the game does the same (a database.log line, then on with the next action), and upstream
/// really ships such entries - `(1) Community Patch (v 151)` references
/// `CoreGameOptionTextChanges.xml`, renamed to `.sql` with the modinfo action left behind.
/// Refusing would make every affected Version un-Modpackable for everyone.
fn database_updates_of(
    root: &Path,
    modinfo: &str,
    mod_name: &str,
    deployed: &dyn Fn(&Path) -> bool,
    stage: Stage,
    updates: &mut Vec<PathBuf>,
    progress: &ProgressReporter,
) {
    for relative in modinfo::update_database_entries(modinfo) {
        let found = modinfo::resolve_case_insensitive(root, &relative)
            .filter(|path| path.strip_prefix(root).is_ok_and(deployed));
        let Some(path) = found else {
            progress.report(
                stage,
                format!(
                    "Skipped a database update of {mod_name}: its .modinfo names \
                     \"{relative}\", which is not in the mod. The game skips it too."
                ),
            );
            continue;
        };
        updates.push(path);
    }
}

/// Every file under `dir` (recursively, sorted walk, respecting top-level `selection` and
/// standard exclusions) whose name matches one of `names`.
fn find_files_named_selected(
    dir: &Path,
    selection: &crate::plan::SourceSelection,
    names: &[&str],
    found: &mut Vec<PathBuf>,
) -> Result<(), InstallError> {
    for entry in sorted_dir(dir)? {
        let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if tree::is_excluded(name) || !selection.admits(name) {
            continue;
        }
        if entry.is_dir() {
            find_files_named_selected(
                &entry,
                &crate::plan::SourceSelection::Everything,
                names,
                found,
            )?;
        } else if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            found.push(entry);
        }
    }
    Ok(())
}

/// Every file under `dir` (recursively, sorted walk) whose name matches one of `names`.
fn find_files_named(
    dir: &Path,
    names: &[&str],
    found: &mut Vec<PathBuf>,
) -> Result<(), InstallError> {
    for entry in sorted_dir(dir)? {
        if entry.is_dir() {
            find_files_named(&entry, names, found)?;
        } else if let Some(name) = entry.file_name().and_then(|name| name.to_str())
            && names.iter().any(|n| n.eq_ignore_ascii_case(name))
        {
            found.push(entry);
        }
    }
    Ok(())
}

/// `relative` (with `/` separators) joined onto `root` - segment-wise, so it works on every
/// platform, and case-insensitively, because the game's own files are cased however the
/// installation shipped them.
fn join_relative(root: &Path, relative: &str) -> PathBuf {
    modinfo::resolve_case_insensitive(root, relative).unwrap_or_else(|| {
        relative
            .split('/')
            .fold(root.to_path_buf(), |p, s| p.join(s))
    })
}

/// The file name of a modinfo path - tolerant of Windows separators.
fn file_name_of(file: &str) -> String {
    file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned()
}

/// The file name without its extension - `Path::file_stem`, tolerant of Windows separators
/// in modinfo values.
fn file_stem_of(file: &str) -> String {
    let name = file_name_of(file);
    match name.rsplit_once('.') {
        Some((stem, _)) => stem.to_owned(),
        None => name.to_owned(),
    }
}

fn sorted_dir(dir: &Path) -> Result<Vec<PathBuf>, InstallError> {
    let entries = std::fs::read_dir(dir).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: dir.to_path_buf(),
        cause,
    })?;
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort_unstable();
    Ok(paths)
}

fn read_file(path: &Path) -> Result<String, InstallError> {
    std::fs::read_to_string(path).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: path.to_path_buf(),
        cause,
    })
}

fn write_file(path: &Path, contents: &str) -> Result<(), InstallError> {
    std::fs::write(path, contents).map_err(|cause| InstallError::Deployment {
        action: "write",
        path: path.to_path_buf(),
        cause,
    })
}
