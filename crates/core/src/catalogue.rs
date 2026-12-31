//! The mods the installer offers to download (ADR-0028): a short list, chosen by hand, each
//! kept where its author keeps it. A click downloads one into the MODS folder, where it is
//! a mod like any the player put there - listed, ticked, baked into a Modpack. One the
//! installer downloaded it can also update: the newest version goes in place of the one
//! there, which is kept, so a version that turns out to break the player's saves can be
//! taken back out.
//!
//! What is the installer's is said by a record among the Core's backups, not by the folder:
//! a mod of the catalogue the player put in MODS by hand is the player's, and is never
//! replaced.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::claimed::GameFolders;
use crate::error::InstallError;
use crate::install::Core;
use crate::launch::LaunchList;
use crate::progress::{ProgressReporter, Stage};
use crate::{modinfo, tree};

/// The catalogue, as the installer is built with it.
const CATALOGUE: &str = include_str!("../../../assets/mods-catalogue.txt");

/// The catalogue's format this installer reads. A list that says a later one is not read: an
/// installer that might misread it keeps the list it has (ADR-0036).
const FORMAT: u64 = 1;

/// What stands in place of `download` for a mod that changes the game's DLL (ADR-0048).
/// Launchers before 2.3 cannot install one, and would put it in MODS without its DLL. They
/// leave out a mod with no `download`, so they never offer it.
const DLL_MOD: &str = "dll-mod";

/// The catalogue as last fetched from the installer's repository (ADR-0036), in the work
/// directory: used while its revision is not behind the built-in one's.
const FETCHED_FILE_NAME: &str = "mods-catalogue.txt";

/// Under the work directory's backups, which Clear stored data keeps: without the record a
/// mod the installer downloaded would be taken for the player's own from then on, and never
/// updated again; and the version an update replaced is a backup like any other.
const KEPT_FOLDER: &str = "catalogue";
const RECORD_FILE_NAME: &str = "mods.txt";
/// `<key>/<folder>`: the version an update replaced.
const PREVIOUS_FOLDER: &str = "previous";

/// One mod of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueMod {
    /// The installer's own name for it: never shown, never changed.
    pub key: String,
    pub name: String,
    /// Its authors, as its `.modinfo` names them.
    pub by: String,
    /// The mod's ID, lowercase: what a download is held against.
    pub id: String,
    /// Where its newest version is downloaded from.
    pub download: String,
    /// What kind of mod it is, as the Vox Populi mods forum tags them (`UI`, `Visual`,
    /// `Custom Civ`, `Extension`, `New Feature`): the first is the heading it is listed under.
    pub tags: Vec<String>,
    /// Other words a player might search it by, which its name does not say: what it is about
    /// (`India` for Nuclear Gandhi), what it is called for short (`IGE`).
    pub keywords: Vec<String>,
    /// Where its authors say what each version changed, when its download does not: the forum
    /// thread of a mod kept on Dropbox. Empty for one on GitHub, whose releases say it.
    pub changes: String,
}

impl CatalogueMod {
    /// The page that says what each version changed (owner, 2026-12-07: shown beside an
    /// update): a GitHub mod's releases, each with its notes, newest first - or the page the
    /// catalogue names. `None` for a mod with neither.
    pub fn changes_page(&self) -> Option<String> {
        if !self.changes.is_empty() {
            return Some(self.changes.clone());
        }
        github_repository(&self.download)
            .or_else(|| github_release_file(&self.download))
            .map(|repository| format!("{repository}/releases"))
    }
}

/// `https://github.com/<owner>/<repository>` and nothing after it: a mod kept as a
/// repository, not one file of one.
pub fn github_repository(url: &str) -> Option<&str> {
    let repository = url.trim_end_matches('/');
    let repository = repository.strip_suffix(".git").unwrap_or(repository);
    let path = repository.strip_prefix("https://github.com/")?;
    let mut parts = path.split('/');
    let whole = parts.next().is_some_and(|owner| !owner.is_empty())
        && parts.next().is_some_and(|name| !name.is_empty())
        && parts.next().is_none();
    (whole && !path.contains(['?', '#'])).then_some(repository)
}

/// The repository of `https://github.com/<owner>/<repository>/releases/latest/download/<file>`:
/// a mod given out as a file of its repository's latest release, where the repository itself is
/// more than the mod (a DLL mod's holds the whole source it was built from).
pub fn github_release_file(url: &str) -> Option<&str> {
    let (repository, file) = url.split_once("/releases/latest/download/")?;
    let one_file = !file.is_empty() && !file.contains(['/', '?', '#']);
    github_repository(repository).filter(|_| one_file)
}

/// The headings of the mods to download, in their order: a mod is listed under its first tag,
/// which must be one of these. The one place they are named - the page orders by them, and
/// [`check_catalogue`] holds a list to them (owner, 2026-12-07: the list's rules written once).
pub const MOD_HEADINGS: [&str; 7] =
    ["UI", "Visual", "Custom Civ", "Extension", "New Feature", "Map", "Fun"];

