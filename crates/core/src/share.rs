//! A modpack for multiplayer, shared (ADR-0038). Everyone in a game needs the same pack, byte
//! for byte: the pack's code says whether two are, and a shared modpack is one file that sets up
//! the same pack on a friend's machine - the choices, and the player's own mods in it.
//!
//! The Core decides what the file holds and takes in what it held; the shell packs and unpacks.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::{ClaimedFolder, Core, GameFolders, InstallConfiguration, InstallMode, ReportPart};

/// The recipe in a shared modpack: the format, the pack's code, the choices.
pub const SHARED_RECIPE: &str = "modpack.txt";
/// Every file of the pack with its SHA-256: what tells a friend which file differs.
const SHARED_FILES: &str = "files.txt";
/// The player's own mods in a shared modpack, each as its folder in MODS.
const SHARED_MODS: &str = "MODS";
/// Said of a file that is no recipe, or a modpack built already, with what to ask for instead.
const NOT_A_RECIPE: &str = "This is not a modpack recipe from Vox Populi Launcher: it has no \
                            modpack.txt. Ask the sender to press 'Share this modpack's recipe' \
                            under 'Multiplayer' and send that file.";
const A_BUILT_MODPACK: &str = "This is a built modpack, not a recipe. The launcher builds the \
                               modpack itself, from a recipe, so that everyone's is the same. \
                               Ask the sender to press 'Share this modpack's recipe' under \
                               'Multiplayer' and send that file instead.";
/// A later format is refused: this installer might misread it.
const SHARE_FORMAT: u64 = 1;
/// The recipe's line naming the DLC of the game the pack was built in, `|`-separated folders.
const DLC_LINE: &str = "dlc";
/// The recipe's line saying whether the 64-bit patch ran the game in the pack: `64` or `32`.
const BITS_LINE: &str = "bits";
/// The recipe's line naming the language of the game the pack was built in, as the game's
/// `config.ini` says it: `en_US`.
const LANGUAGE_LINE: &str = "language";
/// The line of a recipe naming the Lua engine in the game the pack was built in: `luajit` and its
/// build ([`GameLua`]), or `stock`.
const LUA_LINE: &str = "lua";
/// Said when a recipe is shared from a game without LuaJIT.
pub const MULTIPLAYER_NEEDS_LUAJIT: &str = "Multiplayer needs LuaJIT for every player: the \
    original Lua engine and LuaJIT make different maps from the same settings, so players on \
    different engines desync. Untick 'Use the original Lua engine' under 'More options', press \
    the main button, then share the recipe.";
/// The SHA-256 of an empty file.
const EMPTY_FILE: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// A built modpack's fingerprint: every file's SHA-256, and from them a short code to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModpackCode {
    /// Eight hexadecimal digits in two fours: `7F3A-9C21`.
    pub code: String,
    /// Each file as a `/`-separated path in the pack, with its SHA-256, in path order.
    pub files: Vec<(String, String)>,
    /// Whether the 64-bit patch runs the game in the pack, rather than the 32-bit DLL: a
    /// player on each desyncs (owner, 2026-12-07), so the code tells them apart - the
    /// patch's files are in the pack, its switch too - and this says it in words. `None` for
    /// a shared modpack from a launcher before it was recorded.
    pub sixty_four: Option<bool>,
    /// The game's language, as its `config.ini` names it (`en_US`), said beside the code
    /// since the code leaves the game's text out. `None` when unknown, or from a launcher
    /// before it was recorded.
    pub language: Option<String>,
    /// The Lua engine in the game, said beside the code: it is outside the pack, so not in the
    /// code, and players whose engines differ desync. `None` when it cannot be read, or from a
    /// launcher before it was recorded.
    pub lua: Option<GameLua>,
}

/// Which Lua engine runs a game. Only LuaJIT computes the same on every machine (its maths
/// functions are compiled in, `civ5vp_toolchain::luajit::detmath`); the original engine of the
/// game takes them from the system, and Windows and Linux answer differently. Two LuaJIT builds
/// can differ too, so a LuaJIT is named by its build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameLua {
    /// The original engine of the game, Lua 5.1.
    Stock,
    /// LuaJIT; `build` is eight hexadecimal digits that are the same for one build however
    /// often it was linked.
    LuaJit { build: String },
}

