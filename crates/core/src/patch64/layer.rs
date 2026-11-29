//! Putting a Patch Pack into the folder of Vox Populi's DLL (ADR-0022).
//!
//! The pack's files go in beside the DLL exactly as the patch's own installer lays them out:
//! the proxy takes the DLL's name, and Vox Populi's DLL moves aside to the name the proxy
//! falls back to. Everything lands inside `(1) Community Patch`, a Claimed Folder - in MODS
//! for a Mods Deployment, inside the Modpack for a Modpack Deployment - so the next Sync
//! replaces all of it, and nothing here needs an install record of its own.

use std::path::Path;

use super::{KEPT_DLL_FILE_NAME, PROXY_INI_FILE_NAME, Patch64Pack, Patch64Payload, switch};
use crate::{BUILT_DLL_FILE_NAME, InstallError, tree};

/// The pack of `payload` that is made for the DLL hashing to `dll_sha256`: the 43-civ pack
/// for a 43-Civs install, the standard one otherwise. The error says why not, in the player's
/// words.
pub(crate) fn pack_for<'a>(
    payload: &'a Patch64Payload,
    forty_three_civs: bool,
    dll_sha256: &str,
    vp_version: &str,
) -> Result<&'a Patch64Pack, String> {
    let label = &payload.release.label;
    let Some(pack) = payload
        .packs
        .iter()
        .find(|pack| pack.forty_three_civs == forty_three_civs)
    else {
        return Err(if forty_three_civs {
            format!("The 64-bit patch {label} has no 43-civ version.")
        } else {
            format!("The 64-bit patch {label} has no standard version.")
        });
    };
    if pack
        .accepted_dlls
        .iter()
        .any(|accepted| accepted.eq_ignore_ascii_case(dll_sha256))
    {
        Ok(pack)
    } else {
        Err(format!(
            "The 64-bit patch {label} is made for the DLL Vox Populi {vp_version} ships, and \
             the DLL this install would put in is another one."
        ))
    }
}

/// Check every file of `pack` against the hash its installer names, before anything is
/// placed: what the patch's own installer does after unpacking.
pub(crate) fn verify(pack: &Patch64Pack) -> Result<(), InstallError> {
    let damaged = |detail: String| {
        InstallError::Fetch(crate::BoundaryError::new(
            "The downloaded 64-bit patch is damaged. Install again to download it afresh, or \
             pick 32-bit.",
            detail,
        ))
    };
    if pack.files.is_empty() {
        return Err(damaged(format!(
            "{}: the pack lists no files",
            pack.root.display()
        )));
    }
    for (relative, expected) in &pack.files {
        let path = pack.root.join(relative);
        let found = crate::sha256::sha256_hex_of_file(&path)
            .map_err(|error| damaged(format!("read {}: {error}", path.display())))?;
        if !found.eq_ignore_ascii_case(expected) {
            return Err(damaged(format!(
                "{} has SHA-256 {found}, the patch's installer names {expected}",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Put `pack` into `home`, the folder holding Vox Populi's DLL as [`BUILT_DLL_FILE_NAME`].
///
/// Vox Populi's DLL becomes [`KEPT_DLL_FILE_NAME`]; the proxy takes its place; every other
/// file of the pack goes in beside them. `mode_off` keeps a player's off switch across the
/// install, as the patch's own installer does on an update.
pub(crate) fn place(
    pack: &Patch64Pack,
    built: Option<&super::built::Built>,
    home: &Path,
    mode_off: bool,
) -> Result<(), InstallError> {
    let dll = home.join(BUILT_DLL_FILE_NAME);
    let kept = home.join(KEPT_DLL_FILE_NAME);
    tree::copy_file(&dll, &kept)?;
    for (relative, _) in &pack.files {
        let from = pack.root.join(relative);
        let to = home.join(relative);
        if let Some(parent) = to.parent() {
            tree::create_dir_all(parent)?;
        }
        match built.and_then(|built| built.replacement(relative)) {
            Some(super::built::Replacement::Copy(dll)) => tree::copy_file(dll, &to)?,
            Some(super::built::Replacement::Write(bytes)) => tree::write_file(&to, bytes)?,
            None => tree::copy_file(&from, &to)?,
        }
    }
    if mode_off {
        let ini = home.join(PROXY_INI_FILE_NAME);
        switch::set_proxy_key(&ini, "mode", Some("off")).map_err(|error| {
            InstallError::UnsupportedConfiguration {
                message: error.message,
                detail: error.detail,
            }
        })?;
    }
    Ok(())
}

/// Whether the patch is in `home`: its proxy settings and Vox Populi's kept DLL beside it,
/// which is also how the patch's own installer recognises an install made by hand.
pub(crate) fn is_in(home: &Path) -> bool {
    home.join(PROXY_INI_FILE_NAME).is_file() && home.join(KEPT_DLL_FILE_NAME).is_file()
}

/// The patch's version installed in `home`, from the first line of its notice
/// (`Vox Populi 64-bit patch 0.1b5h2, for Vox Populi 5.5`).
pub(crate) fn installed_label(home: &Path) -> Option<String> {
    installed_names(home).map(|(label, _)| label)
}

/// The patch's version and the Vox Populi Release it is for (`Release-5.5`), from the first
/// line of its notice.
pub(crate) fn installed_names(home: &Path) -> Option<(String, String)> {
    let notice = std::fs::read_to_string(home.join("VP64-NOTICE.txt")).ok()?;
    let first = notice.lines().next()?;
    let rest = first.strip_prefix("Vox Populi 64-bit patch ")?;
    let (label, vp) = rest.split_once(',')?;
    let vp = vp.trim().strip_prefix("for Vox Populi ")?.trim();
    let label = label.trim();
    (!label.is_empty() && !vp.is_empty()).then(|| (label.to_owned(), format!("Release-{vp}")))
}