/// What is wrong with a catalogue's text, one sentence a problem, empty when nothing is: what
/// a launcher would leave out or show wrongly. `previous`, the text before a change: then the
/// revision must be higher, or launchers keep the list they have. The mods list's repository
/// runs this on every change (`examples/check_catalogue.rs`), the launcher's tests on its own
/// copy - the same rules, written once.
pub fn check_catalogue(text: &str, previous: Option<&str>) -> Vec<String> {
    let mut problems = Vec::new();
    // The blocks as written - where each starts, its key, its lines - where `parse` keeps
    // only the whole ones.
    type Block = (usize, String, Vec<(String, String)>);
    let mut blocks: Vec<Block> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(key) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            blocks.push((index + 1, key.trim().to_owned(), Vec::new()));
            continue;
        }
        match (line.split_once('='), blocks.last_mut()) {
            (Some((name, value)), Some((_, _, fields))) => {
                fields.push((name.trim().to_owned(), value.trim().to_owned()));
            }
            (Some(_), None) => {}
            (None, _) => problems.push(format!(
                "Line {}: not \"name = value\", so launchers skip it: {line}",
                index + 1
            )),
        }
    }
    let read = read(text);
    if read.format != FORMAT {
        problems.push(format!(
            "\"format\" must stay {FORMAT}: launchers out there read format {FORMAT} only."
        ));
    }
    if read.revision == 0 || read.revision == u64::MAX {
        problems.push("\"revision = \" at the top must be a whole number above 0.".to_owned());
    }
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for (line, key, fields) in &blocks {
        let at = format!("[{key}] (line {line})");
        let value = |name: &str| {
            fields
                .iter()
                .rev()
                .find(|(field, _)| field == name)
                .map_or("", |(_, value)| value.as_str())
        };
        for needed in ["name", "by", "id"] {
            if value(needed).is_empty() {
                problems.push(format!("{at}: it has no \"{needed}\"."));
            }
        }
        match (value("download").is_empty(), value(DLL_MOD).is_empty()) {
            (true, true) => problems.push(format!("{at}: it has no \"download\".")),
            (false, false) => problems.push(format!(
                "{at}: it has both \"download\" and \"{DLL_MOD}\". A mod that changes the game's \
                 DLL has only \"{DLL_MOD}\", so that launchers before 2.3 leave it out."
            )),
            _ => {}
        }
        if !keys.insert(key.clone()) {
            problems.push(format!("{at}: another mod has this key."));
        }
        let id = value("id").to_ascii_lowercase();
        if !id.is_empty() && !is_mod_id(&id) {
            problems.push(format!(
                "{at}: \"id\" is not a mod ID, which looks like \
                 9c03c26b-fbfa-4acd-8588-159efdb858c6 - copy it from the mod's .modinfo."
            ));
        }
        if !id.is_empty() && !ids.insert(id) {
            problems.push(format!("{at}: another mod has the same \"id\"."));
        }
        let field = if value(DLL_MOD).is_empty() { "download" } else { DLL_MOD };
        let download = value(field);
        if !download.is_empty() && !download.starts_with("https://") {
            problems.push(format!("{at}: \"{field}\" must start with https://."));
        }
        let heading = comma_separated(value("tags")).into_iter().next();
        if !heading.as_deref().is_some_and(|tag| MOD_HEADINGS.contains(&tag)) {
            problems.push(format!(
                "{at}: the first of \"tags\" is its heading, and must be one of: {}.",
                MOD_HEADINGS.join(", ")
            ));
        }
        let changes = value("changes");
        if !changes.is_empty() && !changes.starts_with("https://") {
            problems.push(format!("{at}: \"changes\" must start with https://."));
        }
        let on_github =
            github_repository(download).or_else(|| github_release_file(download)).is_some();
        if changes.is_empty() && !on_github {
            problems.push(format!(
                "{at}: it is not on GitHub, so \"changes\" must name the page where its \
                 authors say what each version changed - its CivFanatics thread."
            ));
        }
    }
    if read.mods.is_empty() {
        problems.push("It lists no mod.".to_owned());
    }
    if let Some(previous) = previous.filter(|previous| *previous != text) {
        let before = self::read(previous).revision;
        if before != u64::MAX && read.revision <= before {
            problems.push(format!(
                "Raise \"revision\" above {before}: launchers keep the list they have until it \
                 is higher."
            ));
        }
    }
    problems
}

/// `9c03c26b-fbfa-4acd-8588-159efdb858c6`: five groups of 8, 4, 4, 4 and 12 letters or digits.
///
/// Not hexadecimal only: the game takes any letters, and mods use them - Semper Fidelis is
/// `9db218ee-7efa-4b4c-c234-014666n8l33t` (2026-12-08). The groups still catch an ID cut short
/// or pasted with a character too many.
fn is_mod_id(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    groups.iter().map(|group| group.len()).eq([8, 4, 4, 4, 12])
        && groups.iter().all(|group| group.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// A catalogue's text, read: its format, its revision, and its mods.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Catalogue {
    format: u64,
    revision: u64,
    mods: Vec<CatalogueMod>,
}

/// The catalogue: `format` and `revision` before the first block, then every block that says
/// all it must. Without them a text is format 1, revision 0.
fn read(text: &str) -> Catalogue {
    let (mut format, mut revision) = (1, 0);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            break;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().parse().unwrap_or(u64::MAX);
        match name.trim() {
            "format" => format = value,
            "revision" => revision = value,
            _ => {}
        }
    }
    Catalogue {
        format,
        revision,
        mods: parse(text),
    }
}

/// Every block of `text` that says all it must.
fn parse(text: &str) -> Vec<CatalogueMod> {
    let mut mods: Vec<CatalogueMod> = Vec::new();
    let mut open: Option<CatalogueMod> = None;
    let whole = |listed: &CatalogueMod| {
        !listed.name.is_empty() && !listed.id.is_empty() && !listed.download.is_empty()
    };
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(key) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            mods.extend(open.take().filter(whole));
            open = Some(CatalogueMod {
                key: key.trim().to_owned(),
                name: String::new(),
                by: String::new(),
                id: String::new(),
                download: String::new(),
                tags: Vec::new(),
                keywords: Vec::new(),
                changes: String::new(),
            });
            continue;
        }
        let (Some(listed), Some((name, value))) = (open.as_mut(), line.split_once('=')) else {
            continue;
        };
        let value = value.trim().to_owned();
        match name.trim() {
            "name" => listed.name = value,
            "by" => listed.by = value,
            "id" => listed.id = value.to_ascii_lowercase(),
            "download" | DLL_MOD => listed.download = value,
            "tags" => listed.tags = comma_separated(&value),
            "keywords" => listed.keywords = comma_separated(&value),
            "changes" => listed.changes = value,
            _ => {}
        }
    }
    mods.extend(open.filter(whole));
    mods
}

