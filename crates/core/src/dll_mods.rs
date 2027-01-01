//! DLL mods: mods that change the source code of the game's DLL (ADR-0048).
//!
//! The game loads one DLL, so mods that change it are joined in their source: each brings the
//! files of the DLL's source it changed, those are merged over the source the install is built
//! from, and one DLL is compiled from the result.
//!
//! A DLL mod is an ordinary mod folder in MODS with a folder [`DLL_SOURCE_FOLDER`] beside its
//! `.modinfo`. In it: [`DESCRIPTOR`], which says what the mod was made for; whole copies of the
//! source files it changed or added, at their paths in the source; and, when it changes how the
//! DLL talks to the 64-bit patch's own programs, those programs in [`PARTS_FOLDER`], built from
//! the same source. Players cannot build them: their build needs things the patch does not
//! publish. And, so that nobody has to compile while it is the only such mod, the DLL its author
//! compiled from that source, in [`READY_FOLDER`].
//!
//! Nothing is resolved beyond what git's own merge resolves. What it cannot merge is refused with
//! the mods and the file named, before the game is touched.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::boundaries::{SourceMerge, SourceProvider};
use crate::configuration::{DllSource, FortyThreeCivs, InstallConfiguration, Patch64Choice};
use crate::error::InstallError;
use crate::modinfo;
use crate::patch64::offer::{offer, vp_version};
use crate::patch64::{Patch64Catalog, Patch64Offer};
use crate::progress::{ProgressReporter, Stage};
use crate::tree;

/// The folder of a mod that makes it a DLL mod. Never deployed: the game has no use for it.
pub(crate) const DLL_SOURCE_FOLDER: &str = "DllSource";
/// `key = value` lines, `#` comments.
const DESCRIPTOR: &str = "dll-mod.txt";
const PARTS_FOLDER: &str = "parts";
const READY_FOLDER: &str = "ready";
/// The ready-made DLLs in [`READY_FOLDER`]: the number of civilizations each is compiled for, as
/// the descriptor names it, and its file.
const READY_DLLS: [(&str, FortyThreeCivs, &str); 2] = [
    ("22", FortyThreeCivs::Disabled, "CvGameCore_Expansion2_x64.dll"),
    ("43", FortyThreeCivs::Enabled, "CvGameCore_Expansion2_x64_43_civs.dll"),
];
/// The descriptor's format this launcher reads.
const FORMAT: &str = "1";

/// The source file that lists what is compiled.
const SOURCE_LIST: &str = "build_vp_clang.py";
/// The game core itself: the only folder a mod without programs of its own may change.
const CORE_FOLDER: &str = "CvGameCoreDLL_Expansion2/";
/// The other folders the DLL is built from. The patch's programs are built from them too.
const SHARED_FOLDERS: [&str; 6] = [
    "CvGameCoreDLLUtil/",
    "CvGameDatabase/",
    "CvLocalization/",
    "CvWorldBuilderMap/",
    "FirePlace/",
    "ThirdPartyLibs/",
];
/// What of the game core the patch's programs include as well.
const SHARED_CORE_FILES: [&str; 2] = [
    "CvGameCoreDLL_Expansion2/CvGameCoreDLLPCH.h",
    "CvGameCoreDLL_Expansion2/CvOutOfProcessInterface.h",
];

/// The programs of the 64-bit patch a mod can bring: the name in [`PARTS_FOLDER`], and the place
/// in the patch's pack.
const PARTS: [(&str, &str); 5] = [
    ("VP64Server.exe", "VP64/VP64Server.exe"),
    ("CvGameCore_Expansion2.dll", "CvGameCore_Expansion2.dll"),
    ("vp64helper.exe", "vp64helper.exe"),
    ("shell_composite.dll", "shell_composite.dll"),
    ("shell_composite.ini", "shell_composite.ini"),
];

/// A mod that changes the DLL, as its folder describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DllMod {
    /// Its folder in MODS.
    pub folder: String,
    /// As the Mods menu shows it.
    pub name: String,
    /// Lowercase. With the version, what puts the mods in one order on every computer.
    id: String,
    version: u32,
    /// Its [`DLL_SOURCE_FOLDER`].
    root: PathBuf,
    /// The release of the 64-bit patch its source was made from (`0.1b9h3`).
    pub made_for: String,
    /// The commit of the patch's repository that source is at: what its files are compared with.
    commit: String,
    /// The files it changes or adds, as paths in the source with `/`, sorted.
    files: Vec<String>,
    /// The files it takes out.
    deleted: Vec<String>,
    parts: Vec<Part>,
    ready: Vec<Ready>,
}