impl GameLua {
    /// As the line of a recipe says it.
    fn line(&self) -> String {
        match self {
            Self::Stock => "stock".to_owned(),
            Self::LuaJit { build } => format!("luajit {build}"),
        }
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        match (words.next()?, words.next()) {
            ("stock", None) => Some(Self::Stock),
            ("luajit", Some(build)) => Some(Self::LuaJit {
                build: build.to_owned(),
            }),
            _ => None,
        }
    }
}

/// The Lua engine in the game; `None` when it cannot be read.
pub fn game_lua(folders: &GameFolders) -> Option<GameLua> {
    let bytes =
        std::fs::read(crate::replaced::ReplacedFile::LuaEngine.path_in(folders)).ok()?;
    Some(if crate::replaced::looks_like_luajit(&bytes) {
        GameLua::LuaJit {
            build: crate::deployed::build_tag(&bytes),
        }
    } else {
        GameLua::Stock
    })
}

/// A shared modpack, taken in: what to choose to build the same pack, and what it will be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedModpack {
    pub configuration: InstallConfiguration,
    pub expected: ModpackCode,
    /// The mods put into the MODS folder, by folder name; those already there, the same, are
    /// not among them.
    pub mods_added: Vec<String>,
    /// The DLC this game has that the shared pack's game did not, or the other way round:
    /// a pack carries the game's database, which every DLC adds to, so with any of these the
    /// codes cannot match. `None` from a launcher that did not record its DLC yet, and when
    /// the two games have the same. Not the map packs, which the pack leaves out (ADR-0045).
    pub dlc_difference: Option<DlcDifference>,
    /// The map packs one game has and the other not. The codes can match all the same; only a
    /// map from one of them cannot be played together.
    pub map_pack_difference: Option<DlcDifference>,
    /// The languages of the two games, the shared pack's first, when they differ. The codes
    /// can match all the same: the code leaves the game's text out.
    pub language_difference: Option<(String, String)>,
}

/// The DLC of `theirs` (the recipe's line) and `ours` that one game has and the other not,
/// of those `counts`; `None` when they have the same.
fn dlc_difference(
    theirs: &str,
    mut ours: Vec<String>,
    counts: impl Fn(&str) -> bool,
) -> Option<DlcDifference> {
    let theirs: Vec<&str> = theirs
        .split('|')
        .filter(|name| !name.is_empty() && counts(name))
        .collect();
    ours.retain(|name| counts(name));
    let missing: Vec<String> = theirs
        .iter()
        .filter(|name| !ours.iter().any(|own| own.eq_ignore_ascii_case(name)))
        .map(|name| (*name).to_owned())
        .collect();
    let extra: Vec<String> = ours
        .iter()
        .filter(|own| !theirs.iter().any(|name| own.eq_ignore_ascii_case(name)))
        .cloned()
        .collect();
    (!missing.is_empty() || !extra.is_empty()).then_some(DlcDifference { missing, extra })
}

/// The DLC two games do not share, each by its folder in `Assets/DLC`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlcDifference {
    /// In the shared pack's game, not in this one.
    pub missing: Vec<String>,
    /// In this game, not in the shared pack's.
    pub extra: Vec<String>,
}

/// The game's DLC, by folder: everything in `Assets/DLC` but what this launcher put there.
/// Another launcher's pack counts - the game loads it, and the build reads its files too.
pub fn game_dlc(folders: &GameFolders) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(&folders.dlc) else {
        return Vec::new();
    };
    let mut dlc: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| !crate::modpack::is_claimed_name(name))
        .collect();
    dlc.sort_unstable_by_key(|name| name.to_ascii_lowercase());
    dlc
}

/// A DLC as a player knows it, from its folder: the civilization and scenario packs by their
/// names, the map packs as one, anything else by the folder.
pub fn dlc_name(folder: &str) -> String {
    let named = match folder.to_ascii_uppercase().as_str() {
        "DLC_01" => "Mongols",
        "DLC_02" => "Spain and Inca",
        "DLC_03" => "Polynesia",
        "DLC_04" => "Denmark",
        "DLC_05" => "Korea",
        "DLC_06" => "Wonders of the Ancient World",
        "DLC_DELUXE" => "Babylon",
        upper if upper.starts_with("DLC_SP_MAPS") => {
            return format!("a map pack ({folder})");
        }
        _ => return folder.to_owned(),
    };
    named.to_owned()
}