/// The items of a comma-separated line, trimmed, none empty.
fn comma_separated(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The mods the installer is built to offer.
pub fn catalogue() -> Vec<CatalogueMod> {
    parse(CATALOGUE)
}

/// What became of a catalogue fetched from the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueTaken {
    /// Kept: its revision and how many mods it lists. `in_use` when it is the one used now -
    /// not behind the built-in list.
    Kept { revision: u64, mods: usize, in_use: bool },
    /// The same as the one kept already.
    Unchanged,
    /// Not kept, and why: a format this installer does not read, or no whole mod in it.
    Refused(String),
}

impl Core {
    /// The mods the installer offers: the catalogue last fetched, unless the built-in one is
    /// of a later revision - an installer newer than the fetch - or the fetched one cannot be
    /// read. Read from disk each time: it is a few kilobytes, asked for at a click.
    pub(crate) fn offered_mods(&self) -> Vec<CatalogueMod> {
        let built_in = read(CATALOGUE);
        let fetched = std::fs::read_to_string(self.work_dir.join(FETCHED_FILE_NAME))
            .ok()
            .map(|text| read(&text))
            .filter(|fetched| {
                fetched.format <= FORMAT
                    && !fetched.mods.is_empty()
                    && fetched.revision >= built_in.revision
            });
        fetched.unwrap_or(built_in).mods
    }

    /// Keep `text`, a catalogue fetched from the installer's repository, for
    /// [`Self::offered_mods`]: only one this installer reads whole. Written beside and renamed
    /// over, so a write cut short never stands in for the list.
    pub fn take_fetched_catalogue(&self, text: &str) -> CatalogueTaken {
        let fetched = read(text);
        if fetched.format > FORMAT {
            return CatalogueTaken::Refused(format!(
                "format {} - this installer reads format {FORMAT}",
                fetched.format
            ));
        }
        if fetched.mods.is_empty() {
            return CatalogueTaken::Refused("no whole mod in it".to_owned());
        }
        let path = self.work_dir.join(FETCHED_FILE_NAME);
        if std::fs::read_to_string(&path).is_ok_and(|kept| kept == text) {
            return CatalogueTaken::Unchanged;
        }
        let partial = path.with_extension("partial");
        let written = std::fs::create_dir_all(&self.work_dir)
            .and_then(|()| std::fs::write(&partial, text))
            .and_then(|()| std::fs::rename(&partial, &path));
        if let Err(error) = written {
            return CatalogueTaken::Refused(format!("could not keep it: {error}"));
        }
        CatalogueTaken::Kept {
            revision: fetched.revision,
            mods: fetched.mods.len(),
            in_use: fetched.revision >= read(CATALOGUE).revision,
        }
    }
}

/// A mod of the catalogue as its source provider downloaded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedMod {
    /// The folder that holds its `.modinfo`.
    pub root: PathBuf,
    /// What marked this version where it was downloaded from, where the place gives a mark
    /// that can be relied on.
    pub mark: Option<String>,
}

/// Whether its author has another version of a mod the installer downloaded, as far as that
/// can be said without downloading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogueUpdate {
    /// The mark where it is kept is the mark of the version in MODS.
    Newest,
    /// The mark where it is kept is another.
    Available,
    /// The mark where it is kept is the mark of the version kept beside the one in MODS -
    /// the one in MODS was taken back from it. An update puts that one back, with no
    /// download, so it is the only way there: "Update", not a second button.
    AvailableKept,
    /// The place gives no mark that can be relied on, or could not be reached, or the
    /// version in MODS was downloaded before marks were kept: only a download can say.
    Unknown,
}

/// How a mod of the catalogue stands in the MODS folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueStanding {
    /// Not there: it can be downloaded.
    NotDownloaded,
    /// There, and the installer put it there: it can be updated, and taken back to
    /// `previous` - the version the last update replaced - while that is kept.
    Downloaded { version: u32, previous: Option<u32> },
    /// There, and the player put it there: theirs to keep up.
    PlayersOwn { version: u32 },
}

/// A mod of the catalogue, and how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub listed: CatalogueMod,
    pub standing: CatalogueStanding,
}

/// What an update means for saved games made with the version it replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveVerdict {
    /// The mod says it does not affect saved games: they load as before.
    Unaffected,
    /// The mod affects saved games and its version changed. A save names each such mod by ID
    /// and version, and the game loads it only with exactly those.
    Breaks,
    /// The mod affects saved games and its files changed under the same version number: the
    /// game will load the saves, and what they then do is the mod's to say.
    MayBreak,
}

/// What a download did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueOutcome {
    /// The mod was not in MODS, and is now.
    Downloaded { name: String, version: u32 },
    /// What is in MODS is what its author has now: nothing was changed.
    AlreadyNewest { name: String, version: u32 },
    /// Another version went in place of the one there, which is kept.
    Updated {
        name: String,
        from: u32,
        to: u32,
        saves: SaveVerdict,
    },
}

/// What a removal of a mod takes out of the MODS folder (ADR-0031): see
/// [`Core::mod_to_remove`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModToRemove {
    /// The top-level folder of MODS, by name.
    pub folder: String,
    /// The same, as a path.
    pub path: PathBuf,
    /// Every mod in it, by ID and name: the one asked for, and any that share its folder.
    pub mods: Vec<(String, String)>,
}

/// One mod the installer put in MODS.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kept {
    key: String,
    /// Its folder in MODS.
    folder: String,
    version: u32,
    /// The version an update replaced, and its folder's name, kept under [`PREVIOUS_FOLDER`].
    previous: Option<(u32, String)>,
    /// What marked this version where it was downloaded from.
    mark: Option<String>,
    /// The same of the version kept.
    previous_mark: Option<String>,
}