/// The DLL with this mod and no other in it, compiled by the mod's author for the release the mod
/// is made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ready {
    civs: FortyThreeCivs,
    /// [`Merged::tag`] of the source it was compiled from, which is in its version: the same as
    /// in a DLL a player compiles from that source.
    pub tag: String,
    /// [`source_digest`] of the mod it was compiled from.
    source: String,
    pub path: PathBuf,
    sha256: String,
}

/// A program of the 64-bit patch, built by the mod's author.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Part {
    /// Its place in the patch's pack.
    pub place: &'static str,
    pub path: PathBuf,
    sha256: String,
}

impl DllMod {
    pub(crate) fn brings_programs(&self) -> bool {
        !self.parts.is_empty()
    }

    pub(crate) fn parts(&self) -> &[Part] {
        &self.parts
    }

    fn file(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

/// Whether the MODS folder `folder` holds a DLL mod. Cheap: the page asks it every two seconds.
pub(crate) fn is_dll_mod(folder: &Path) -> bool {
    if folder.join(DLL_SOURCE_FOLDER).is_dir() {
        return true;
    }
    // A download unpacked into a folder of its own.
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.path().join(DLL_SOURCE_FOLDER).is_dir())
    })
}

/// The DLL mod in `mods/<folder>`: `None` when there is none, and why not when it cannot be
/// used, as a clause ("its ... is ...").
pub(crate) fn read(mods: &Path, folder: &str) -> Option<Result<DllMod, String>> {
    let path = mods.join(folder);
    if !is_dll_mod(&path) {
        return None;
    }
    let roots: Vec<PathBuf> = modinfo::mod_roots(&path)
        .unwrap_or_default()
        .into_iter()
        .filter(|root| root.join(DLL_SOURCE_FOLDER).is_dir())
        .collect();
    match roots.as_slice() {
        // Not beside a `.modinfo`: not a mod's.
        [] => None,
        [root] => Some(read_root(folder, root)),
        _ => Some(Err(
            "its folder holds more than one mod that changes the game's DLL: give each a folder \
             of its own in MODS"
                .to_owned(),
        )),
    }
}

fn read_root(folder: &str, mod_root: &Path) -> Result<DllMod, String> {
    let modinfo_text = modinfo::find(mod_root)
        .ok()
        .flatten()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .ok_or("its .modinfo file cannot be read")?;
    let root = mod_root.join(DLL_SOURCE_FOLDER);
    let text = std::fs::read_to_string(root.join(DESCRIPTOR))
        .map_err(|_| format!("its {DLL_SOURCE_FOLDER} folder has no readable {DESCRIPTOR}"))?;
    let lines: Vec<(&str, &str)> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            line.split_once('=')
                .map(|(key, value)| (key.trim(), value.trim()))
                .ok_or_else(|| format!("its {DESCRIPTOR} has a line without \"=\": {line}"))
        })
        .collect::<Result<_, _>>()?;
    let value = |wanted: &str| {
        lines
            .iter()
            .find(|(key, _)| *key == wanted)
            .map(|(_, value)| *value)
            .filter(|value| !value.is_empty())
    };
    // The format first: what a newer one adds is not for this launcher to guess at.
    if value("format") != Some(FORMAT) {
        return Err("it is made for a newer version of this launcher".to_owned());
    }
    let missing = |key: &str| format!("its {DESCRIPTOR} has no \"{key}\" line");
    let made_for = value("made-for").ok_or_else(|| missing("made-for"))?.to_owned();
    let commit = value("commit").ok_or_else(|| missing("commit"))?.to_owned();
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("the commit in its {DESCRIPTOR} is not 40 hexadecimal digits"));
    }
    let mut deleted = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    let mut ready: Vec<Ready> = Vec::new();
    for (key, value) in &lines {
        match *key {
            "delete" => {
                let path = value.replace('\\', "/");
                check_source_path(&path)?;
                deleted.push(path);
            }
            "part" => {
                let part = read_part(&root, value)?;
                if parts.iter().any(|other| other.place == part.place) {
                    return Err(format!("its {DESCRIPTOR} names {} twice", part.place));
                }
                parts.push(part);
            }
            "dll" => {
                let this = read_ready(&root, value)?;
                if ready.iter().any(|other| other.civs == this.civs) {
                    return Err(format!("its {DESCRIPTOR} names two ready-made DLLs of one kind"));
                }
                ready.push(this);
            }
            // For the player to read, and for this launcher to know already: every DLL mod
            // needs the 64-bit patch for now.
            "format" | "made-for" | "commit" | "needs-64-bit" => {}
            // A rule this launcher does not know could be the one that matters.
            _ => return Err(format!("its {DESCRIPTOR} has an unknown line \"{key}\"")),
        }
    }
    let mut files = Vec::new();
    source_files(&root, "", &mut files)?;
    files.sort_unstable();
    for file in &files {
        check_source_path(file)?;
        if deleted.iter().any(|gone| gone.eq_ignore_ascii_case(file)) {
            return Err(format!("it both brings and deletes {file}"));
        }
    }
    if files.is_empty() && deleted.is_empty() && parts.is_empty() {
        return Err(format!("its {DLL_SOURCE_FOLDER} folder changes nothing"));
    }
    if let Some(shared) = files.iter().chain(&deleted).find(|file| is_shared(file))
        && parts.is_empty()
    {
        return Err(format!(
            "it changes {shared}, which the programs of the 64-bit patch are built from too, and \
             does not bring those programs"
        ));
    }
    Ok(DllMod {
        folder: folder.to_owned(),
        name: modinfo::mod_name(&modinfo_text).unwrap_or_else(|| folder.to_owned()),
        id: modinfo::mod_id(&modinfo_text)
            .unwrap_or_default()
            .to_ascii_lowercase(),
        version: modinfo::mod_version(&modinfo_text).unwrap_or_default(),
        root,
        made_for,
        commit: commit.to_ascii_lowercase(),
        files,
        deleted,
        parts,
        ready,
    })
}