/// The game's language, as its `config.ini` names it: `en_US`, `pl_PL`. `None` without one.
pub fn game_language(folders: &GameFolders) -> Option<String> {
    let text = std::fs::read_to_string(folders.documents_root()?.join("config.ini")).ok()?;
    crate::bug_report::setting_value(&text, "Language").filter(|language| !language.is_empty())
}

/// A game language as a player knows it: "English" for `en_US`, the code itself for one this
/// does not know.
pub fn language_name(language: &str) -> String {
    let named = match language.to_ascii_lowercase().as_str() {
        "en_us" => "English",
        "de_de" => "German",
        "es_es" => "Spanish",
        "fr_fr" => "French",
        "it_it" => "Italian",
        "ja_jp" => "Japanese",
        "ko_kr" => "Korean",
        "pl_pl" => "Polish",
        "ru_ru" => "Russian",
        "zh_hant_hk" => "Chinese",
        _ => return language.to_owned(),
    };
    named.to_owned()
}

/// Whether a file of the pack counts in its code. Two kinds hold nothing but what the player's
/// game and its language bring, and are left out (owner, 2026-12-08: players whose games are in
/// two languages got two codes for one pack, and a game in two languages plays together):
/// - the text dump: the game's text, in the game's language, with the mods' - text decides
///   nothing in a game;
/// - the empty files of `Override`, standing in for the game's own data files so the game does
///   not load them over the pack. They say which files the game has: its text files, named
///   after the language (`English.xml`), and its DLC, which the database dump and the recipe's
///   DLC line say already.
fn counts_in_code(path: &str, hash: &str) -> bool {
    let Some(name) = path.strip_prefix("Override/") else {
        return true;
    };
    !name.eq_ignore_ascii_case(crate::modpack::TEXT_DUMP_FILE_NAME)
        && !(hash == EMPTY_FILE && !name.contains('/'))
}

/// The installed modpack's code; `None` when there is none.
pub fn modpack_code(folders: &GameFolders) -> Option<ModpackCode> {
    let pack = ClaimedFolder::Modpack.path_in(folders);
    let mut files = Vec::new();
    for path in files_under(&pack) {
        let relative = path.strip_prefix(&pack).ok()?;
        let hash = crate::sha256_hex_of_file(&path).ok()?;
        files.push((slashed(relative), hash));
    }
    if files.is_empty() {
        return None;
    }
    files.sort();
    Some(ModpackCode {
        sixty_four: Some(crate::patch64::install::runs_in_the_pack(folders)),
        language: game_language(folders),
        lua: game_lua(folders),
        ..code_of(files)
    })
}

/// The code of the files that count in it ([`counts_in_code`]); every file stays in `files`.
fn code_of(files: Vec<(String, String)>) -> ModpackCode {
    ModpackCode {
        code: code_over(files.iter().filter(|(path, hash)| counts_in_code(path, hash))),
        files,
        sixty_four: None,
        language: None,
        lua: None,
    }
}

/// Eight hexadecimal digits from the SHA-256 of a listing of `files`, one path and hash a line.
fn code_over<'a>(files: impl Iterator<Item = &'a (String, String)>) -> String {
    let mut listing = String::new();
    for (path, hash) in files {
        listing.push_str(&format!("{path}\0{hash}\n"));
    }
    let digest = crate::sha256::sha256_hex(listing.as_bytes()).to_ascii_uppercase();
    format!("{}-{}", &digest[..4], &digest[4..8])
}

/// The files that differ between two packs, by their path: changed, or in one only.
pub fn differing_files(expected: &ModpackCode, found: &ModpackCode) -> Vec<String> {
    let theirs: std::collections::BTreeMap<&str, &str> = expected
        .files
        .iter()
        .map(|(path, hash)| (path.as_str(), hash.as_str()))
        .collect();
    let ours: std::collections::BTreeMap<&str, &str> = found
        .files
        .iter()
        .map(|(path, hash)| (path.as_str(), hash.as_str()))
        .collect();
    let mut paths: Vec<&str> = theirs.keys().chain(ours.keys()).copied().collect();
    paths.sort_unstable();
    paths.dedup();
    paths
        .into_iter()
        .filter(|path| theirs.get(path) != ours.get(path))
        // A file the code leaves out is not why two codes differ.
        .filter(|path| {
            [theirs.get(path), ours.get(path)]
                .into_iter()
                .flatten()
                .all(|hash| counts_in_code(path, hash))
        })
        .map(str::to_owned)
        .collect()
}

