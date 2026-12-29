//! What is installed, held against what the player has chosen: the one question the main
//! button of the page answers - Install, Update, Apply changes, or Play.
//!
//! A Deployment records its Install Configuration in the Core's work directory, beside the
//! game folders it went into; Uninstall forgets it. An install made before the record existed
//! is recognised by the Build Fingerprint sidecar the DLL carries, which says the Version.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::claimed::{ClaimedFolder, GameFolders};
use crate::configuration::{InstallConfiguration, InstallMode, InstallationSource, Version};

const RECORD_FILE_NAME: &str = "deployed.txt";

/// How what is installed stands to what the player has chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeploymentState {
    /// Nothing of the installer's is in the game.
    NotInstalled,
    /// The game has what the choice would install: play it.
    Current,
    /// The game has another Version, named as its label (`Release-5.4.8`).
    OtherVersion { installed: String },
    /// The same Version with other choices: EUI, 43 Civs, LuaJIT, the Modpack's mods, how it
    /// reaches the game, 32-bit or 64-bit...
    OtherChoices,
    /// Everything as chosen, but a newer release of the 64-bit patch is out for this Version
    /// (ADR-0022): `installed` and `newest` are the patch's own versions (`0.1b5h1`).
    NewerPatch64 { installed: String, newest: String },
    /// Everything as chosen from a Local Repo, but a file of it the install reads has
    /// changed since the install read it (owner, 2026-12-06): what is installed may not be
    /// what the checkout now holds.
    CheckoutChanged,
    /// Everything as chosen, LuaJIT among it, but the LuaJIT in the game is not the one this
    /// launcher brings: an older launcher put it there (owner, 2026-12-11: 2.1.2's engine runs
    /// Lua that builds tables several times faster, and players who update the launcher must
    /// get it, not only those who change something).
    NewerLuaJit,
    /// Everything as chosen, a modpack among it, but an older launcher built the pack, by rules
    /// this one has since changed ([`MODPACK_RULES`]): the same choices make another pack now
    /// (owner, 2026-12-21, after players kept playing packs built before the fixes they waited
    /// for).
    OlderModpack,
    /// Everything as chosen, a modpack among it, but a mod of the player baked into it has
    /// changed in MODS since the build, named by folder: an update dropped over it, often under
    /// the same version (azum4roll, 2026-12-21: "does the installer not know I've updated my mod
    /// if the version number stays the same?"). The pack holds the copy from the build.
    ModsChanged { mods: Vec<String> },
}

/// How a modpack is built, numbered: raised by every launcher release whose build makes
/// another pack of the same choices, so that a pack built by an older one is offered a rebuild
/// ([`DeploymentState::OlderModpack`]). Not raised for changes that leave every pack as it was.
///
/// - none (no `pack-rules` line): built by 2.1.9 or older. 2.1.5 and 2.1.6 left out the copies
///   of a file that a later mod replaces, 2.1.8 ordered the mods as the game does.
/// - 1, 2.2.0: a database file that fails is loaded as far as the game loads it, and an .xml
///   is read as the game reads it (ADR-0046).
/// - 2, the release after 2.2.0: a file a mod does not import no longer replaces another mod's
///   file of the same name.
pub(crate) const MODPACK_RULES: u32 = 2;

/// The line of the record that says by which [`MODPACK_RULES`] the installed pack was built.
const MODPACK_RULES_KEY: &str = "pack-rules = ";

/// A line of the record for each mod of the player baked into the pack: its fingerprint
/// ([`mod_fingerprint`]) as the build took it, then its folder.
const PACKED_MOD_KEY: &str = "packed-mod = ";

/// What tells a mod in MODS from the copy of it a pack was built with, without reading a file:
/// the path, size and time of each file under `folder`, hashed. The time is compared for being
/// the same, not for being later: an update unpacked over a mod keeps the times the files have
/// in the archive, often older than the build. `None` when the folder cannot be read.
fn mod_fingerprint(folder: &Path) -> Option<String> {
    let mut lines = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(inner) = stack.pop() {
        for entry in std::fs::read_dir(folder.join(&inner)).ok()?.flatten() {
            let name = inner.join(entry.file_name());
            // From the listing: on Windows a file's size and time come with it, no question
            // a file, and the page asks this every two seconds.
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(name);
                continue;
            }
            let time = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_nanos());
            lines.push(format!("{}\t{}\t{time}\n", name.to_string_lossy(), meta.len()));
        }
    }
    lines.sort();
    Some(crate::sha256::sha256_hex(lines.concat().as_bytes())[..16].to_owned())
}