/// `dll = <22 or 43> <tag> <digest of the mod's source> <SHA-256 of the DLL>`, as
/// [`write_ready`] writes it.
fn read_ready(root: &Path, value: &str) -> Result<Ready, String> {
    let unreadable = || format!("its {DESCRIPTOR} has a \"dll\" line that cannot be read: {value}");
    let words: Vec<&str> = value.split_whitespace().collect();
    let [civs, tag, source, sha256] = words.as_slice() else {
        return Err(unreadable());
    };
    let hexadecimal = |text: &str, length: usize| {
        text.len() == length && text.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    // The tag goes into the pack's manifest as it is.
    if !(hexadecimal(tag, 8) && hexadecimal(source, 64) && hexadecimal(sha256, 64)) {
        return Err(unreadable());
    }
    let (_, civs, name) = READY_DLLS
        .into_iter()
        .find(|(known, ..)| known == civs)
        .ok_or_else(unreadable)?;
    let path = modinfo::resolve_case_insensitive(&root.join(READY_FOLDER), name)
        .ok_or_else(|| format!("its {READY_FOLDER} folder has no {name}"))?;
    Ok(Ready {
        civs,
        tag: tag.to_ascii_lowercase(),
        source: source.to_ascii_lowercase(),
        path,
        sha256: sha256.to_ascii_lowercase(),
    })
}

/// What a ready-made DLL was compiled from: the mod's source, whatever line ends it is kept in,
/// and the commit its changes are told against.
fn source_digest(this: &DllMod) -> Result<String, InstallError> {
    let mut lines = Vec::new();
    for file in &this.files {
        let text = unix_ends(&read_file(&this.file(file))?);
        let hash = crate::sha256::sha256_hex(&text);
        lines.push(format!("{}\t{hash}\n", file.to_ascii_lowercase()));
    }
    for file in &this.deleted {
        lines.push(format!("{}\tdeleted\n", file.to_ascii_lowercase()));
    }
    lines.sort_unstable();
    let whole = format!("{}\n{}", this.commit, lines.concat());
    Ok(crate::sha256::sha256_hex(whole.as_bytes()))
}

/// The ready-made DLL an install of `configuration` with exactly `mods` takes, going by what the
/// mod says of it: only where the mod is the only one that changes the DLL, `release` is the one
/// it is made for, and the player did not ask to compile. With anything else in it the DLL would
/// be another, so it is compiled.
pub(crate) fn ready_dll<'a>(
    mods: &[&'a DllMod],
    configuration: &InstallConfiguration,
    release: &str,
) -> Option<&'a Ready> {
    let [this] = mods else {
        return None;
    };
    if configuration.dll_source == DllSource::AlwaysCompile || this.made_for != release {
        return None;
    }
    this.ready.iter().find(|ready| ready.civs == configuration.forty_three_civs)
}