/// Whether an archive, by the names in it (`/`-separated), is a modpack recipe: read before
/// anything is unpacked, so a built modpack - hundreds of megabytes - is refused at once and
/// called what it is (owner, 2026-12-07). The recipe sits at the top, or in the one folder
/// that holds everything, as [`shared_root`] finds it.
pub fn archive_is_a_recipe(names: &[String]) -> Result<(), String> {
    let names: Vec<&str> = names.iter().map(|name| name.trim_start_matches('/')).collect();
    let tops: BTreeSet<&str> = names
        .iter()
        .filter_map(|name| name.split('/').next())
        .filter(|top| !top.is_empty())
        .collect();
    let at_the_top = names.contains(&SHARED_RECIPE);
    let in_the_one_folder = match tops.iter().collect::<Vec<_>>().as_slice() {
        [top] => names.contains(&format!("{top}/{SHARED_RECIPE}").as_str()),
        _ => false,
    };
    if at_the_top || in_the_one_folder {
        return Ok(());
    }
    let built = names
        .iter()
        .any(|name| name.to_ascii_lowercase().ends_with(".civ5pkg"));
    Err(if built { A_BUILT_MODPACK } else { NOT_A_RECIPE }.to_owned())
}

impl Core {
    /// What a shared modpack of the installed pack holds: the recipe first, then every file of
    /// the player's own mods in it. Refused for anything a friend could not build the same.
    pub fn share_modpack(&self, folders: &GameFolders) -> Result<Vec<ReportPart>, String> {
        let installed = crate::deployed::recorded(&self.work_dir, folders)
            .filter(|installed| installed.install_mode == InstallMode::Modpack)
            .ok_or("Press 'Build the modpack' first: there is none to share.")?;
        if matches!(installed.source, crate::InstallationSource::LocalRepo { .. }) {
            return Err("A modpack built from a local checkout cannot be shared, because friends \
                        cannot get that checkout. Build it from a version on GitHub."
                .to_owned());
        }
        let code = modpack_code(folders)
            .ok_or("Press 'Build the modpack' first: there is none to share.")?;
        // Multiplayer is played with LuaJIT (owner, 2026-12-12): the original engine computes
        // differently on Windows and Linux. An engine that cannot be read is not refused for.
        if code.lua == Some(GameLua::Stock) {
            return Err(MULTIPLAYER_NEEDS_LUAJIT.to_owned());
        }
        // The code over every file, the game's text too, as launchers up to 1.2.0 work it out:
        // one of them compares its own with this line. A later launcher works out the code from
        // the files' list instead, leaving out what [`counts_in_code`] does.
        let mut recipe = format!(
            "# The recipe of a Vox Populi modpack, shared from Vox Populi Launcher for \
             multiplayer.\n\
             # Open it in the launcher, or drop it on the window, to build the same modpack.\n\
             format = {SHARE_FORMAT}\ncode = {}\n",
            code_over(code.files.iter())
        );
        recipe.push_str(&crate::settings::configuration_text(&installed));
        // The DLC the pack was built with: a friend's launcher says which differ, since the
        // pack carries the game's database and every DLC adds to it. A launcher before this
        // line ignores it, as it ignores every line it does not understand.
        recipe.push_str(&format!("{DLC_LINE} = {}\n", game_dlc(folders).join("|")));
        // Which DLL runs the game: the choice says what was asked for, this what runs - a
        // patch that failed at a start has switched itself off.
        recipe.push_str(&format!(
            "{BITS_LINE} = {}\n",
            if code.sixty_four == Some(true) { 64 } else { 32 }
        ));
        if let Some(language) = &code.language {
            recipe.push_str(&format!("{LANGUAGE_LINE} = {language}\n"));
        }
        if let Some(lua) = &code.lua {
            recipe.push_str(&format!("{LUA_LINE} = {}\n", lua.line()));
        }
        let mut listing = String::new();
        for (path, hash) in &code.files {
            listing.push_str(&format!("{hash}  {path}\n"));
        }
        let mut parts = vec![
            ReportPart::Text {
                name: SHARED_RECIPE.to_owned(),
                text: recipe,
            },
            ReportPart::Text {
                name: SHARED_FILES.to_owned(),
                text: listing,
            },
        ];
        for folder in &installed.extra_mods {
            let root = folders.mods.join(folder);
            if !root.is_dir() {
                return Err(format!(
                    "\"{folder}\" is in the modpack but no longer in the MODS folder. Build \
                     the modpack again first."
                ));
            }
            for path in files_under(&root) {
                let Ok(relative) = path.strip_prefix(&folders.mods) else {
                    continue;
                };
                parts.push(ReportPart::File {
                    name: format!("{SHARED_MODS}/{}", slashed(relative)),
                    path,
                });
            }
        }
        Ok(parts)
    }