/// The mods of the player baked into the installed pack whose folder in MODS is no longer
/// what the build took, by folder; empty when none is, or for a pack recorded without them.
/// A mod gone from MODS is not among them: the pack keeps it, and the choices say the rest.
fn changed_packed_mods(work_dir: &Path, folders: &GameFolders) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(record_path(work_dir)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| line.strip_prefix(PACKED_MOD_KEY))
        .filter_map(|rest| rest.split_once(' '))
        .filter(|(built, folder)| {
            let there = folders.mods.join(folder);
            there.is_dir() && mod_fingerprint(&there).is_none_or(|now| now != *built)
        })
        .map(|(_, folder)| folder.to_owned())
        .collect()
}

/// A line of the record for each DLL mod built into the installed DLL, in a modpack or as mods:
/// its fingerprint ([`mod_fingerprint`]) as the build took it, then its folder (ADR-0048).
const DLL_MOD_KEY: &str = "dll-mod = ";

/// Whether the DLL mods among `chosen`'s are others than the installed DLL was built with, or
/// have changed in MODS since, for mods ticked in the Mods menu: like other mods they load from
/// MODS, but their DLL is installed. A modpack holds its mods, DLL mods too, and is compared as one.
fn dll_mods_differ(
    work_dir: &Path,
    chosen: &InstallConfiguration,
    folders: &GameFolders,
) -> bool {
    if chosen.install_mode == InstallMode::Modpack {
        return false;
    }
    let text = std::fs::read_to_string(record_path(work_dir)).unwrap_or_default();
    let mut built: Vec<(&str, &str)> = text
        .lines()
        .filter_map(|line| line.strip_prefix(DLL_MOD_KEY))
        .filter_map(|rest| rest.split_once(' '))
        .map(|(fingerprint, folder)| (folder, fingerprint))
        .collect();
    let mut wanted: Vec<&str> = chosen
        .extra_mods
        .iter()
        .map(String::as_str)
        .filter(|folder| crate::dll_mods::is_dll_mod(&folders.mods.join(folder)))
        .collect();
    built.sort_unstable();
    wanted.sort_unstable();
    !built.iter().map(|(folder, _)| *folder).eq(wanted)
        || built.iter().any(|(folder, built)| {
            mod_fingerprint(&folders.mods.join(folder)).is_none_or(|now| now != *built)
        })
}

pub(crate) fn record_path(work_dir: &Path) -> PathBuf {
    work_dir.join(RECORD_FILE_NAME)
}

/// Note what a finished Deployment installed, and where. A failure to write it costs only the
/// main button's certainty, never the install, so it is not an error.
/// `read_at` is when the install began reading its source, which a Local Repo is held to.
pub(crate) fn record(
    work_dir: &Path,
    configuration: &InstallConfiguration,
    folders: &GameFolders,
    read_at: SystemTime,
) {
    let mut text = crate::settings::configuration_text(configuration);
    if configuration.install_mode == InstallMode::Modpack {
        text.push_str(&format!("{MODPACK_RULES_KEY}{MODPACK_RULES}\n"));
        for folder in &configuration.extra_mods {
            if let Some(fingerprint) = mod_fingerprint(&folders.mods.join(folder)) {
                text.push_str(&format!("{PACKED_MOD_KEY}{fingerprint} {folder}\n"));
            }
        }
    }
    for folder in &configuration.extra_mods {
        let path = folders.mods.join(folder);
        if crate::dll_mods::is_dll_mod(&path)
            && let Some(fingerprint) = mod_fingerprint(&path)
        {
            text.push_str(&format!("{DLL_MOD_KEY}{fingerprint} {folder}\n"));
        }
    }
    if let Some(mods) = folders.mods.to_str() {
        text.push_str(&format!("mods-folder = {mods}\n"));
    }
    if matches!(configuration.source, InstallationSource::LocalRepo { .. })
        && let Ok(since) = read_at.duration_since(SystemTime::UNIX_EPOCH)
    {
        text.push_str(&format!("{CHECKOUT_READ_KEY}{}\n", since.as_nanos()));
    }
    let _ = std::fs::create_dir_all(work_dir);
    let _ = std::fs::write(record_path(work_dir), text);
}