/// Whether the DLL of an install of `configuration` with exactly `mods` has to be compiled, as
/// far as `catalog` tells.
pub(crate) fn compiles(
    mods: &[&DllMod],
    configuration: &InstallConfiguration,
    catalog: Option<&Patch64Catalog>,
) -> bool {
    let Some(catalog) = catalog else {
        return true;
    };
    let mut configuration = configuration.clone();
    if let Some((_, choice)) = release_for(mods.iter().copied(), &configuration, catalog) {
        configuration.patch64 = choice;
    }
    offer(&configuration, Some(catalog))
        .release()
        .is_none_or(|release| ready_dll(mods, &configuration, &release.label).is_none())
}

/// Whether `ready` is what the author of `this` packed and was compiled from the source beside
/// it. A changed source is no fault: it is compiled, as with no ready-made DLL.
pub(crate) fn ready_is_current(this: &DllMod, ready: &Ready) -> Result<bool, InstallError> {
    check_packed(this, &ready.path, &ready.sha256)?;
    Ok(source_digest(this)? == ready.source)
}

/// Put `dll`, compiled from the source of `this` alone, into the mod as its ready-made DLL, with
/// its line in the descriptor.
pub(crate) fn write_ready(
    this: &DllMod,
    civs: FortyThreeCivs,
    tag: &str,
    dll: &Path,
) -> Result<PathBuf, InstallError> {
    let (word, _, name) = READY_DLLS
        .into_iter()
        .find(|(_, known, _)| *known == civs)
        .ok_or_else(|| cannot(&this.name, "no DLL is made for its number of civilizations"))?;
    let folder = this.root.join(READY_FOLDER);
    let to = folder.join(name);
    let bytes = read_file(dll)?;
    tree::create_dir_all(&folder)?;
    tree::write_file(&to, &bytes)?;
    let descriptor = this.root.join(DESCRIPTOR);
    let text = String::from_utf8(read_file(&descriptor)?)
        .map_err(|_| cannot(&this.name, "its dll-mod.txt is not UTF-8"))?;
    let of_this = |line: &&str| {
        line.split_once('=').is_some_and(|(key, value)| {
            key.trim() == "dll" && value.split_whitespace().next() == Some(word)
        })
    };
    let mut kept: String = text
        .lines()
        .filter(|line| !of_this(line))
        .map(|line| format!("{line}\n"))
        .collect();
    kept.push_str(&format!(
        "dll = {word} {tag} {} {}\n",
        source_digest(this)?,
        crate::sha256::sha256_hex(&bytes)
    ));
    tree::write_file(&descriptor, kept.as_bytes())?;
    Ok(to)
}

/// `part = <file name> <sha256>`.
fn read_part(root: &Path, value: &str) -> Result<Part, String> {
    let (name, sha256) = value
        .rsplit_once(char::is_whitespace)
        .ok_or_else(|| format!("its {DESCRIPTOR} names a part without its SHA-256: {value}"))?;
    let name = name.trim();
    let Some((name, place)) = PARTS
        .into_iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
    else {
        return Err(format!("it brings {name}, which is no program of the 64-bit patch"));
    };
    let path = modinfo::resolve_case_insensitive(&root.join(PARTS_FOLDER), name)
        .ok_or_else(|| format!("its {PARTS_FOLDER} folder has no {name}"))?;
    Ok(Part {
        place,
        path,
        sha256: sha256.to_ascii_lowercase(),
    })
}

/// Every file under `dir` but the descriptor, the parts and the ready-made DLLs, relative to the source folder.
fn source_files(dir: &Path, prefix: &str, found: &mut Vec<String>) -> Result<(), String> {
    let unreadable = || format!("its {DLL_SOURCE_FOLDER} folder cannot be read");
    for entry in std::fs::read_dir(dir).map_err(|_| unreadable())? {
        let entry = entry.map_err(|_| unreadable())?;
        let kind = entry.file_type().map_err(|_| unreadable())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "a file name in its source is not readable text".to_owned())?;
        if prefix.is_empty()
            && [PARTS_FOLDER, READY_FOLDER, DESCRIPTOR]
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
        {
            continue;
        }
        let relative = format!("{prefix}{name}");
        if kind.is_dir() {
            source_files(&entry.path(), &format!("{relative}/"), found)?;
        } else if kind.is_file() {
            found.push(relative);
        } else {
            // A link could lead out of the mod.
            return Err(format!("{relative} in its source is a link, not a file"));
        }
    }
    Ok(())
}

