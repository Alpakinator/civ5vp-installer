//! What is installed, held against what the player has chosen: the one question the main
//! button of the page answers - Install, Update, Apply changes, or Play.
//!
//! A Deployment records its Install Configuration in the Core's work directory, beside the
//! game folders it went into; Uninstall forgets it. An install made before the record existed
//! is recognised by the Build Fingerprint sidecar the DLL carries, which says the Version.

use std::path::{Path, PathBuf};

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
}

pub(crate) fn record_path(work_dir: &Path) -> PathBuf {
    work_dir.join(RECORD_FILE_NAME)
}

/// Note what a finished Deployment installed, and where. A failure to write it costs only the
/// main button's certainty, never the install, so it is not an error.
pub(crate) fn record(work_dir: &Path, configuration: &InstallConfiguration, folders: &GameFolders) {
    let mut text = crate::settings::configuration_text(configuration);
    if let Some(mods) = folders.mods.to_str() {
        text.push_str(&format!("mods-folder = {mods}\n"));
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
) -> DeploymentState {
    let base = state_without_newer_patch(work_dir, chosen, folders, sidecar_label);
    if base != DeploymentState::Current {
        return base;
    }
    // Current - unless the patch is the newest one by choice, and a newer one is out.
    let (crate::Patch64Choice::SixtyFourBit { release: installed }, Some(catalog)) =
        (patch64_on_disk(folders), patch64_catalog)
    else {
        return base;
    };
    if !matches!(&chosen.patch64, crate::Patch64Choice::SixtyFourBit { release } if release.is_empty())
    {
        return base;
    }
    match crate::patch64::offer::offer(chosen, Some(catalog)) {
        crate::Patch64Offer::Offered(newest)
            if newest.label != installed && !installed.is_empty() =>
        {
            DeploymentState::NewerPatch64 {
                installed,
                newest: newest.label,
            }
        }
        _ => base,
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
            DeploymentState::Current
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