/// Forget it: after an Uninstall nothing is installed.
pub(crate) fn forget(work_dir: &Path) {
    let _ = std::fs::remove_file(record_path(work_dir));
}

/// The record of a Sync or an Uninstall that has begun writing the game and not finished.
const UNFINISHED: &str = "sync = unfinished";

/// Note that the game in `folders` is about to be written: from here until [`record`] or
/// [`forget`], it is neither what was installed nor what is chosen. A run that stops in
/// between - a file the game or an antivirus holds, a full disk, the power - leaves this
/// behind, and the page does not say Play over a half-written game.
pub(crate) fn begin(work_dir: &Path, folders: &GameFolders) {
    let Some(mods) = folders.mods.to_str() else {
        return;
    };
    let _ = std::fs::create_dir_all(work_dir);
    let _ = std::fs::write(
        record_path(work_dir),
        format!("{UNFINISHED}\nmods-folder = {mods}\n"),
    );
}

/// Whether the last write of the game in `folders` began and did not finish.
fn unfinished(work_dir: &Path, folders: &GameFolders) -> bool {
    let Ok(text) = std::fs::read_to_string(record_path(work_dir)) else {
        return false;
    };
    text.lines().any(|line| line.trim() == UNFINISHED)
        && text
            .lines()
            .find_map(|line| line.strip_prefix("mods-folder = "))
            .is_some_and(|mods| Path::new(mods.trim()) == folders.mods)
}

/// The recorded configuration, when it was installed into these folders.
pub(crate) fn recorded(work_dir: &Path, folders: &GameFolders) -> Option<InstallConfiguration> {
    let text = std::fs::read_to_string(record_path(work_dir)).ok()?;
    let mods = text
        .lines()
        .find_map(|line| line.strip_prefix("mods-folder = "))?;
    if Path::new(mods.trim()) != folders.mods {
        return None;
    }
    crate::settings::configuration_from_text(&text)
}

/// The line of the record that says when the install began reading a Local Repo, in
/// nanoseconds since 1970.
const CHECKOUT_READ_KEY: &str = "checkout-read = ";

/// When the recorded install began reading its Local Repo.
fn checkout_read(work_dir: &Path) -> Option<SystemTime> {
    let text = std::fs::read_to_string(record_path(work_dir)).ok()?;
    let nanos: u64 = text
        .lines()
        .find_map(|line| line.strip_prefix(CHECKOUT_READ_KEY))?
        .trim()
        .parse()
        .ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_nanos(nanos))
}

/// What of a checkout an install reads, besides its numbered mod folders - `(1) Community
/// Patch` and on - and the DLL's sources ([`crate::DLL_SOURCE_INPUT_ROOTS`]): the UI it
/// carries, in either layout. Edits elsewhere - its docs, its scripts, a build of its own -
/// change nothing installed.
const CHECKOUT_ALSO_READ: [&str; 4] = ["UI_bc1", "VPUI", "VPUI Text", "Vox Populi Installer Files"];

/// Whether anything of the checkout at `root` that an install reads has changed since
/// `since`: a file written, or a folder that gained, lost or renamed something - which
/// changes the folder's own time, so a deletion is seen too. Only times are read, and the walk
/// stops at the first change: a few thousand entries, a few milliseconds.
pub(crate) fn checkout_changed_since(root: &Path, since: SystemTime) -> bool {
    let numbered = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().starts_with('('))
                .map(|entry| entry.path())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let named = crate::DLL_SOURCE_INPUT_ROOTS
        .iter()
        .chain(&CHECKOUT_ALSO_READ)
        .map(|name| root.join(name));
    numbered
        .into_iter()
        .chain(named)
        .any(|path| changed_within(&path, since))
}