/// Only what the DLL is built from can be changed, and nothing outside the source reached.
fn check_source_path(path: &str) -> Result<(), String> {
    let inside = path == SOURCE_LIST
        || starts_with(path, CORE_FOLDER)
        || SHARED_FOLDERS.iter().any(|folder| starts_with(path, folder));
    let plain = path
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'));
    if inside && plain {
        Ok(())
    } else {
        Err(format!("it changes {path}, which the DLL is not built from"))
    }
}

fn starts_with(path: &str, folder: &str) -> bool {
    path.get(..folder.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(folder))
}

/// Whether the 64-bit patch's programs are built from `path` too.
fn is_shared(path: &str) -> bool {
    SHARED_FOLDERS.iter().any(|folder| starts_with(path, folder))
        || SHARED_CORE_FILES
            .iter()
            .any(|file| file.eq_ignore_ascii_case(path))
}

/// The DLL mods among `folders`, in the order they are merged, which is the same on every
/// computer with the same mods, whatever their folders are called: by mod ID, then version.
pub(crate) fn chosen(mods: &Path, folders: &[String]) -> Vec<(String, Result<DllMod, String>)> {
    let mut found: Vec<(String, Result<DllMod, String>)> = folders
        .iter()
        .filter_map(|folder| Some((folder.clone(), read(mods, folder)?)))
        .collect();
    found.sort_by(|(a_folder, a), (b_folder, b)| {
        let key = |read: &Result<DllMod, String>| {
            read.as_ref().map_or((String::new(), 0), |m| (m.id.clone(), m.version))
        };
        key(a).cmp(&key(b)).then_with(|| a_folder.cmp(b_folder))
    });
    found
}

/// Why `this` cannot go into an install of `configuration`, as a clause, from what is known
/// before anything is downloaded. `catalog` holds the 64-bit patch's releases, when known;
/// `before` are the other chosen DLL mods, which keep their place.
pub(crate) fn why_not(
    this: &DllMod,
    before: &[&DllMod],
    configuration: &InstallConfiguration,
    catalog: Option<&Patch64Catalog>,
) -> Option<String> {
    if !configuration.flavor.includes_community_patch() {
        return Some("it changes the DLL of the Community Patch, which is not chosen".to_owned());
    }
    if !configuration.patch64.is_sixty_four_bit() {
        return Some(
            "it changes the game's DLL, which works only with the 64-bit patch: choose 64-bit"
                .to_owned(),
        );
    }
    if !this.brings_programs() {
        return None;
    }
    if let Some(other) = before.iter().find(|other| other.brings_programs()) {
        return Some(format!(
            "it replaces programs of the 64-bit patch, and so does {}: only one can",
            other.name
        ));
    }
    why_not_its_release(this, configuration, catalog?)
}

/// `configuration` with the 64-bit patch `label`.
fn with_release(configuration: &InstallConfiguration, label: &str) -> InstallConfiguration {
    let mut with = configuration.clone();
    with.patch64 = Patch64Choice::SixtyFourBit {
        release: label.to_owned(),
    };
    with
}