fn record_text(kept: &[Kept]) -> String {
    let mut text = String::new();
    for mod_kept in kept {
        text.push_str(&format!(
            "mod\t{}\t{}\t{}\n",
            mod_kept.key, mod_kept.version, mod_kept.folder
        ));
        if let Some((version, folder)) = &mod_kept.previous {
            text.push_str(&format!("previous\t{}\t{version}\t{folder}\n", mod_kept.key));
        }
        // A mark is a line of its own, written under a version that is none.
        for (kind, mark) in [("mark", &mod_kept.mark), ("previous-mark", &mod_kept.previous_mark)]
        {
            if let Some(mark) = mark.as_ref().filter(|mark| !mark.contains(['\n', '\r'])) {
                text.push_str(&format!("{kind}\t{}\t0\t{mark}\n", mod_kept.key));
            }
        }
    }
    text
}

fn parse_record(text: &str) -> Vec<Kept> {
    let mut kept: Vec<Kept> = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(4, '\t');
        let (kind, key, version, folder) =
            (parts.next(), parts.next(), parts.next(), parts.next());
        let (Some(kind), Some(key), Some(Ok(version)), Some(folder)) =
            (kind, key, version.map(str::parse::<u32>), folder)
        else {
            continue;
        };
        match kind {
            "mod" => kept.push(Kept {
                key: key.to_owned(),
                folder: folder.to_owned(),
                version,
                previous: None,
                mark: None,
                previous_mark: None,
            }),
            "previous" | "mark" | "previous-mark" => {
                if let Some(mod_kept) = kept.iter_mut().find(|mod_kept| mod_kept.key == key) {
                    match kind {
                        "previous" => mod_kept.previous = Some((version, folder.to_owned())),
                        "mark" => mod_kept.mark = Some(folder.to_owned()),
                        _ => mod_kept.previous_mark = Some(folder.to_owned()),
                    }
                }
            }
            _ => {}
        }
    }
    kept
}

/// What an update from `old` to `new` means for saved games made with `old`.
fn save_verdict(old: &Read, new: &Read) -> SaveVerdict {
    match (old.affects_saves || new.affects_saves, old.version == new.version) {
        (false, _) => SaveVerdict::Unaffected,
        (true, false) => SaveVerdict::Breaks,
        (true, true) => SaveVerdict::MayBreak,
    }
}

/// What a mod's `.modinfo` says that an update turns on.
struct Read {
    id: String,
    version: u32,
    name: String,
    affects_saves: bool,
}

fn read_mod(root: &Path) -> Result<Read, InstallError> {
    let refused = |detail: String| {
        refusal(
            "The download is not a mod the game could load, so nothing was changed.".to_owned(),
            detail,
        )
    };
    let path = modinfo::find(root)?
        .ok_or_else(|| refused(format!("{}: no .modinfo in it", root.display())))?;
    let bytes = std::fs::read(&path).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: path.clone(),
        cause,
    })?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let (Some(id), Some(version)) = (modinfo::mod_id(text), modinfo::mod_version(text)) else {
        return Err(refused(format!("{}: no ID or version", path.display())));
    };
    Ok(Read {
        id: id.trim().to_ascii_lowercase(),
        version,
        name: modinfo::mod_name(text).unwrap_or_default().trim().to_owned(),
        // A mod that does not say is taken to: the game takes it so.
        affects_saves: modinfo::property(text, "AffectsSavedGames").as_deref() != Some("0"),
    })
}

/// The folder a mod is given in MODS: its name and version, as the game's own Mods folder
/// names a mod it downloads, without what a Windows folder name cannot hold.
fn folder_name(name: &str, version: u32) -> String {
    let clean: String = name
        .chars()
        .filter(|character| !character.is_control() && !"<>:\"/\\|?*".contains(*character))
        .collect();
    let clean = clean.trim().trim_end_matches('.').trim();
    let clean = if clean.is_empty() { "Mod" } else { clean };
    format!("{clean} (v {version})")
}