    /// Take in a shared modpack unpacked at `unpacked`: its mods into the MODS folder, and the
    /// choices that build the same pack. Nothing is written unless all of it can be: a mod of
    /// the same folder name already there and not the same is refused, never overwritten.
    pub fn take_shared_modpack(
        &self,
        unpacked: &Path,
        folders: &GameFolders,
    ) -> Result<SharedModpack, String> {
        let not_one = NOT_A_RECIPE;
        // Packed again by hand, the shared files may sit in one folder: that folder is it.
        let unpacked = &shared_root(unpacked);
        let recipe = std::fs::read_to_string(unpacked.join(SHARED_RECIPE)).map_err(|_| not_one)?;
        let format = value_of(&recipe, "format")
            .and_then(|format| format.parse::<u64>().ok())
            .ok_or(not_one)?;
        if format > SHARE_FORMAT {
            return Err("This modpack comes from a newer launcher. Press 'Update the \
                        installer' at the top of the page first."
                .to_owned());
        }
        let mut configuration = crate::settings::configuration_from_text(&recipe)
            .filter(|configuration| configuration.install_mode == InstallMode::Modpack)
            .ok_or(not_one)?;
        // Multiplayer is played with LuaJIT, whatever the sender had: a recipe from a launcher
        // before this rule can say `off`. The engine is outside the pack, so the code is the
        // same either way.
        configuration.luajit = crate::LuaJitEngine::LuaJit;
        let files: Vec<(String, String)> = std::fs::read_to_string(unpacked.join(SHARED_FILES))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let (hash, path) = line.split_once("  ")?;
                Some((path.to_owned(), hash.to_owned()))
            })
            .collect();
        // The code from the files' list, as this launcher works out its own; the recipe's
        // line holds the code over every file (`share_modpack`).
        let code = if files.is_empty() {
            value_of(&recipe, "code").unwrap_or_default()
        } else {
            code_of(files.clone()).code
        };
        let expected = ModpackCode {
            code,
            files,
            sixty_four: match value_of(&recipe, BITS_LINE).as_deref() {
                Some("64") => Some(true),
                Some("32") => Some(false),
                _ => None,
            },
            language: value_of(&recipe, LANGUAGE_LINE).filter(|language| !language.is_empty()),
            lua: value_of(&recipe, LUA_LINE).and_then(|line| GameLua::from_line(&line)),
        };
        let language_difference = match (&expected.language, game_language(folders)) {
            (Some(theirs), Some(ours)) if !theirs.eq_ignore_ascii_case(&ours) => {
                Some((theirs.clone(), ours))
            }
            _ => None,
        };

        let shared_mods = unpacked.join(SHARED_MODS);
        let mut to_add = Vec::new();
        let mut in_the_way = Vec::new();
        for folder in &configuration.extra_mods {
            let from = shared_mods.join(folder);
            if !from.is_dir() || Path::new(folder).components().count() != 1 {
                return Err(format!("The recipe is missing the mod \"{folder}\"."));
            }
            let to = folders.mods.join(folder);
            if !to.exists() {
                to_add.push((folder.clone(), from, to));
            } else if !same_tree(&from, &to) {
                in_the_way.push(folder.clone());
            }
        }
        if !in_the_way.is_empty() {
            return Err(format!(
                "The MODS folder has another version of {}. Move {} out of it, then open the \
                 recipe again.",
                quoted(&in_the_way),
                if in_the_way.len() == 1 { "it" } else { "them" }
            ));
        }
        // The same mod under another folder's name: the page keeps one folder per mod, and
        // where it kept the player's, the pack was built from that one - not the shared, and
        // not the same pack (found 2026-12-05).
        let elsewhere = held_elsewhere(&configuration.extra_mods, &shared_mods, &folders.mods);
        if !elsewhere.is_empty() {
            return Err(format!(
                "The MODS folder has the same {} in {}. Move {} out of it, then open the \
                 recipe again.",
                if elsewhere.len() == 1 { "mod" } else { "mods" },
                quoted(&elsewhere),
                if elsewhere.len() == 1 { "that folder" } else { "those folders" }
            ));
        }
        let mut mods_added = Vec::new();
        for (folder, from, to) in to_add {
            let partial = folders.mods.join(format!("{folder}.partial"));
            let _ = std::fs::remove_dir_all(&partial);
            crate::tree::copy_all(&from, &partial)
                .map_err(|error| error.user_message().to_owned())?;
            std::fs::rename(&partial, &to)
                .map_err(|error| format!("Could not put \"{folder}\" into MODS: {error}"))?;
            mods_added.push(folder);
        }
        // The map packs make no difference to the pack (ADR-0045), had or not; they are said
        // apart, for the maps only some players have.
        let theirs = value_of(&recipe, DLC_LINE);
        let difference = |map_packs: bool| {
            theirs.as_deref().and_then(|theirs| {
                dlc_difference(theirs, game_dlc(folders), |name| {
                    crate::blocked_dlc::is_map_pack(name) == map_packs
                })
            })
        };
        Ok(SharedModpack {
            configuration,
            expected,
            mods_added,
            dlc_difference: difference(false),
            map_pack_difference: difference(true),
            language_difference,
        })
    }
}