/// Why the release of the 64-bit patch that `this` brings programs for cannot go in, and what
/// the player can do about it. Its programs replace those of that release and of no other.
fn why_not_its_release(
    this: &DllMod,
    configuration: &InstallConfiguration,
    catalog: &Patch64Catalog,
) -> Option<String> {
    let Patch64Offer::Offered(goes_in) = offer(configuration, Some(catalog)) else {
        // No patch goes in at all, which is said where 64-bit is chosen.
        return None;
    };
    let made_for = &this.made_for;
    if goes_in.label == *made_for {
        return None;
    }
    let theirs = catalog.find(&goes_in.vp_release, made_for);
    let elsewhere = catalog.releases().iter().find(|release| release.label == *made_for);
    Some(match (theirs, elsewhere) {
        (Some(_), _) => {
            let offered = offer(&with_release(configuration, made_for), Some(catalog));
            if let (Some(release), Patch64Offer::NotOffered(why)) = (theirs, &offered)
                && release.needs_newer_launcher
            {
                format!("it is made for the 64-bit patch {made_for}. {why}")
            } else if let Patch64Offer::NotOffered(_) = offered {
                format!(
                    "it is made for the 64-bit patch {made_for}, which has no 43-civ version"
                )
            } else if !configuration.patch64.is_the_newest() {
                format!(
                    "it is made for the 64-bit patch {made_for}, and {} is picked: under More \
                     options, pick {made_for} or the latest as the 64-bit patch",
                    goes_in.label
                )
            } else {
                // The newest was asked for, and this mod's goes in instead: [`release_for`].
                return None;
            }
        }
        (None, Some(other)) => {
            let version = vp_version(&other.vp_release);
            format!(
                "it is made for the 64-bit patch {made_for}, which is for Vox Populi {version}: \
                 under More options, pick {version} as the Version"
            )
        }
        (None, None) => format!(
            "it is made for the 64-bit patch {made_for}, which cannot be downloaded: look for \
             another version of the mod"
        ),
    })
}

/// The release of the 64-bit patch that goes in for the sake of one of `mods`, and that mod:
/// where the player takes the newest, and the mod brings programs made for an older one. A
/// release picked by name stays as picked.
pub(crate) fn release_for<'a>(
    mods: impl IntoIterator<Item = &'a DllMod>,
    configuration: &InstallConfiguration,
    catalog: &Patch64Catalog,
) -> Option<(&'a DllMod, Patch64Choice)> {
    if !configuration.patch64.is_the_newest() {
        return None;
    }
    let this = mods.into_iter().find(|this| this.brings_programs())?;
    let newest = offer(configuration, Some(catalog));
    if newest.release()?.label == this.made_for {
        return None;
    }
    let with = with_release(configuration, &this.made_for);
    offer(&with, Some(catalog)).release()?;
    Some((this, with.patch64))
}

/// The DLL mods of a Deployment, or the refusal of the first that cannot go in: what is known
/// before anything is downloaded.
pub(crate) fn for_deployment(
    mods: &Path,
    configuration: &InstallConfiguration,
) -> Result<Vec<DllMod>, InstallError> {
    let mut kept: Vec<DllMod> = Vec::new();
    for (folder, read) in chosen(mods, &configuration.extra_mods) {
        if crate::ClaimedFolder::ALL
            .iter()
            .any(|claimed| claimed.folder_name().eq_ignore_ascii_case(&folder))
        {
            continue;
        }
        let this = read.map_err(|reason| cannot(&folder, &reason))?;
        let before: Vec<&DllMod> = kept.iter().collect();
        if let Some(reason) = why_not(&this, &before, configuration, None) {
            return Err(cannot(&this.name, &reason));
        }
        kept.push(this);
    }
    Ok(kept)
}

/// The same once the release of the 64-bit patch is known, and the hash of each program a mod
/// brings.
pub(crate) fn check_release(
    mods: &[DllMod],
    configuration: &InstallConfiguration,
    catalog: &Patch64Catalog,
) -> Result<(), InstallError> {
    for this in mods.iter().filter(|this| this.brings_programs()) {
        if let Some(reason) = why_not_its_release(this, configuration, catalog) {
            return Err(cannot(&this.name, &reason));
        }
        for part in &this.parts {
            check_packed(this, &part.path, &part.sha256)?;
        }
    }
    Ok(())
}