/// Whether `path`, or anything under it, was changed after `since`. Links are not followed.
fn changed_within(path: &Path, since: SystemTime) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if metadata.modified().is_ok_and(|modified| modified > since) {
        return true;
    }
    metadata.is_dir()
        && std::fs::read_dir(path).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| changed_within(&entry.path(), since))
        })
}

/// The 64-bit patch as it is in the game, whatever any record says: the patch's own
/// installer can add it, and Vox Populi's can remove it, behind this one's back.
pub(crate) fn patch64_on_disk(folders: &GameFolders) -> crate::Patch64Choice {
    match crate::patch64::install::installed_home(folders) {
        Some((_, home)) => crate::Patch64Choice::SixtyFourBit {
            release: crate::patch64::layer::installed_label(&home).unwrap_or_default(),
        },
        None => crate::Patch64Choice::ThirtyTwoBit,
    }
}

/// Whether the installed patch is the one chosen: 32-bit against 32-bit, the patch against
/// the newest (which release is newest is [`state`]'s catalog's question), or the same release.
fn same_patch64(installed: &crate::Patch64Choice, chosen: &crate::Patch64Choice) -> bool {
    use crate::Patch64Choice::{SixtyFourBit, ThirtyTwoBit};
    match (installed, chosen) {
        (ThirtyTwoBit, ThirtyTwoBit) => true,
        (SixtyFourBit { .. }, SixtyFourBit { release }) if release.is_empty() => true,
        (SixtyFourBit { release: a }, SixtyFourBit { release: b }) => a == b,
        _ => false,
    }
}

/// What is installed, as the last install recorded it, with the 64-bit patch as it is on the
/// disk: `None` when nothing is, an install stopped halfway, or one from before the record.
pub(crate) fn installed(work_dir: &Path, folders: &GameFolders) -> Option<InstallConfiguration> {
    if unfinished(work_dir, folders) {
        return None;
    }
    let mut installed = recorded(work_dir, folders)?;
    installed.patch64 = patch64_on_disk(folders);
    present(&installed, folders).then_some(installed)
}

/// Whether what `configuration` puts in the game is there: its mods in MODS, or its pack.
fn present(configuration: &InstallConfiguration, folders: &GameFolders) -> bool {
    match configuration.install_mode {
        InstallMode::Modpack => ClaimedFolder::Modpack.path_in(folders).is_dir(),
        InstallMode::Mods => {
            !configuration.flavor.includes_community_patch()
                || ClaimedFolder::CommunityPatch.path_in(folders).is_dir()
        }
    }
}

/// `chosen` before the Version lookup has said which Release "the newest" is: a Release with
/// no name. Held against an install, that matches any Version rather than none.
fn version_unknown(chosen: &InstallConfiguration) -> bool {
    matches!(
        &chosen.source,
        InstallationSource::UpstreamCache {
            version: Version::Release(tag),
        } if tag.is_empty()
    )
}

/// Whether the two install the same thing, the Version aside.
fn same_choices(installed: &InstallConfiguration, chosen: &InstallConfiguration) -> bool {
    let mut a = installed.clone();
    let mut b = chosen.clone();
    a.source = InstallationSource::unchosen();
    b.source = InstallationSource::unchosen();
    if !same_patch64(&a.patch64, &b.patch64) {
        return false;
    }
    a.patch64 = crate::Patch64Choice::ThirtyTwoBit;
    b.patch64 = crate::Patch64Choice::ThirtyTwoBit;
    // A Mods Deployment's own mods are ticked at Launch, not installed: only a pack bakes them.
    if a.install_mode == InstallMode::Mods {
        a.extra_mods.clear();
    }
    if b.install_mode == InstallMode::Mods {
        b.extra_mods.clear();
    }
    a == b
}

fn same_source(installed: &InstallationSource, chosen: &InstallationSource) -> bool {
    match (installed, chosen) {
        (
            InstallationSource::UpstreamCache { version: a },
            InstallationSource::UpstreamCache { version: b },
        ) => a == b,
        (InstallationSource::LocalRepo { path: a }, InstallationSource::LocalRepo { path: b }) => {
            a == b
        }
        _ => false,
    }
}