/// Every file under `root` with its bytes' checksum, sorted: two trees are the same mod when
/// these are.
fn tree_digest(root: &Path) -> Result<Vec<(String, String)>, InstallError> {
    fn walk(
        root: &Path,
        dir: &Path,
        found: &mut Vec<(String, String)>,
    ) -> Result<(), InstallError> {
        for path in tree::sorted_entries(dir)? {
            if path.is_dir() {
                walk(root, &path, found)?;
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let digest = crate::sha256::sha256_hex_of_file(&path).map_err(|cause| {
                InstallError::Deployment {
                    action: "read",
                    path: path.clone(),
                    cause,
                }
            })?;
            found.push((relative, digest));
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(root, root, &mut found)?;
    // With parts left out (ADR-0029) the mod is compared as it came: the `.modinfo` kept
    // beside the one the game reads stands for it.
    if let Some((modinfo, kept)) = crate::parts::as_it_came(root) {
        let name_of = |path: &Path| {
            path.strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/")
        };
        let (modinfo, kept) = (name_of(&modinfo), name_of(&kept));
        if let Some(digest) = found
            .iter()
            .find(|(name, _)| *name == kept)
            .map(|(_, digest)| digest.clone())
        {
            found.retain(|(name, _)| *name != kept);
            for (name, held) in &mut found {
                if *name == modinfo {
                    held.clone_from(&digest);
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

fn refusal(message: String, detail: impl Into<String>) -> InstallError {
    InstallError::UnsupportedConfiguration {
        message,
        detail: detail.into(),
    }
}

/// Move a folder: a rename where that is one, a copy and a removal across two disks - the
/// installer's folder and the game's Documents are often on different ones.
fn move_folder(from: &Path, to: &Path) -> Result<(), InstallError> {
    tree::remove_if_present(to)?;
    if let Some(parent) = to.parent() {
        tree::create_dir_all(parent)?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    tree::copy_all(from, to)?;
    tree::remove_if_present(from)
}

impl Core {
    fn catalogue_kept_folder(&self) -> PathBuf {
        self.work_dir
            .join(crate::AppDataStore::KEPT_ON_CLEAR)
            .join(KEPT_FOLDER)
    }

    fn catalogue_record(&self) -> PathBuf {
        self.catalogue_kept_folder().join(RECORD_FILE_NAME)
    }

    fn catalogue_kept(&self) -> Vec<Kept> {
        parse_record(&std::fs::read_to_string(self.catalogue_record()).unwrap_or_default())
    }

    fn write_catalogue_kept(&self, kept: &[Kept]) -> Result<(), InstallError> {
        tree::create_dir_all(&self.catalogue_kept_folder())?;
        tree::write_file(&self.catalogue_record(), record_text(kept).as_bytes())
    }

    fn previous_of(&self, key: &str, folder: &str) -> PathBuf {
        self.catalogue_kept_folder()
            .join(PREVIOUS_FOLDER)
            .join(key)
            .join(folder)
    }

    /// The catalogue, each mod with how it stands in `list` - the MODS folder as last read.
    pub fn catalogue_mods(&self, folders: &GameFolders, list: &LaunchList) -> Vec<CatalogueEntry> {
        let kept = self.catalogue_kept();
        self.offered_mods()
            .into_iter()
            .map(|listed| {
                let there = list.mods().iter().find(|found| found.id == listed.id);
                let ours = kept.iter().find(|mod_kept| {
                    mod_kept.key == listed.key && folders.mods.join(&mod_kept.folder).is_dir()
                });
                let standing = match (there, ours) {
                    (Some(found), Some(mod_kept))
                        if found.folder.split('/').next() == Some(mod_kept.folder.as_str()) =>
                    {
                        CatalogueStanding::Downloaded {
                            version: found.version,
                            previous: mod_kept
                                .previous
                                .as_ref()
                                .filter(|(_, folder)| {
                                    self.previous_of(&listed.key, folder).is_dir()
                                })
                                .map(|(version, _)| *version),
                        }
                    }
                    (Some(found), _) => CatalogueStanding::PlayersOwn {
                        version: found.version,
                    },
                    (None, _) => CatalogueStanding::NotDownloaded,
                };
                CatalogueEntry { listed, standing }
            })
            .collect()
    }

    /// Whether the author of each mod the installer downloaded has another version, asked
    /// of where the mod is kept without downloading it: a few hundred bytes a mod, all asked
    /// at once. By key. Not for a thread that draws.
    pub fn catalogue_updates(&self, folders: &GameFolders) -> Vec<(String, CatalogueUpdate)> {
        let listed = self.offered_mods();
        let kept: Vec<(CatalogueMod, Option<String>, Option<String>)> = self
            .catalogue_kept()
            .into_iter()
            .filter(|mod_kept| folders.mods.join(&mod_kept.folder).is_dir())
            .filter_map(|mod_kept| {
                let listed = listed.iter().find(|listed| listed.key == mod_kept.key)?;
                let beside = self.kept_beside(&mod_kept).then_some(mod_kept.previous_mark).flatten();
                Some((listed.clone(), mod_kept.mark, beside))
            })
            .collect();
        std::thread::scope(|scope| {
            let asked: Vec<_> = kept
                .iter()
                .map(|(listed, mark, beside)| {
                    scope.spawn(move || {
                        // A version without a mark cannot be compared: not asked at all.
                        let there = mark
                            .as_ref()
                            .and_then(|_| self.source_provider.catalogue_mod_mark(listed));
                        match (mark, there) {
                            (Some(here), Some(there)) if *here == there => CatalogueUpdate::Newest,
                            (Some(_), Some(there)) if beside.as_ref() == Some(&there) => {
                                CatalogueUpdate::AvailableKept
                            }
                            (Some(_), Some(_)) => CatalogueUpdate::Available,
                            _ => CatalogueUpdate::Unknown,
                        }
                    })
                })
                .collect();
            kept.iter()
                .zip(asked)
                .map(|((listed, _, _), answer)| {
                    (
                        listed.key.clone(),
                        answer.join().unwrap_or(CatalogueUpdate::Unknown),
                    )
                })
                .collect()
        })
    }

    /// Download the newest version of the catalogue's mod `key` into the MODS folder: new
    /// there, or in place of the version the installer put there before, which is kept to go
    /// back to. A mod of that ID the player put in MODS is refused, never replaced. The MODS
    /// folder is not touched before the download is whole, unpacked and seen to be that mod.
    /// Never called while the game runs.
    pub fn download_catalogue_mod(
        &self,
        key: &str,
        folders: &GameFolders,
        progress: &ProgressReporter,
    ) -> Result<CatalogueOutcome, InstallError> {
        let listed = self.offered_mods()
            .into_iter()
            .find(|listed| listed.key == key)
            .ok_or_else(|| {
                refusal(
                    "That mod is not one the installer offers.".to_owned(),
                    format!("catalogue: no mod {key:?}"),
                )
            })?;
        let mut kept = self.catalogue_kept();
        let ours = kept
            .iter()
            .position(|mod_kept| mod_kept.key == key)
            .filter(|at| folders.mods.join(&kept[*at].folder).is_dir());
        // The player's own copy is the player's: found by its ID, wherever in MODS it is.
        if let Some(theirs) = LaunchList::of(folders)
            .mods()
            .iter()
            .find(|found| found.id == listed.id)
            && ours.is_none_or(|at| theirs.folder.split('/').next() != Some(kept[at].folder.as_str()))
        {
            return Err(refusal(
                format!(
                    "{} is already in the MODS folder, in \"{}\", and the installer did not \
                     put it there. It is left as it is. To have the installer download and \
                     update it, remove that folder.",
                    listed.name, theirs.folder
                ),
                format!("catalogue: {key} is the player's own, in {}", theirs.folder),
            ));
        }

        // The newest where it is kept is the version kept beside the one in MODS, which was
        // taken back from it: that is put back, with no download, and the update is the same
        // as one downloaded (owner, 2026-12-11: "Update" and "Revert" were two buttons for
        // one thing).
        if let Some(at) = ours
            && self.kept_beside(&kept[at])
            && let Some((_, beside_folder)) = kept[at].previous.clone()
            && let Some(beside) = kept[at].previous_mark.clone()
            && kept[at].mark.as_ref() != Some(&beside)
            && self.source_provider.catalogue_mod_mark(&listed).as_ref() == Some(&beside)
        {
            let current = folders.mods.join(&kept[at].folder);
            let old = read_mod(&current)?;
            let new = read_mod(&self.previous_of(key, &beside_folder))?;
            let name = if new.name.is_empty() {
                listed.name.clone()
            } else {
                new.name.clone()
            };
            if !progress.commit() {
                return Err(InstallError::Cancelled);
            }
            progress.report(
                Stage::Sync,
                format!("Putting the newest {name} back into the MODS folder and keeping this one."),
            );
            // The parts left out of the one there are left out of the new one too, as in a
            // download.
            let left_out = crate::parts::left_out(&current);
            let (to, from) = self.swap_kept(key, folders, &mut kept, at)?;
            crate::parts::leave_out(&folders.mods.join(&kept[at].folder), &left_out)?;
            return Ok(CatalogueOutcome::Updated {
                name,
                from,
                to,
                saves: save_verdict(&old, &new),
            });
        }

        let (unpacked, mark) = match self.source_provider.fetch_catalogue_mod(&listed, progress) {
            Ok(fetched) => (fetched.root, fetched.mark),
            Err(_) if progress.is_cancelled() => return Err(InstallError::Cancelled),
            Err(error) => return Err(InstallError::Fetch(error)),
        };
        // A download that is refused is not kept: it is of no use, and can be large.
        let refused = |why: InstallError| {
            let _ = tree::remove_if_present(&unpacked);
            why
        };
        let new = read_mod(&unpacked).map_err(refused)?;
        if new.id != listed.id {
            return Err(refused(refusal(
                format!(
                    "The download for {} is a different mod, so nothing was changed. The \
                     author may have moved it.",
                    listed.name
                ),
                format!(
                    "catalogue: {key} names mod {}, the download is {} ({})",
                    listed.id, new.id, new.name
                ),
            )));
        }
        let name = if new.name.is_empty() {
            listed.name.clone()
        } else {
            new.name.clone()
        };
        let folder = folder_name(&name, new.version);
        let destination = folders.mods.join(&folder);
        // From here the MODS folder is written, which is seconds and never left half done: a
        // cancel that came before stops it, one that comes after is too late.
        if !progress.commit() {
            return Err(refused(InstallError::Cancelled));
        }

        let Some(at) = ours else {
            // A folder of that name the installer did not make is not written over.
            if destination.exists() {
                return Err(refused(refusal(
                    format!(
                        "The MODS folder already has a folder \"{folder}\" that the installer \
                         did not put there, so {name} was not added. Remove or rename that \
                         folder and download again."
                    ),
                    format!("catalogue: {} exists", destination.display()),
                )));
            }
            progress.report(Stage::Sync, format!("Putting {name} into the MODS folder."));
            move_folder(&unpacked, &destination)?;
            kept.retain(|mod_kept| mod_kept.key != key);
            kept.push(Kept {
                key: key.to_owned(),
                folder,
                version: new.version,
                previous: None,
                mark,
                previous_mark: None,
            });
            self.write_catalogue_kept(&kept)?;
            return Ok(CatalogueOutcome::Downloaded {
                name,
                version: new.version,
            });
        };

        let current = folders.mods.join(&kept[at].folder);
        let old = read_mod(&current)?;
        if tree_digest(&current)? == tree_digest(&unpacked)? {
            tree::remove_if_present(&unpacked)?;
            // The mark of now is the mark of these files: kept for the next look.
            if kept[at].mark != mark {
                kept[at].mark = mark;
                self.write_catalogue_kept(&kept)?;
            }
            return Ok(CatalogueOutcome::AlreadyNewest {
                name,
                version: old.version,
            });
        }
        progress.report(
            Stage::Sync,
            format!("Putting the new {name} into the MODS folder and keeping the old one."),
        );
        // The one there is kept first; an older kept one makes way for it.
        if let Some((_, older)) = &kept[at].previous {
            tree::remove_if_present(&self.previous_of(key, older))?;
        }
        let old_folder = kept[at].folder.clone();
        // The parts left out of the one there are left out of the new one too.
        let left_out = crate::parts::left_out(&current);
        move_folder(&current, &self.previous_of(key, &old_folder))?;
        if destination.exists() {
            // Nothing is lost: what was there is put back before the refusal.
            move_folder(&self.previous_of(key, &old_folder), &current)?;
            return Err(refusal(
                format!(
                    "The MODS folder already has a folder \"{folder}\" that the installer did \
                     not put there, so {name} was not updated."
                ),
                format!("catalogue: {} exists", destination.display()),
            ));
        }
        move_folder(&unpacked, &destination)?;
        crate::parts::leave_out(&destination, &left_out)?;
        kept[at] = Kept {
            key: key.to_owned(),
            folder,
            version: new.version,
            previous: Some((old.version, old_folder)),
            mark,
            previous_mark: kept[at].mark.take(),
        };
        self.write_catalogue_kept(&kept)?;
        Ok(CatalogueOutcome::Updated {
            name,
            from: old.version,
            to: new.version,
            saves: save_verdict(&old, &new),
        })
    }

    /// The folder of the MODS folder a removal of mod `id` takes, and the mods in it (ADR-0031):
    /// the mod's own top-level folder, whole, with any other mod that shares it. Refused for a
    /// mod the installer deploys - Uninstall's - for a Claimed Folder, and for a mod whose files
    /// lie loose in MODS itself, which has no folder to take.
    pub fn mod_to_remove(&self, folders: &GameFolders, list: &LaunchList, id: &str) -> Result<ModToRemove, InstallError> {
        let Some(found) = list.mods().iter().find(|found| found.id == id) else {
            return Err(refusal(
                "That mod is no longer in the MODS folder.".to_owned(),
                format!("remove: no mod {id} in the list"),
            ));
        };
        if !list.own_mods().any(|own| own.id == id) {
            return Err(refusal(
                format!(
                    "The installer manages {}. To remove it, press 'Uninstall' under 'More \
                     options'.",
                    found.name
                ),
                format!("remove: {id} is managed"),
            ));
        }
        let top = found.folder.split('/').next().unwrap_or_default();
        let single = Path::new(top).components().count() == 1
            && matches!(
                Path::new(top).components().next(),
                Some(std::path::Component::Normal(_))
            );
        if top.is_empty() || !single {
            return Err(refusal(
                format!(
                    "The files of {} are loose in the MODS folder, not in a folder of their \
                     own. Remove them by hand.",
                    found.name
                ),
                format!("remove: {id} is at {:?}", found.folder),
            ));
        }
        if crate::claimed::ClaimedFolder::ALL
            .iter()
            .any(|claimed| claimed.folder_names().contains(&top))
        {
            return Err(refusal(
                format!(
                    "The installer manages \"{top}\". To remove it, press 'Uninstall' under \
                     'More options'."
                ),
                format!("remove: {top} is a Claimed Folder"),
            ));
        }
        let path = folders.mods.join(top);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() || metadata.file_type().is_symlink() => {}
            _ => {
                return Err(refusal(
                    format!("The folder \"{top}\" is no longer in the MODS folder."),
                    format!("remove: {} is not a folder", path.display()),
                ));
            }
        }
        let names = list
            .mods()
            .iter()
            .filter(|listed| listed.folder.split('/').next() == Some(top))
            .map(|listed| (listed.id.clone(), listed.name.clone()))
            .collect();
        Ok(ModToRemove {
            folder: top.to_owned(),
            path,
            mods: names,
        })
    }

    /// Remove `to_remove` from the MODS folder by `to_trash`, which moves a folder to the
    /// system's trash and nothing else (ADR-0031): the player's mods are never deleted outright.
    /// A mod the installer downloaded is forgotten with its folder, and the version an update
    /// had kept of it goes too. Never called while the game runs.
    pub fn remove_mod(
        &self,
        to_remove: &ModToRemove,
        to_trash: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<(), InstallError> {
        to_trash(&to_remove.path).map_err(|why| {
            refusal(
                format!(
                    "\"{}\" could not be moved to the trash and is still in the MODS folder: \
                     {why}",
                    to_remove.folder
                ),
                format!("remove: {}: {why}", to_remove.path.display()),
            )
        })?;
        let mut kept = self.catalogue_kept();
        let forgotten: Vec<Kept> = kept
            .iter()
            .filter(|mod_kept| mod_kept.folder == to_remove.folder)
            .cloned()
            .collect();
        if !forgotten.is_empty() {
            kept.retain(|mod_kept| mod_kept.folder != to_remove.folder);
            self.write_catalogue_kept(&kept)?;
            for mod_kept in &forgotten {
                if let Some((_, older)) = &mod_kept.previous {
                    tree::remove_if_present(&self.previous_of(&mod_kept.key, older))?;
                }
            }
        }
        Ok(())
    }

    /// Take the last update of the catalogue's mod `key` back: the version it replaced goes
    /// into MODS again, and the one there is kept in its stead, so this can be undone the
    /// same way. The versions: the one now in MODS, and the one taken out. Never called while
    /// the game runs.
    pub fn revert_catalogue_mod(
        &self,
        key: &str,
        folders: &GameFolders,
    ) -> Result<(u32, u32), InstallError> {
        let nothing_kept = || {
            refusal(
                "There is no earlier version of that mod to go back to.".to_owned(),
                format!("catalogue: nothing kept for {key:?}"),
            )
        };
        let mut kept = self.catalogue_kept();
        let at = kept
            .iter()
            .position(|mod_kept| mod_kept.key == key)
            .filter(|at| self.kept_beside(&kept[*at]))
            .ok_or_else(nothing_kept)?;
        self.swap_kept(key, folders, &mut kept, at)
    }

    /// Whether the version an update replaced is still kept beside `mod_kept`.
    fn kept_beside(&self, mod_kept: &Kept) -> bool {
        mod_kept
            .previous
            .as_ref()
            .is_some_and(|(_, folder)| self.previous_of(&mod_kept.key, folder).is_dir())
    }

    /// The version kept beside `kept[at]` into MODS, and the one there kept in its stead: the
    /// versions now in MODS and taken out. The record is written.
    fn swap_kept(
        &self,
        key: &str,
        folders: &GameFolders,
        kept: &mut [Kept],
        at: usize,
    ) -> Result<(u32, u32), InstallError> {
        let Some((back_to, back_folder)) = kept[at].previous.clone() else {
            return Err(refusal(
                "There is no other version of that mod kept.".to_owned(),
                format!("catalogue: nothing kept for {key:?}"),
            ));
        };
        let stored = self.previous_of(key, &back_folder);
        let (now, now_folder) = (kept[at].version, kept[at].folder.clone());
        let current = folders.mods.join(&now_folder);
        let destination = folders.mods.join(&back_folder);
        // Out of MODS first, so the two never stand there together: the game would list both.
        let aside = self
            .catalogue_kept_folder()
            .join(PREVIOUS_FOLDER)
            .join(key)
            .join(".taken-out");
        move_folder(&current, &aside)?;
        if let Err(error) = move_folder(&stored, &destination) {
            move_folder(&aside, &current)?;
            return Err(error);
        }
        move_folder(&aside, &self.previous_of(key, &now_folder))?;
        kept[at] = Kept {
            key: key.to_owned(),
            folder: back_folder,
            version: back_to,
            previous: Some((now, now_folder)),
            // Each version keeps its mark, and the next look says which is the newest.
            mark: kept[at].previous_mark.take(),
            previous_mark: kept[at].mark.take(),
        };
        self.write_catalogue_kept(kept)?;
        Ok((back_to, now))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_the_installer_is_built_with_is_whole() {
        assert!(!catalogue().is_empty());
        // The rules the mods list's repository holds every change to.
        assert_eq!(check_catalogue(CATALOGUE, None), Vec::<String>::new());
    }

    /// What a launcher would get wrong is said, a sentence each, by where it is.
    #[test]
    fn a_broken_catalogue_is_told_what_is_wrong() {
        let good = "format = 1\nrevision = 2\n\n[a]\nname = A\ntags = UI\nby = Someone\n\
                    id = 9c03c26b-fbfa-4acd-8588-159efdb858c6\n\
                    download = https://github.com/someone/a\n";
        assert_eq!(check_catalogue(good, None), Vec::<String>::new());
        let problems = |text: &str| check_catalogue(text, None).join(" | ");
        assert!(problems(&good.replace("tags = UI", "tags = Maps")).contains("must be one of"));
        assert!(problems(&good.replace("name = A\n", "")).contains("no \"name\""));
        assert!(problems(&good.replace("9c03c26b-", "9c03c26b")).contains("not a mod ID"));
        assert!(problems(&good.replace("8588-", "8588_")).contains("not a mod ID"));
        // The game takes letters past f, and a mod uses them.
        let lettered = good.replace(
            "9c03c26b-fbfa-4acd-8588-159efdb858c6",
            "9db218ee-7efa-4b4c-c234-014666n8l33t",
        );
        assert!(!problems(&lettered).contains("not a mod ID"), "{}", problems(&lettered));
        let dropbox = good.replace(
            "https://github.com/someone/a",
            "https://www.dropbox.com/scl/fo/a?dl=1",
        );
        assert!(problems(&dropbox).contains("CivFanatics thread"));
        assert!(problems(&good.replace("format = 1", "format = 2")).contains("must stay 1"));
        // Changed, its revision not raised; and raised.
        let changed = good.replace("name = A", "name = B");
        assert!(check_catalogue(&changed, Some(good)).join(" ").contains("above 2"));
        let raised = changed.replace("revision = 2", "revision = 3");
        assert_eq!(check_catalogue(&raised, Some(good)), Vec::<String>::new());
    }

    /// A GitHub mod's changes are its releases; another's, the page its block names; a mod
    /// with neither has none.
    #[test]
    fn the_page_of_a_mods_changes() {
        let mut listed = CatalogueMod {
            key: "a".to_owned(),
            name: "A".to_owned(),
            by: "Someone".to_owned(),
            id: String::new(),
            download: "https://github.com/someone/A-Mod/".to_owned(),
            tags: Vec::new(),
            keywords: Vec::new(),
            changes: String::new(),
        };
        assert_eq!(
            listed.changes_page().as_deref(),
            Some("https://github.com/someone/A-Mod/releases")
        );
        listed.download = "https://www.dropbox.com/scl/fo/abc?dl=1".to_owned();
        assert_eq!(listed.changes_page(), None);
        listed.changes = "https://forums.civfanatics.com/threads/a.1/".to_owned();
        assert_eq!(
            listed.changes_page().as_deref(),
            Some("https://forums.civfanatics.com/threads/a.1/")
        );
    }

    #[test]
    fn tags_are_read_in_order_with_commas_between() {
        let mods = parse(
            "[one]\nname = One\nid = a\ndownload = https://example.invalid/1\n\
             tags = Visual , UI,,\n[two]\nname = Two\nid = b\ndownload = https://x.invalid/2\n",
        );
        assert_eq!(mods[0].tags, ["Visual", "UI"]);
        assert!(mods[1].tags.is_empty());
    }

    #[test]
    fn a_block_that_does_not_say_all_it_must_is_left_out() {
        let mods = parse(
            "# a comment\n[one]\nname = One\nid = ABC\ndownload = https://example.invalid/1\n\
             [no-download]\nname = Two\nid = def\n[three]\nname = Three\nby = Someone\n\
             id = ghi\ndownload = https://example.invalid/3\nunknown = kept out\n",
        );
        assert_eq!(
            mods.iter().map(|listed| listed.key.as_str()).collect::<Vec<_>>(),
            ["one", "three"]
        );
        assert_eq!(mods[0].id, "abc");
        assert_eq!(mods[1].by, "Someone");
    }

    #[test]
    fn a_record_is_read_back_as_it_was_written() {
        let kept = vec![
            Kept {
                key: "one".to_owned(),
                folder: "One (v 3)".to_owned(),
                version: 3,
                previous: Some((2, "One (v 2)".to_owned())),
                mark: Some("https://example.invalid/one.zip \"etag of 3\"".to_owned()),
                previous_mark: Some("etag of 2".to_owned()),
            },
            Kept {
                key: "two".to_owned(),
                folder: "Two (v 1)".to_owned(),
                version: 1,
                previous: None,
                mark: None,
                previous_mark: None,
            },
        ];
        assert_eq!(parse_record(&record_text(&kept)), kept);
        assert_eq!(parse_record("nonsense\nmod\tone\tnot a number\tfolder\n"), Vec::new());
    }

    #[test]
    fn a_folder_is_named_as_windows_can_hold_it() {
        assert_eq!(
            folder_name("(overhaul) More Wonders for VP", 24),
            "(overhaul) More Wonders for VP (v 24)"
        );
        assert_eq!(folder_name("What: a \"mod\"? <yes>.", 2), "What a mod yes (v 2)");
        assert_eq!(folder_name("  ", 1), "Mod (v 1)");
    }
}