/// That the file at `path` is the one the descriptor of `this` names.
fn check_packed(this: &DllMod, path: &Path, sha256: &str) -> Result<(), InstallError> {
    let found = crate::sha256::sha256_hex_of_file(path).map_err(|cause| {
        InstallError::Deployment {
            action: "read",
            path: path.to_path_buf(),
            cause,
        }
    })?;
    if found == sha256 {
        return Ok(());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Err(InstallError::UnsupportedConfiguration {
        message: format!(
            "The mod \"{}\" is damaged: its {name} is not the one its author packed. Download \
             the mod again. The game is unchanged.",
            this.name
        ),
        detail: format!("{} has SHA-256 {found}, {DESCRIPTOR} names {sha256}", path.display()),
    })
}

fn cannot(name: &str, reason: &str) -> InstallError {
    InstallError::UnsupportedConfiguration {
        message: format!(
            "The mod \"{name}\" cannot be installed: {reason}. Untick it, or change that, and \
             try again. The game is unchanged."
        ),
        detail: format!("DLL mod {name}: {reason}"),
    }
}

/// `"A"`, or `"A" and "B"`.
pub(crate) fn names(mods: &[DllMod]) -> String {
    let quoted: Vec<String> = mods.iter().map(|this| format!("\"{}\"", this.name)).collect();
    let quoted: Vec<&str> = quoted.iter().map(String::as_str).collect();
    crate::modpack::named_list(&quoted, quoted.len())
}

/// The source with every mod's changes in it, written out.
#[derive(Debug)]
pub(crate) struct Merged {
    pub root: PathBuf,
    /// Eight hexadecimal digits over what the mods changed: the same for the same changes to the
    /// same source, wherever they were merged. The DLL carries it in its version, and with it
    /// every saved game.
    pub tag: String,
    /// The `.cpp` files the source did not have, which its list of what to compile may lack.
    pub added_sources: Vec<String>,
}

/// A source file as the merge has it so far.
struct Current {
    /// As the source spells it.
    path: String,
    /// What it is now, line ends as `\n`; `None` when it is not there.
    text: Option<Vec<u8>>,
    /// The mods that changed it.
    by: Vec<String>,
}

/// A place the merge could not join.
struct Clash {
    file: String,
    line: Option<usize>,
    /// Who changed it before; nobody when the patch's own source did.
    before: Vec<String>,
}

/// Merge the changes of `mods` over the source at `source_root`, which is `release`'s, and write
/// the result under `work`.
pub(crate) fn merge(
    provider: &dyn SourceProvider,
    mods: &[DllMod],
    source_root: &Path,
    release: &str,
    work: &Path,
    progress: &ProgressReporter,
) -> Result<Merged, InstallError> {
    let mut files: BTreeMap<String, Current> = BTreeMap::new();
    for this in mods {
        progress.report(
            Stage::Build,
            format!(
                "Merging the DLL source code of \"{}\": {} files.",
                this.name,
                this.files.len() + this.deleted.len()
            ),
        );
        let touched: Vec<String> = this.files.iter().chain(&this.deleted).cloned().collect();
        // Made for this release: what it changed is told from the source at hand. For another
        // one, from the files as they were there.
        let base_root = if this.made_for == release {
            source_root.to_path_buf()
        } else {
            let base = work.join("made-for");
            tree::remove_if_present(&base)?;
            provider
                .materialize_patch64_files(&this.commit, &touched, &base, progress)
                .map_err(InstallError::Fetch)?;
            base
        };
        let mut clashes = Vec::new();
        for relative in &touched {
            if progress.is_cancelled() {
                return Err(InstallError::Cancelled);
            }
            let theirs = if this.files.contains(relative) {
                Some(unix_ends(&read_file(&this.file(relative))?))
            } else {
                None
            };
            let base = read_source(&base_root, relative)?.map(|(_, text)| text);
            let key = relative.to_ascii_lowercase();
            if !files.contains_key(&key) {
                let (path, text) = match read_source(source_root, relative)? {
                    Some((path, text)) => (path, Some(text)),
                    None => (relative.clone(), None),
                };
                files.insert(key.clone(), Current { path, text, by: Vec::new() });
            }
            let Some(current) = files.get_mut(&key) else {
                continue;
            };
            // The mod changed nothing here, or what is there is what it wants already.
            if theirs == base || theirs == current.text {
                continue;
            }
            let joined = if current.text == base {
                Ok(theirs)
            } else if let (Some(base), Some(ours), Some(theirs)) = (&base, &current.text, &theirs) {
                match provider
                    .merge_source(base, ours, theirs)
                    .map_err(InstallError::Build)?
                {
                    SourceMerge::Merged(text) => Ok(Some(text)),
                    SourceMerge::Conflict { line } => Err(Some(line)),
                }
            } else {
                // One deleted what the other changed, or both added it.
                Err(None)
            };
            match joined {
                Ok(text) => {
                    current.text = text;
                    current.by.push(this.name.clone());
                }
                Err(line) => clashes.push(Clash {
                    file: current.path.clone(),
                    line,
                    before: current.by.clone(),
                }),
            }
        }
        if !clashes.is_empty() {
            return Err(clash_refusal(this, release, &clashes, progress));
        }
    }
    write_out(files, source_root, &work.join("source"))
}

fn clash_refusal(
    this: &DllMod,
    release: &str,
    clashes: &[Clash],
    progress: &ProgressReporter,
) -> InstallError {
    let said: Vec<String> = clashes
        .iter()
        .map(|clash| {
            let place = clash
                .line
                .map_or_else(|| clash.file.clone(), |line| format!("{} line {line}", clash.file));
            let with = if clash.before.is_empty() {
                format!("the 64-bit patch {release}")
            } else {
                clash.before.join(", ")
            };
            format!("{place} ({with})")
        })
        .collect();
    for line in &said {
        progress.report(Stage::Build, format!("Cannot merge \"{}\": {line}", this.name));
    }
    let bare: Vec<&str> = clashes
        .iter()
        .map(|clash| clash.file.rsplit('/').next().unwrap_or(&clash.file))
        .collect();
    let files = crate::modpack::named_list(&bare, 3);
    let mut others: Vec<&str> = clashes
        .iter()
        .flat_map(|clash| clash.before.iter().map(String::as_str))
        .collect();
    others.sort_unstable();
    others.dedup();
    let message = if others.is_empty() {
        format!(
            "The mod \"{}\" cannot be built into the 64-bit patch {release}: it is made for {}, \
             and the same code changed since, in {files}. Look for an update of the mod, or untick \
             it. The game is unchanged.",
            this.name, this.made_for
        )
    } else {
        format!(
            "The mods \"{}\" and \"{}\" cannot be used together: both change the same code of \
             the game's DLL, in {files}. Untick one of them. The game is unchanged.",
            others.join("\", \""),
            this.name
        )
    };
    InstallError::UnsupportedConfiguration {
        message,
        detail: format!("DLL mod {}: cannot merge {}", this.name, said.join("; ")),
    }
}

/// The source copied to `root`, with `files` as the merge left them.
fn write_out(
    files: BTreeMap<String, Current>,
    source_root: &Path,
    root: &Path,
) -> Result<Merged, InstallError> {
    tree::copy_all(source_root, root)?;
    let mut identity = String::new();
    let mut added_sources = Vec::new();
    for (key, file) in files {
        if file.by.is_empty() {
            continue;
        }
        let original = modinfo::resolve_case_insensitive(source_root, &file.path);
        let target = root.join(&file.path);
        match &file.text {
            Some(text) => {
                if let Some(parent) = target.parent() {
                    tree::create_dir_all(parent)?;
                }
                // The source is written out as a Windows checkout has it, new files too.
                tree::write_file(&target, &windows_ends(text))?;
                identity.push_str(&format!("{key}\t{}\n", crate::sha256::sha256_hex(text)));
                if original.is_none() && key.ends_with(".cpp") && starts_with(&key, CORE_FOLDER) {
                    added_sources.push(file.path);
                }
            }
            None => {
                tree::remove_file_if_present(&target)?;
                identity.push_str(&format!("{key}\tdeleted\n"));
            }
        }
    }
    let mut tag = crate::sha256::sha256_hex(identity.as_bytes());
    tag.truncate(8);
    Ok(Merged {
        root: root.to_path_buf(),
        tag,
        added_sources,
    })
}

/// The file at `relative` in the source at `root`, however either spells it, with `\n` line ends,
/// and its path there. `None` when the source has no such file.
fn read_source(root: &Path, relative: &str) -> Result<Option<(String, Vec<u8>)>, InstallError> {
    let Some(path) = modinfo::resolve_case_insensitive(root, relative) else {
        return Ok(None);
    };
    let spelled = path
        .strip_prefix(root)
        .map_or_else(|_| relative.to_owned(), |inner| {
            inner.to_string_lossy().replace('\\', "/")
        });
    Ok(Some((spelled, unix_ends(&read_file(&path)?))))
}

fn read_file(path: &Path) -> Result<Vec<u8>, InstallError> {
    std::fs::read(path).map_err(|cause| InstallError::Deployment {
        action: "read",
        path: path.to_path_buf(),
        cause,
    })
}

fn unix_ends(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for (at, byte) in text.iter().enumerate() {
        if *byte != b'\r' || text.get(at + 1) != Some(&b'\n') {
            out.push(*byte);
        }
    }
    out
}

fn windows_ends(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + text.len() / 32);
    for byte in text {
        if *byte == b'\n' {
            out.push(b'\r');
        }
        out.push(*byte);
    }
    out
}