/// How what is installed in `folders` stands to `chosen`. `sidecar_label` is the Version label
/// the deployed DLL's Build Fingerprint names, for an install older than the record, along
/// with the Install Mode it was read for.
pub(crate) fn state(
    work_dir: &Path,
    chosen: &InstallConfiguration,
    folders: &GameFolders,
    sidecar_label: &dyn Fn(InstallMode) -> Option<String>,
    patch64_catalog: Option<&crate::Patch64Catalog>,
    ready_made_luajit: Option<&[u8]>,
) -> DeploymentState {
    let base = state_without_newer_patch(work_dir, chosen, folders, sidecar_label);
    if base != DeploymentState::Current {
        return base;
    }
    // A newer 64-bit patch first: its install puts this launcher's LuaJIT in as well, and
    // builds a pack again. Then an older pack, whose rebuild brings the LuaJIT too.
    match newer_patch64(chosen, folders, patch64_catalog) {
        Some(newer) => newer,
        None if older_modpack(work_dir, chosen) => DeploymentState::OlderModpack,
        None if older_luajit(chosen, folders, ready_made_luajit) => DeploymentState::NewerLuaJit,
        None => base,
    }
}

/// Whether the modpack in the game was built by older [`MODPACK_RULES`] than this launcher's,
/// though a modpack is chosen. A record without the line is from a launcher before the rules
/// were numbered, and so is no record at all: a pack installed before the record existed.
fn older_modpack(work_dir: &Path, chosen: &InstallConfiguration) -> bool {
    if chosen.install_mode != InstallMode::Modpack {
        return false;
    }
    let built_by = std::fs::read_to_string(record_path(work_dir))
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix(MODPACK_RULES_KEY))
                .and_then(|rules| rules.trim().parse::<u32>().ok())
        })
        .unwrap_or(0);
    built_by < MODPACK_RULES
}

/// Whether the game's LuaJIT is not the one `ready_made` holds, though LuaJIT is chosen: a
/// LuaJIT that differs from it byte for byte, which an older launcher put there. Only a
/// LuaJIT - the game's own engine back where LuaJIT was is not something a newer engine
/// explains - and only from a launcher with the engine ready-made, the one kind that knows,
/// without building, what its install would put in the game.
fn older_luajit(
    chosen: &InstallConfiguration,
    folders: &GameFolders,
    ready_made: Option<&[u8]>,
) -> bool {
    let Some(ready_made) = ready_made else {
        return false;
    };
    if chosen.luajit != crate::LuaJitEngine::LuaJit {
        return false;
    }
    // Asked every two seconds, so half a megabyte read each time - from the disk cache, and
    // less than a frame's work.
    std::fs::read(crate::replaced::ReplacedFile::LuaEngine.path_in(folders)).is_ok_and(|in_game| {
        !same_build(&in_game, ready_made) && crate::replaced::looks_like_luajit(&in_game)
    })
}

/// Whether two DLLs are one build: byte for byte the same but for what the linker stamps on
/// each link - the time in the PE header, and the checksum over the file that holds it. Every
/// release links the engine again from the same source, so without this every launcher update
/// would offer the engine already in the game as a newer one.
fn same_build(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let stamped = pe_link_stamps(a);
    if stamped != pe_link_stamps(b) {
        return a == b;
    }
    a.iter()
        .zip(b)
        .enumerate()
        .all(|(at, (x, y))| x == y || stamped.iter().any(|field| field.contains(&at)))
}

/// The first eight hexadecimal digits of a DLL's SHA-256 with what each link stamps on it
/// cleared: one name for one build however often it is linked again ([`same_build`]).
pub(crate) fn build_tag(bytes: &[u8]) -> String {
    let mut cleared = bytes.to_vec();
    for field in pe_link_stamps(bytes) {
        cleared[field].fill(0);
    }
    crate::sha256::sha256_hex(&cleared)[..8].to_owned()
}