/// The folders of `mods` that are not among `shared` but hold a mod - by its ID - that one of
/// the shared folders holds.
fn held_elsewhere(shared: &[String], shared_mods: &Path, mods: &Path) -> Vec<String> {
    let ids: BTreeSet<String> = shared
        .iter()
        .flat_map(|folder| crate::launch::mod_ids_under(&shared_mods.join(folder)))
        .collect();
    let mut found: Vec<String> = std::fs::read_dir(mods)
        .map(|entries| entries.flatten().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !shared.contains(name))
        .filter(|name| {
            crate::launch::mod_ids_under(&mods.join(name))
                .iter()
                .any(|id| ids.contains(id))
        })
        .collect();
    found.sort();
    found
}

/// Where a shared modpack's files are: `unpacked` itself, or the one folder in it when that is
/// all there is.
fn shared_root(unpacked: &Path) -> PathBuf {
    if unpacked.join(SHARED_RECIPE).is_file() {
        return unpacked.to_path_buf();
    }
    let entries: Vec<PathBuf> = std::fs::read_dir(unpacked)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    match entries.as_slice() {
        [only] if only.is_dir() && only.join(SHARED_RECIPE).is_file() => only.clone(),
        _ => unpacked.to_path_buf(),
    }
}

fn value_of(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == name).then(|| value.trim().to_owned())
    })
}

fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether two folders hold the same files with the same contents.
fn same_tree(a: &Path, b: &Path) -> bool {
    let listing = |root: &Path| -> Option<Vec<(String, String)>> {
        let mut files = Vec::new();
        for path in files_under(root) {
            let relative = slashed(path.strip_prefix(root).ok()?);
            files.push((relative, crate::sha256_hex_of_file(&path).ok()?));
        }
        files.sort();
        Some(files)
    };
    matches!((listing(a), listing(b)), (Some(x), Some(y)) if x == y)
}

fn slashed(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn files_under(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            all.extend(files_under(&path));
        } else {
            all.push(path);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// A recipe at the top or in the one folder holding everything; a built pack called one;
    /// anything else told what a recipe has.
    #[test]
    fn an_archive_is_judged_by_its_names() {
        let loose = names(&["modpack.txt", "files.txt", "MODS/A/a.lua"]);
        assert_eq!(archive_is_a_recipe(&loose), Ok(()));
        assert_eq!(
            archive_is_a_recipe(&names(&["Recipe/", "Recipe/modpack.txt", "Recipe/files.txt"])),
            Ok(())
        );
        let built = names(&["VP_MODPACK/MPModsPack.Civ5Pkg", "VP_MODPACK/Mods/"]);
        assert_eq!(archive_is_a_recipe(&built), Err(A_BUILT_MODPACK.to_owned()));
        // A recipe beside other things, in a folder of its own, is not the archive's recipe.
        let beside = archive_is_a_recipe(&names(&["Recipe/modpack.txt", "notes.txt"]));
        assert_eq!(beside, Err(NOT_A_RECIPE.to_owned()));
    }
}
