//! Whether the 64-bit patch can go in with a configuration, and which release of it: the
//! page's 64-bit button, and the check an install makes before it downloads anything
//! (ADR-0022).

use super::{Patch64Catalog, Patch64Release};
use crate::{Flavor, FortyThreeCivs, InstallConfiguration, InstallationSource, Version};

/// What the 64-bit choice can do for a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Patch64Offer {
    /// The patch is made for it: this release of it goes in.
    Offered(Patch64Release),
    /// It is not, and the sentence says why, in the player's words.
    NotOffered(String),
    /// Not known yet: the patch's releases, or the newest Vox Populi Release, are still
    /// being looked up.
    NotKnownYet,
}

impl Patch64Offer {
    /// The release that goes in, when there is one.
    pub fn release(&self) -> Option<&Patch64Release> {
        match self {
            Self::Offered(release) => Some(release),
            _ => None,
        }
    }
}

/// Where the lookup of the patch's releases stands, as the page knows it.
#[derive(Debug, Clone, Copy)]
pub enum Patch64Lookup<'a> {
    /// Still being looked up.
    Pending,
    /// The lookup failed, for this reason (a sentence).
    Failed(&'a str),
    /// The releases are in.
    Ready(&'a Patch64Catalog),
}

impl<'a> Patch64Lookup<'a> {
    pub(crate) fn catalog(self) -> Option<&'a Patch64Catalog> {
        match self {
            Self::Ready(catalog) => Some(catalog),
            _ => None,
        }
    }
}

/// [`offer`], for a lookup that may have failed: offline, the patch is not offered, and the
/// sentence says so.
pub(crate) fn offer_after(
    configuration: &InstallConfiguration,
    lookup: Patch64Lookup<'_>,
) -> Patch64Offer {
    match (offer(configuration, lookup.catalog()), lookup) {
        (Patch64Offer::NotKnownYet, Patch64Lookup::Failed(reason)) => Patch64Offer::NotOffered(
            format!("Could not look up the 64-bit patch, so this installs 32-bit. {reason}"),
        ),
        (offered, _) => offered,
    }
}

/// `Release-5.5` as players say it: `5.5`.
pub(crate) fn vp_version(tag: &str) -> &str {
    tag.strip_prefix(crate::versions::RELEASE_PREFIX)
        .unwrap_or(tag)
}

/// "It is made for Vox Populi 5.5 and 5.4.8." - or nothing, when no list is in.
fn made_for(catalog: &Patch64Catalog) -> String {
    let names: Vec<String> = catalog
        .vp_releases()
        .iter()
        .map(|tag| vp_version(tag).to_owned())
        .collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => format!(" It is made for Vox Populi {one}."),
        [rest @ .., last] => format!(" It is made for Vox Populi {} and {last}.", rest.join(", ")),
    }
}

/// What the 64-bit choice can do for `configuration`, given the patch's releases when they
/// are in.
///
/// The patch's proxy hands the game to the one DLL it was built against - a Release's own -
/// and to no other, so the configuration has to install exactly that DLL: a Vox Populi or
/// Community Patch Release, its Shipped DLL, the 43-civ one only where the patch has a
/// 43-civ pack - and Vox Populi in it, which the patch is made and tested for.
pub(crate) fn offer(
    configuration: &InstallConfiguration,
    catalog: Option<&Patch64Catalog>,
) -> Patch64Offer {
    if matches!(configuration.flavor, Flavor::OwnModsOnly) {
        return Patch64Offer::NotOffered(
            "The 64-bit patch needs the DLL of the Community Patch, and a modpack of only other \
             mods has none."
                .to_owned(),
        );
    }
    // The patch is made and tested for Vox Populi only: with the Community Patch alone it is
    // locked, not hidden, so the choice and why it is not there stay in sight (owner,
    // 2026-12-06).
    if matches!(configuration.flavor, Flavor::CommunityPatch) {
        return Patch64Offer::NotOffered(
            "The 64-bit patch is made and tested only for Vox Populi.".to_owned(),
        );
    }
    let tag = match &configuration.source {
        InstallationSource::LocalRepo { .. } => {
            return Patch64Offer::NotOffered(
                "The 64-bit patch works only with the DLL of a Vox Populi release, and the DLL \
                 of a checkout is compiled here."
                    .to_owned(),
            );
        }
        InstallationSource::UpstreamCache { version } => match version {
            Version::Release(tag) if tag.is_empty() => return Patch64Offer::NotKnownYet,
            Version::Release(tag) => tag,
            other => {
                let label = InstallationSource::UpstreamCache {
                    version: other.clone(),
                }
                .version_label();
                let tail = catalog.map(made_for).unwrap_or_default();
                return Patch64Offer::NotOffered(format!(
                    "The 64-bit patch is made for Vox Populi releases, and {label} is not one.\
                     {tail}"
                ));
            }
        },
    };
    let Some(catalog) = catalog else {
        return Patch64Offer::NotKnownYet;
    };
    let version = vp_version(tag);
    let for_version = catalog.for_vp_release(tag);
    if for_version.is_empty() {
        return Patch64Offer::NotOffered(format!(
            "There is no 64-bit patch for Vox Populi {version} yet.{}",
            made_for(catalog)
        ));
    }
    let forty_three = configuration.forty_three_civs == FortyThreeCivs::Enabled;
    let wanted = match &configuration.patch64 {
        crate::Patch64Choice::SixtyFourBit { release } if !release.is_empty() => {
            Some(release.as_str())
        }
        _ => None,
    };
    let chosen = match wanted {
        Some(label) => match catalog.find(tag, label) {
            Some(release) => release,
            None => {
                return Patch64Offer::NotOffered(format!(
                    "There is no 64-bit patch {label} for Vox Populi {version}."
                ));
            }
        },
        None => match catalog.newest_for(tag, forty_three) {
            Some(release) => release,
            None => {
                return Patch64Offer::NotOffered(format!(
                    "The 64-bit patch for Vox Populi {version} has no 43-civ version yet."
                ));
            }
        },
    };
    if forty_three && !chosen.forty_three_civs {
        return Patch64Offer::NotOffered(format!(
            "The 64-bit patch {} for Vox Populi {version} has no 43-civ version.",
            chosen.label
        ));
    }
    if chosen.needs_newer_launcher {
        return Patch64Offer::NotOffered(update_the_launcher(chosen));
    }
    Patch64Offer::Offered(chosen.clone())
}

/// What the player is told about a release whose `vp64-package.json` is newer than this
/// installer.
pub(crate) fn update_the_launcher(release: &Patch64Release) -> String {
    format!(
        "Update the launcher to install the 64-bit patch {}.",
        release.label
    )
}