/// Where a PE file's link time and checksum are, when it is one.
fn pe_link_stamps(bytes: &[u8]) -> Vec<std::ops::Range<usize>> {
    let Some(header) = bytes
        .get(0x3c..0x40)
        .and_then(|field| field.try_into().ok())
        .map(|field: [u8; 4]| u32::from_le_bytes(field) as usize)
    else {
        return Vec::new();
    };
    if bytes.get(header..header + 4) != Some(b"PE\0\0".as_slice()) {
        return Vec::new();
    }
    // The COFF header follows the signature: its time is 4 bytes in. The optional header
    // follows the 20-byte COFF header, its checksum 64 bytes in.
    let time = header + 8;
    let checksum = header + 24 + 64;
    if bytes.len() < checksum + 4 {
        return Vec::new();
    }
    vec![time..time + 4, checksum..checksum + 4]
}

/// The newer 64-bit patch out for what is installed, if it is the newest by choice and one is.
fn newer_patch64(
    chosen: &InstallConfiguration,
    folders: &GameFolders,
    patch64_catalog: Option<&crate::Patch64Catalog>,
) -> Option<DeploymentState> {
    let (crate::Patch64Choice::SixtyFourBit { release: installed }, Some(catalog)) =
        (patch64_on_disk(folders), patch64_catalog)
    else {
        return None;
    };
    if !matches!(&chosen.patch64, crate::Patch64Choice::SixtyFourBit { release } if release.is_empty())
    {
        return None;
    }
    match crate::patch64::offer::offer(chosen, Some(catalog)) {
        // Newer, not merely another: the newest for the chosen Release can be older than the
        // patch on the disk, made for a later Release.
        crate::Patch64Offer::Offered(newest)
            if !installed.is_empty() && catalog.is_newer(&newest.label, &installed) =>
        {
            Some(DeploymentState::NewerPatch64 {
                installed,
                newest: newest.label,
            })
        }
        _ => None,
    }
}

fn state_without_newer_patch(
    work_dir: &Path,
    chosen: &InstallConfiguration,
    folders: &GameFolders,
    sidecar_label: &dyn Fn(InstallMode) -> Option<String>,
) -> DeploymentState {
    // Not Play, and not "Play what is installed": the next install makes it whole.
    if unfinished(work_dir, folders) {
        return DeploymentState::NotInstalled;
    }
    if let Some(mut installed) = recorded(work_dir, folders) {
        installed.patch64 = patch64_on_disk(folders);
        if !present(&installed, folders) {
            return DeploymentState::NotInstalled;
        }
        if !version_unknown(chosen)
            && chosen.flavor.includes_community_patch()
            && !same_source(&installed.source, &chosen.source)
        {
            return DeploymentState::OtherVersion {
                installed: installed.source.version_label(),
            };
        }
        return if same_choices(&installed, chosen) {
            if dll_mods_differ(work_dir, chosen, folders) {
                return DeploymentState::OtherChoices;
            }
            match (&installed.source, checkout_read(work_dir)) {
                (InstallationSource::LocalRepo { path }, Some(read_at))
                    if checkout_changed_since(path, read_at) =>
                {
                    DeploymentState::CheckoutChanged
                }
                _ if installed.install_mode == InstallMode::Modpack => {
                    let mods = changed_packed_mods(work_dir, folders);
                    if mods.is_empty() {
                        DeploymentState::Current
                    } else {
                        DeploymentState::ModsChanged { mods }
                    }
                }
                _ => DeploymentState::Current,
            }
        } else {
            DeploymentState::OtherChoices
        };
    }
    // Installed before the record existed: the DLL's sidecar says which Version, and nothing
    // says which choices, so the choices are taken to be the ones made.
    match sidecar_label(chosen.install_mode) {
        Some(label) if version_unknown(chosen) || label == chosen.source.version_label() => {
            if same_patch64(&patch64_on_disk(folders), &chosen.patch64) {
                DeploymentState::Current
            } else {
                DeploymentState::OtherChoices
            }
        }
        Some(label) => DeploymentState::OtherVersion { installed: label },
        None => {
            let other = match chosen.install_mode {
                InstallMode::Mods => InstallMode::Modpack,
                InstallMode::Modpack => InstallMode::Mods,
            };
            if sidecar_label(other).is_some() {
                DeploymentState::OtherChoices
            } else {
                DeploymentState::NotInstalled
            }
        }
    }
}
