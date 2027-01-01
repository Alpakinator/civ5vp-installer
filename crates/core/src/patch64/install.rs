//! The 64-bit patch's part of a Deployment, an Uninstall and a Launch (ADR-0022).
//!
//! Before Sync: the release is looked up, downloaded and checked against the game and the DLL
//! the Deployment puts in, so a refusal leaves the game as it was. In Sync: the switch is
//! turned off first when the patch is leaving - the one step there that can refuse - and the
//! pack goes in after the DLL, followed by the release's options and the switch.

use std::path::{Path, PathBuf};

use super::checks::{ExeVerdict, exe_verdict, runtime_shortfall};
use super::switch::{self, ProxyMode};
use super::{file_changes, package, terrain};
use super::{
    OPTIONS_FILE_NAME, PROXY_INI_FILE_NAME, Patch64Catalog, Patch64Offer, Patch64Payload, layer,
    offer::vp_version,
};
use crate::claimed::GameFolders;
use crate::error::InstallError;
use crate::progress::{ProgressReporter, Stage};
use crate::{Core, InstallMode, Patch64Choice, Plan};

/// The game's settings file, which the patch's switch writes into.
const CONFIG_INI_FILE_NAME: &str = "config.ini";

/// A downloaded and checked release of the patch, and which of its packs goes in.
pub(crate) struct Prepared {
    pub payload: Patch64Payload,
    pub pack: usize,
    /// The x64 DLL compiled here for "Compile the DLL myself", with the pack's hashes rewritten
    /// for it (ADR-0023). `None`: the release's own goes in.
    pub built: Option<super::built::Built>,
    /// The SHA-256 of Vox Populi's DLL it goes beside.
    pub dll_sha256: String,
}

impl Prepared {
    fn switch_keys(&self) -> super::Patch64SwitchKeys {
        self.payload
            .release
            .package
            .as_ref()
            .map(|package| package.switch.clone())
            .unwrap_or_default()
    }

    pub(crate) fn pack(&self) -> Option<&super::Patch64Pack> {
        self.payload.packs.get(self.pack)
    }
}

/// The three files the switch writes, for `folders`.
pub(crate) struct SwitchFiles {
    pub config_ini: PathBuf,
    pub options_ini: PathBuf,
}

pub(crate) fn switch_files(folders: &GameFolders) -> Option<SwitchFiles> {
    let documents = folders.documents_root()?;
    Some(SwitchFiles {
        config_ini: documents.join(CONFIG_INI_FILE_NAME),
        options_ini: documents.join(OPTIONS_FILE_NAME),
    })
}

/// Where the patch is installed now, if it is: the folder of the DLL it sits beside, in MODS
/// or inside the Modpack.
///
/// A Modpack is what the game runs, at every start: the patch is installed if it is in the
/// pack's Community Patch, and not if it is not - whatever an earlier install through the
/// Mods menu left in MODS, which a Modpack install keeps (`Plan::removed_folders`) and the
/// game no longer loads. That holds for a pack without the Community Patch too, a pack of the
/// player's own mods: read as "no Community Patch in the pack, so look in MODS", it found a
/// leftover patch the game no longer runs, and its switch was turned back on at the next
/// start - the game without the proxy, drawing no forests and no fog (found 2026-12-05).
pub(crate) fn installed_home(folders: &GameFolders) -> Option<(InstallMode, PathBuf)> {
    let in_the_pack = crate::install::deployed_dll_home(folders, InstallMode::Modpack);
    let (mode, home) = if crate::ClaimedFolder::Modpack.path_in(folders).is_dir() {
        (InstallMode::Modpack, in_the_pack)
    } else {
        (
            InstallMode::Mods,
            crate::install::deployed_dll_home(folders, InstallMode::Mods),
        )
    };
    layer::is_in(&home).then_some((mode, home))
}

/// Whether the 64-bit patch runs the game in the installed Modpack: in its Community Patch,
/// and neither switched off nor failed - else the game runs Vox Populi's 32-bit DLL.
pub(crate) fn runs_in_the_pack(folders: &GameFolders) -> bool {
    let home = crate::install::deployed_dll_home(folders, InstallMode::Modpack);
    layer::is_in(&home)
        && switch::proxy_mode(&home.join(PROXY_INI_FILE_NAME)) == Some(ProxyMode::On)
}

fn refusal(message: String, detail: impl Into<String>) -> InstallError {
    InstallError::UnsupportedConfiguration {
        message,
        detail: detail.into(),
    }
}

pub(super) fn switch_failure(error: switch::SwitchError) -> InstallError {
    InstallError::UnsupportedConfiguration {
        message: error.message,
        detail: error.detail,
    }
}

/// How the patch stands in the game right now - what the page says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Patch64Status {
    /// The patch is not installed.
    NotInstalled,
    /// Installed and switched on: the next game runs 64-bit.
    On { label: Option<String> },
    /// Installed, but its settings are not in `config.ini` yet - the game has never been
    /// started, so it has no `config.ini` to write them into. The installer writes them
    /// once the game has made one.
    WaitingForTheGame { label: Option<String> },
    /// Switched off with the patch's own off switch: the game runs as the 32-bit one.
    SwitchedOff { label: Option<String> },
    /// The patch failed at a game start and switched itself off; its report says why.
    Failed { label: Option<String> },
}

impl Core {
    /// Every installer of the 64-bit patch there is, newest first.
    pub fn patch64_releases(
        &self,
        progress: &ProgressReporter,
    ) -> Result<Patch64Catalog, InstallError> {
        self.source_provider
            .patch64_releases(progress)
            .map_err(InstallError::Fetch)
    }

    /// What the 64-bit choice can do for `configuration`: which release of the patch goes in,
    /// or why none can.
    pub fn patch64_offer(
        &self,
        configuration: &crate::InstallConfiguration,
        lookup: super::Patch64Lookup<'_>,
    ) -> Patch64Offer {
        super::offer::offer_after(configuration, lookup)
    }

    /// The Release "Latest release" means for `configuration`, of `releases` (newest first):
    /// the newest - unless the 64-bit patch is chosen and has nothing for the newest yet, and
    /// then the newest it has a release for. Vox Populi 5.5.1 came out two days before the
    /// patch did (2026-12-08): "Latest" moved the player to it, the card turned 32-bit, and
    /// keeping the patch meant picking 5.5 by name - and a Release picked by name is never
    /// told about the next one, so the patch for 5.5.1 went unseen. With this, the page
    /// stays on 5.5 with the patch, says why, and offers the update once the patch is out.
    /// While the patch's releases are still being looked up, or none has one, the newest.
    pub fn newest_release_for(
        &self,
        configuration: &crate::InstallConfiguration,
        releases: &[String],
        lookup: super::Patch64Lookup<'_>,
    ) -> Option<String> {
        let newest = releases.first()?;
        if !configuration.patch64.is_sixty_four_bit() {
            return Some(newest.clone());
        }
        let Some(catalog) = lookup.catalog() else {
            return Some(newest.clone());
        };
        let has_the_patch = |tag: &String| {
            let mut at = configuration.clone();
            at.source = crate::InstallationSource::UpstreamCache {
                version: crate::Version::Release(tag.clone()),
            };
            matches!(super::offer::offer(&at, Some(catalog)), Patch64Offer::Offered(_))
        };
        let with_the_patch = releases
            .iter()
            .filter(|tag| !catalog.for_vp_release(tag).is_empty())
            .find(|tag| has_the_patch(tag));
        Some(with_the_patch.unwrap_or(newest).clone())
    }

    /// What the page says about a newer Vox Populi Release and the 64-bit patch, for a player
    /// who chose the patch: "Latest release" held back on an older Release because the newest
    /// has no patch yet ([`Self::newest_release_for`]), or a Release picked by name while a
    /// newer one has the patch - the page never moves a pick made by name, so without this
    /// line nothing said the patch had come (a player's report, 2026-12-10). `picked` is the
    /// Release picked by name; `None` when the player follows "Latest release". `in_game` is
    /// the label of the patch in the game, if one is.
    pub fn patch64_release_news(
        &self,
        configuration: &crate::InstallConfiguration,
        picked: Option<&str>,
        in_game: Option<&str>,
        releases: &[String],
        lookup: super::Patch64Lookup<'_>,
    ) -> Option<String> {
        use super::offer::vp_version;
        let newest = releases.first()?;
        let catalog = lookup.catalog()?;
        if !configuration.patch64.is_sixty_four_bit() {
            return None;
        }
        let with_the_patch = self.newest_release_for(configuration, releases, lookup)?;
        // A patch this launcher is too old to install: the one offered, or the one in the
        // game, stays, and nothing else would say there is a newer one.
        if let Some(release) = catalog.needing_a_newer_launcher(picked.unwrap_or(&with_the_patch))
            && in_game != Some(release.label.as_str())
        {
            return Some(super::offer::update_the_launcher(release));
        }
        match picked {
            None if &with_the_patch != newest => Some(format!(
                "Vox Populi {} is out, and there is no 64-bit patch for it yet: \"Latest \
                 release\" stays on {} with the patch until there is. To play {} now, choose \
                 32-bit.",
                vp_version(newest),
                vp_version(&with_the_patch),
                vp_version(newest),
            )),
            None => None,
            Some(picked) => {
                let position = |tag: &str| releases.iter().position(|release| release == tag);
                let newer = match (position(&with_the_patch), position(picked)) {
                    (Some(offered), Some(picked)) => offered < picked,
                    (Some(_), None) => true,
                    _ => false,
                };
                if !newer {
                    return None;
                }
                let mut at = configuration.clone();
                at.source = crate::InstallationSource::UpstreamCache {
                    version: crate::Version::Release(with_the_patch.clone()),
                };
                let Patch64Offer::Offered(release) = super::offer::offer(&at, Some(catalog)) else {
                    return None;
                };
                let latest = if &with_the_patch == newest {
                    "\"Latest release\"".to_owned()
                } else {
                    with_the_patch.clone()
                };
                // That patch is in the game already, put there by its own installer after
                // Vox Populi was updated by hand: not news, but a pick that no longer matches
                // the game (a player's report, 2026-12-11).
                if in_game == Some(release.label.as_str()) {
                    return Some(format!(
                        "The 64-bit patch {} in the game is made for Vox Populi {}, not {}. To \
                         install the two together, open More options and pick {latest} as the \
                         Version.",
                        release.label,
                        vp_version(&with_the_patch),
                        vp_version(picked),
                    ));
                }
                Some(format!(
                    "The 64-bit patch {} is out for Vox Populi {}. To get it, open More options \
                     and pick {latest} as the Version.",
                    release.label,
                    vp_version(&with_the_patch),
                ))
            }
        }
    }

    /// The patch choice `configuration` installs with: the 64-bit patch is the default
    /// wherever there is one for it, and where there is none - an older Version, a checkout,
    /// 43 civilizations without a 43-civ pack - it is 32-bit, which the page says. The
    /// player's preference is kept as they made it, so a Version with the patch brings it
    /// back. While the lookup is pending, the choice stands as made.
    pub fn settled_patch64(
        &self,
        configuration: &crate::InstallConfiguration,
        lookup: super::Patch64Lookup<'_>,
    ) -> Patch64Choice {
        if !configuration.patch64.is_sixty_four_bit() {
            return Patch64Choice::ThirtyTwoBit;
        }
        match super::offer::offer_after(configuration, lookup) {
            Patch64Offer::NotOffered(_) => Patch64Choice::ThirtyTwoBit,
            Patch64Offer::Offered(_) | Patch64Offer::NotKnownYet => configuration.patch64.clone(),
        }
    }

    /// The release of the patch installed now, as the catalog lists it.
    pub fn installed_patch64_release(
        &self,
        folders: &GameFolders,
        catalog: &Patch64Catalog,
    ) -> Option<super::Patch64Release> {
        let (_, home) = installed_home(folders)?;
        let (label, vp_release) = self.installed_patch64_names(&home)?;
        catalog.find(&vp_release, &label).cloned()
    }

    /// The options `release` of the patch has, as its options page groups them: what its
    /// `vp64-package.json` lists, which came with the list of releases; or read from
    /// its installer, which is in the App Data Store once it has been installed (downloaded
    /// otherwise). Empty when the installer's page could not be read.
    pub fn patch64_option_tree(
        &self,
        release: &super::Patch64Release,
        progress: &ProgressReporter,
    ) -> Result<Vec<super::Patch64OptionGroup>, InstallError> {
        if let Some(package) = &release.package {
            return Ok(package.options.clone());
        }
        self.source_provider
            .materialize_patch64(release, false, progress)
            .map(|payload| {
                // What an install writes for each option: the release's option set, the same
                // in every pack of a release.
                let set = payload
                    .packs
                    .first()
                    .map(|pack| pack.release_options.clone())
                    .unwrap_or_default();
                let mut options = payload.options;
                for option in options.iter_mut().flat_map(|group| &mut group.options) {
                    if let Some(setting) = set.iter().find(|setting| {
                        setting.section.eq_ignore_ascii_case(&option.section)
                            && setting.key.eq_ignore_ascii_case(&option.key)
                    }) {
                        option.installs_as = Some(setting.value);
                    }
                }
                options
            })
            .map_err(InstallError::Fetch)
    }

    /// The options of `tree` as `VP64Options.ini` sets them now: a read of one small file.
    pub fn patch64_option_values(
        &self,
        folders: &GameFolders,
        tree: &[super::Patch64OptionGroup],
    ) -> Vec<super::Patch64OptionSection> {
        // On, or on with the next install; off only where the player or the patch switched it
        // off.
        let status = self.patch64_status(folders);
        let switch_on = !matches!(
            status,
            Patch64Status::SwitchedOff { .. } | Patch64Status::Failed { .. }
        );
        let installed = status != Patch64Status::NotInstalled;
        match switch_files(folders) {
            Some(files) => super::options::read(tree, &files.options_ini, switch_on, installed),
            None => super::options::read(tree, Path::new(""), switch_on, installed),
        }
    }

    /// Set one of the patch's options for its next start. Never while the game runs - the
    /// caller makes sure of that, as for the Launch ticks - unless the patch in the game takes
    /// changes then ([`super::Patch64Package::options_live`]).
    pub fn set_patch64_option(
        &self,
        folders: &GameFolders,
        option: &super::Patch64Option,
        value: i32,
    ) -> Result<String, InstallError> {
        if option.locked {
            return Err(refusal(
                format!(
                    "\"{}\" is set when the 64-bit patch is switched on, not by hand.",
                    option.title
                ),
                format!("set_patch64_option: {} is locked", option.key),
            ));
        }
        let files = switch_files(folders)
            .ok_or_else(|| super::options::no_documents_folder("set_patch64_option"))?;
        switch::set_option_line(
            &files.options_ini,
            &option.section,
            &option.key,
            &super::options::line_value(option, value),
        )
        .map_err(switch_failure)?;
        Ok(format!(
            "64-bit patch option: [{}] {} = {} in {}",
            option.section,
            option.key,
            super::options::line_value(option, value),
            files.options_ini.display()
        ))
    }

    /// Set every option of `tree` back to what the release ships it with (owner, 2026-12-01):
    /// its option set where that names the option, the patch's default elsewhere - what the
    /// patch's own installer leaves in a file that set nothing. The switch's options are
    /// the switch's and stay. Only the lines that differ are written, in one write: a running game
    /// that takes changes sees all of them or none. What was written, one line each. While the game
    /// runs only as for one option ([`Self::set_patch64_option`]).
    pub fn reset_patch64_options(
        &self,
        folders: &GameFolders,
        tree: &[super::Patch64OptionGroup],
    ) -> Result<Vec<String>, InstallError> {
        let files = switch_files(folders)
            .ok_or_else(|| super::options::no_documents_folder("reset_patch64_options"))?;
        let sections = self.patch64_option_values(folders, tree);
        let lines: Vec<(&str, &str, String)> = sections
            .iter()
            .flat_map(|section| &section.options)
            .filter(|state| !state.is_as_shipped())
            .map(|state| {
                (
                    state.option.section.as_str(),
                    state.option.key.as_str(),
                    super::options::line_value(&state.option, state.shipped_value()),
                )
            })
            .collect();
        switch::set_option_lines(&files.options_ini, &lines).map_err(switch_failure)?;
        Ok(lines
            .iter()
            .map(|(section, key, value)| {
                format!(
                    "64-bit patch option: [{section}] {key} = {value} in {}",
                    files.options_ini.display()
                )
            })
            .collect())
    }

    /// How the patch stands in the game right now.
    pub fn patch64_status(&self, folders: &GameFolders) -> Patch64Status {
        let Some((_, home)) = installed_home(folders) else {
            return Patch64Status::NotInstalled;
        };
        let label = self.installed_patch64_names(&home).map(|(label, _)| label);
        match switch::proxy_mode(&home.join(PROXY_INI_FILE_NAME)) {
            Some(ProxyMode::Off) => return Patch64Status::SwitchedOff { label },
            Some(ProxyMode::Failed) => return Patch64Status::Failed { label },
            Some(ProxyMode::On) | None => {}
        }
        // On once its settings are in: a game first started from Steam has its config.ini
        // and not the patch's settings in it, until the switch is settled.
        match switch_files(folders) {
            Some(files)
                if switch::config_status(
                    &files.config_ini,
                    &self.patch64_switch_keys(Some(&home)),
                ) != switch::SwitchState::On
                    || switch::renderer_status(&files.options_ini) != switch::SwitchState::On =>
            {
                Patch64Status::WaitingForTheGame { label }
            }
            _ => Patch64Status::On { label },
        }
    }

    /// Make the patch's switch whole again where it is on but its settings are not all in
    /// place - the game made its first `config.ini` since the install, or the player reset
    /// it. Called before a Launch and when the game closes. Changes nothing for a patch that
    /// is switched off or failed: that is the player's, or the patch's, decision.
    pub fn settle_patch64_switch(&self, folders: &GameFolders) -> Option<String> {
        let (_, home) = installed_home(folders)?;
        let proxy_ini = home.join(PROXY_INI_FILE_NAME);
        if switch::proxy_mode(&proxy_ini) != Some(ProxyMode::On) {
            return None;
        }
        let files = switch_files(folders)?;
        let keys = self.patch64_switch_keys(Some(&home));
        if switch::config_status(&files.config_ini, &keys) == switch::SwitchState::On
            && switch::renderer_status(&files.options_ini) == switch::SwitchState::On
        {
            return None;
        }
        if switch::config_status(&files.config_ini, &keys) == switch::SwitchState::NoFile {
            return None;
        }
        match switch::switch_on(&files.config_ini, &proxy_ini, &files.options_ini, &keys) {
            Ok(_) => {
                // The game made this file with its config.ini. A failure is worth no more
                // than the log: the patch runs without the cap.
                let caps = self
                    .laid_patch64_package(&home)
                    .map(|package| package.graphics_caps.clone())
                    .unwrap_or_default();
                let _ = terrain::cap_on(&files.config_ini, &caps);
                Some("The settings of the 64-bit patch are now in config.ini.".to_owned())
            }
            Err(error) => Some(format!("{} ({})", error.message, error.detail)),
        }
    }

    /// Switch the patch on again after its off switch, or after it failed at a start: the
    /// patch's own "Try again next start".
    pub fn switch_patch64_on(&self, folders: &GameFolders) -> Result<(), InstallError> {
        let (_, home) = installed_home(folders).ok_or_else(|| {
            refusal(
                "The 64-bit patch is not installed.".to_owned(),
                "switch_patch64_on: no patch in either home",
            )
        })?;
        let files = switch_files(folders).ok_or_else(|| {
            refusal(
                "The Civilization 5 Documents folder is not chosen yet.".to_owned(),
                "switch_patch64_on: no documents root",
            )
        })?;
        let proxy_ini = home.join(PROXY_INI_FILE_NAME);
        let keys = self.patch64_switch_keys(Some(&home));
        if switch::config_status(&files.config_ini, &keys) == switch::SwitchState::NoFile {
            // Nothing to write into yet: mode=on is the whole switch until the game makes
            // its config.ini, and the rest follows then.
            switch::set_proxy_key(&proxy_ini, "failed", None).map_err(switch_failure)?;
            switch::set_proxy_key(&proxy_ini, "mode", Some("on")).map_err(switch_failure)?;
            return Ok(());
        }
        switch::switch_on(&files.config_ini, &proxy_ini, &files.options_ini, &keys)
            .map(|_| ())
            .map_err(switch_failure)
    }

    /// Everything about the patch that can fail, before Sync: which release, downloaded,
    /// checked against the game's EXE and against the DLL `dll` this Deployment puts in.
    /// `None` for a 32-bit install.
    pub(crate) fn prepare_patch64(
        &self,
        plan: &Plan,
        dll: Option<&Path>,
        // The mods whose source goes into the x64 DLL (ADR-0048).
        mods: &[crate::dll_mods::DllMod],
        // The list of the patch's releases, when it was asked for already.
        catalog: Option<Result<Patch64Catalog, InstallError>>,
        progress: &ProgressReporter,
    ) -> Result<Option<Prepared>, InstallError> {
        let configuration = &plan.configuration;
        if !configuration.patch64.is_sixty_four_bit() {
            return Ok(None);
        }
        let pick_32 = " Pick 32-bit to install without it.";
        let catalog = catalog.unwrap_or_else(|| self.patch64_releases(progress));
        let catalog = catalog.map_err(|error| {
            refusal(
                format!(
                    "Could not look up the releases of the 64-bit patch. Check the internet \
                     connection and try again.{pick_32}"
                ),
                format!("patch64_releases: {}", error.log_detail()),
            )
        })?;
        // A mod with programs of its own takes the release they are made for (ADR-0048).
        let mut configuration = configuration.clone();
        if let Some((_, choice)) = crate::dll_mods::release_for(mods, &configuration, &catalog) {
            configuration.patch64 = choice;
        }
        let release = match super::offer::offer(&configuration, Some(&catalog)) {
            Patch64Offer::Offered(release) => release,
            Patch64Offer::NotOffered(reason) => {
                return Err(refusal(
                    format!("{reason}{pick_32}"),
                    "patch64: not offered",
                ));
            }
            Patch64Offer::NotKnownYet => {
                return Err(refusal(
                    format!("It is not known yet which 64-bit patch fits this install.{pick_32}"),
                    "patch64: version not resolved",
                ));
            }
        };
        crate::dll_mods::check_release(mods, &configuration, &catalog)?;
        let Some(dll) = dll else {
            return Err(refusal(
                format!("The 64-bit patch needs the DLL of the Community Patch.{pick_32}"),
                "patch64: no DLL",
            ));
        };
        progress.report(
            Stage::Fetch,
            format!(
                "Getting the 64-bit patch {} for Vox Populi {}.",
                release.label,
                vp_version(&release.vp_release)
            ),
        );
        let payload = self
            .source_provider
            .materialize_patch64(
                &release,
                configuration.forty_three_civs == crate::FortyThreeCivs::Enabled,
                progress,
            )
            .map_err(InstallError::Fetch)?;

        match exe_verdict(&plan.folders.game_root, &payload.exe_builds) {
            ExeVerdict::Ready => {}
            ExeVerdict::NotChecked => progress.report(
                Stage::Fetch,
                "Could not read which game builds this 64-bit patch supports, so the game \
                 build was not checked. The patch checks it itself when the game starts.",
            ),
            ExeVerdict::NotReady { steam_build } => progress.heads_up(
                Stage::Fetch,
                format!(
                    "Civilization V is Steam build {steam_build}, and the 64-bit patch {} does \
                     not support it yet. When the game starts, the patch switches itself off \
                     with a message, and the game runs as 32-bit until a new patch is out.",
                    release.label
                ),
            ),
            ExeVerdict::Unknown(stamp) => {
                return Err(refusal(
                    format!(
                        "Civilization V was updated to a build that the 64-bit patch {} does \
                         not know yet, so the patch would only switch itself off. Pick 32-bit \
                         for now, and look for a newer patch at {}.",
                        release.label,
                        super::PATCH64_RELEASES_PAGE
                    ),
                    format!(
                        "CivilizationV_DX11.exe PE stamp 0x{:08X}, SizeOfImage 0x{:08X}",
                        stamp.time_date_stamp, stamp.size_of_image
                    ),
                ));
            }
            ExeVerdict::Missing => {
                return Err(refusal(
                    format!(
                        "The 64-bit patch runs in the DirectX 11 version of the game, and \
                         CivilizationV_DX11.exe is not in {}.{pick_32}",
                        plan.folders.game_root.display()
                    ),
                    "patch64: no CivilizationV_DX11.exe",
                ));
            }
        }

        let dll_sha256 =
            crate::sha256::sha256_hex_of_file(dll).map_err(|cause| InstallError::Deployment {
                action: "read",
                path: dll.to_path_buf(),
                cause,
            })?;
        let forty_three = configuration.forty_three_civs == crate::FortyThreeCivs::Enabled;
        let pack = layer::pack_for(
            &payload,
            forty_three,
            &dll_sha256,
            vp_version(&release.vp_release),
        )
        .map_err(|reason| {
            refusal(
                format!("{reason}{pick_32}"),
                format!("patch64: DLL SHA-256 {dll_sha256} not accepted"),
            )
        })?;
        layer::verify(pack)?;
        let index = payload
            .packs
            .iter()
            .position(|candidate| std::ptr::eq(candidate, pack))
            .unwrap_or_default();

        if let Some(shortfall) = runtime_shortfall(payload.runtime_minimum.as_deref()) {
            progress.heads_up(Stage::Fetch, shortfall);
        }
        let built = if !mods.is_empty() {
            // The mods are only in a DLL compiled here or by the mod's author: the release's in
            // its place would be an install without them, so a failure ends it.
            match self.ready_patch64(&configuration, &payload.release, pack, mods, progress)? {
                Some(built) => Some(built),
                None => Some(self.compile_patch64(plan, &payload.release, pack, mods, progress)?),
            }
        } else if configuration.dll_source == crate::DllSource::AlwaysCompile {
            match self.compile_patch64(plan, &payload.release, pack, &[], progress) {
                Ok(built) => Some(built),
                // A compile the player cancelled is not one that failed: nothing falls back.
                Err(error) if progress.is_cancelled() => return Err(error),
                // A DLL that cannot be compiled here - its source or build tools not
                // published, the tools not downloaded, the compile failed - does not cost the
                // player the install (owner, 2026-11-30): the pack holds the release's DLL,
                // nothing of the game is touched yet, and the result says what happened.
                Err(error) => {
                    progress.report(
                        Stage::Build,
                        format!("64-bit compile: {}", error.log_detail()),
                    );
                    let why = match &error {
                        InstallError::Fetch(error) | InstallError::Build(error) => {
                            error.message().to_owned()
                        }
                        other => other.user_message(),
                    };
                    progress.heads_up(
                        Stage::Build,
                        format!("{why} The DLL of the release is installed instead."),
                    );
                    None
                }
            }
        } else {
            None
        };
        progress.report(
            Stage::Fetch,
            format!("The 64-bit patch {} is ready.", payload.release.label),
        );
        Ok(Some(Prepared {
            payload,
            pack: index,
            built,
            dll_sha256,
        }))
    }

    /// The DLL the author of the only DLL mod compiled, with the pack's hashes rewritten for it,
    /// where it is exactly the one this Deployment would compile (ADR-0048). `None`: compile.
    fn ready_patch64(
        &self,
        configuration: &crate::InstallConfiguration,
        release: &super::Patch64Release,
        pack: &super::Patch64Pack,
        mods: &[crate::dll_mods::DllMod],
        progress: &ProgressReporter,
    ) -> Result<Option<super::built::Built>, InstallError> {
        let all: Vec<&crate::dll_mods::DllMod> = mods.iter().collect();
        let (Some(this), Some(ready)) = (
            mods.first(),
            crate::dll_mods::ready_dll(&all, configuration, &release.label),
        ) else {
            return Ok(None);
        };
        if !crate::dll_mods::ready_is_current(this, ready)? {
            progress.report(
                Stage::Build,
                format!(
                    "The source code of \"{}\" was changed after its ready-made DLL was \
                     compiled, so the DLL is compiled here.",
                    this.name
                ),
            );
            return Ok(None);
        }
        let changed = super::built::Changed { tag: &ready.tag, mods };
        let built = restamped(pack, &ready.path, Some(&changed), release)?;
        progress.report(
            Stage::Build,
            format!(
                "The DLL that \"{}\" brings ready-made for the 64-bit patch {} is used: \
                 nothing has to be compiled.",
                this.name, release.label
            ),
        );
        Ok(Some(built))
    }

    /// "Compile the DLL myself" with the patch: its x64 DLL compiled from the patch's own source
    /// at the commit the release was built from, checked against the release's, and the pack's
    /// hashes rewritten for it (ADR-0023). A DLL compiled earlier for the same source, toolchain
    /// and settings is used again.
    fn compile_patch64(
        &self,
        plan: &Plan,
        release: &super::Patch64Release,
        pack: &super::Patch64Pack,
        mods: &[crate::dll_mods::DllMod],
        progress: &ProgressReporter,
    ) -> Result<super::built::Built, InstallError> {
        let Some(fork_commit) = pack.fork_commit.as_deref() else {
            return Err(refusal(
                format!(
                    "The 64-bit patch {} does not say which source its DLL was built from, so \
                     it cannot be compiled here.",
                    release.label
                ),
                "patch64: manifest has no built.fork_commit",
            ));
        };
        if release
            .package
            .as_ref()
            .is_some_and(|package| package.dll_build_unread)
        {
            return Err(refusal(
                format!(
                    "The 64-bit patch {} says how its DLL is compiled in a way this launcher \
                     cannot read.",
                    release.label
                ),
                "patch64: dll_build of vp64-package.json left out",
            ));
        }
        let identity = self.toolchain_runner.patch64_toolchain_identity();
        let dll_build = release
            .package
            .as_ref()
            .and_then(|package| package.dll_build.as_ref());
        // Another compiler makes another DLL: the profile fits one, and the release was tested
        // with one.
        if let Some(build) = dll_build
            && identity.split('+').next() != Some(format!("llvm-{}", build.llvm).as_str())
        {
            return Err(refusal(
                format!(
                    "The 64-bit patch {} is compiled with LLVM {}, and this launcher brings \
                     another version.",
                    release.label, build.llvm
                ),
                format!("patch64: toolchain {identity}"),
            ));
        }
        let marker_defines = dll_build.map(|build| build.marker_defines.clone());
        let source_root = self
            .source_provider
            .materialize_patch64_source(
                release,
                fork_commit,
                pack.tools_commit.as_deref(),
                progress,
            )
            .map_err(InstallError::Fetch)?;
        // The release's own profile, where it publishes one for this source: the DLL is then
        // optimised as the release's is.
        let profile = self
            .source_provider
            .patch64_profile(release, fork_commit, progress)
            .map_err(InstallError::Fetch)?;
        let profile_sha = profile
            .as_ref()
            .and(release.profile.as_ref())
            .and_then(|profile| profile.sha256.clone())
            .unwrap_or_else(|| "no profile".to_owned());
        let merged = if mods.is_empty() {
            None
        } else {
            Some(crate::dll_mods::merge(
                self.source_provider.as_ref(),
                mods,
                &source_root,
                &release.label,
                &self.work_dir.join("build").join("dll-mods"),
                progress,
            )?)
        };
        // Nothing in the key without mods, so a DLL compiled before there were any is used again.
        let mods_key = merged
            .as_ref()
            .map(|merged| format!("\nmods.{}", merged.tag))
            .unwrap_or_default();
        let cpp_standard = crate::CppStandard::default();
        // A release without the list keeps the key it had.
        let defines = marker_defines.as_ref().map_or_else(String::new, |markers| {
            markers.iter().fold("\ndefines".to_owned(), |all, (header, defines)| {
                format!("{all}\n{header} {}", defines.join(" "))
            })
        });
        let key = crate::sha256::sha256_hex(
            format!(
                "{fork_commit}\n{}\n{identity}\n{}\n{}\n{profile_sha}{defines}{mods_key}",
                release.tag,
                cpp_standard.token(),
                pack.forty_three_civs
            )
            .as_bytes(),
        );
        let build_dir = self
            .work_dir
            .join("build")
            .join("patch64")
            .join(key.get(..16).unwrap_or(&key));
        let output_path = build_dir.join("CvGameCore_Expansion2_x64.dll");
        if output_path.is_file() {
            progress.report(
                Stage::Build,
                "A 64-bit DLL was compiled here before from the same source and settings, so \
                 it is used again.",
            );
        } else {
            crate::tree::create_dir_all(&build_dir)?;
            let why = if mods.is_empty() {
                "as asked".to_owned()
            } else {
                format!("with {}", crate::dll_mods::names(mods))
            };
            progress.report(
                Stage::Build,
                format!(
                    "Compiling the DLL of the 64-bit patch from its source code, {why} ({}). \
                     The 32-bit DLL it falls back to is still the one from Vox Populi {}.",
                    cpp_standard.token(),
                    vp_version(&release.vp_release)
                ),
            );
            let request = crate::Patch64BuildRequest {
                source_root: merged
                    .as_ref()
                    .map_or(source_root, |merged| merged.root.clone()),
                runtime_dir: pack.root.join("VP64"),
                forty_three_civs: plan.configuration.forty_three_civs,
                cpp_standard,
                mods: merged.as_ref().map(|merged| crate::MergedMods {
                    tag: merged.tag.clone(),
                    added_sources: merged.added_sources.clone(),
                }),
                profile,
                marker_defines,
                output_path: output_path.clone(),
            };
            self.toolchain_runner
                .build_patch64_dll(&request, progress)
                .map_err(|error| {
                    if mods.is_empty() || progress.is_cancelled() {
                        return InstallError::Build(error);
                    }
                    refusal(
                        format!(
                            "The game's DLL could not be built with {}. {} If the DLL builds \
                             without {}, the fault is in the source code of the mod: tell its \
                             author. The game is unchanged.",
                            crate::dll_mods::names(mods),
                            error.message(),
                            if mods.len() == 1 { "it" } else { "one of them" },
                        ),
                        error.detail().to_owned(),
                    )
                })?;
        }
        let changed = merged.as_ref().map(|merged| super::built::Changed {
            tag: &merged.tag,
            mods,
        });
        let built = restamped(pack, &output_path, changed.as_ref(), release)?;
        progress.report(Stage::Build, "The 64-bit DLL is compiled and checked.");
        Ok(built)
    }

    /// Sync's first step for the patch, before anything is removed: when this Deployment does
    /// not put the patch in, its switch goes off, so the game's own settings are back before
    /// the files that could put them back are gone. It goes off too when the release going in
    /// sets other keys of `config.ini` than the one in the game: only the old one's list says
    /// which to put back. Returns whether the patch now installed is switched off by the
    /// player, whose switch the new install keeps.
    pub(crate) fn patch64_before_sync(
        &self,
        plan: &Plan,
        prepared: Option<&Prepared>,
        progress: &ProgressReporter,
    ) -> Result<bool, InstallError> {
        let mode_off = installed_home(&plan.folders).is_some_and(|(_, home)| {
            switch::proxy_mode(&home.join(PROXY_INI_FILE_NAME)) == Some(ProxyMode::Off)
        });
        match prepared {
            None => self.switch_patch64_off(&plan.folders, progress)?,
            Some(prepared) => {
                let home = installed_home(&plan.folders).map(|(_, home)| home);
                if home.is_some()
                    && self.patch64_switch_keys(home.as_deref()) != prepared.switch_keys()
                {
                    self.patch64_settings_back(&plan.folders, progress)?;
                }
            }
        }
        Ok(mode_off)
    }

    /// The patch's settings out of the game's files, if they were ever put in: what the
    /// patch's own removal does first.
    pub(crate) fn switch_patch64_off(
        &self,
        folders: &GameFolders,
        progress: &ProgressReporter,
    ) -> Result<(), InstallError> {
        let Some(files) = switch_files(folders) else {
            return Ok(());
        };
        self.patch64_settings_back(folders, progress)?;
        match terrain::cap_off(&files.config_ini) {
            Ok(Some(said)) => {
                progress.report(Stage::Sync, format!("64-bit patch terrain setting: {said}"));
            }
            Ok(None) => {}
            // The game runs with the cap too, so the way out does not stop for it.
            Err(error) => progress.report(
                Stage::Sync,
                format!(
                    "64-bit patch terrain setting: {}. The record of your own number is kept, and \
                     the next install as 32-bit or Uninstall tries again.",
                    error.detail
                ),
            ),
        }
        Ok(())
    }

    /// The switch off, if it was ever turned on.
    fn patch64_settings_back(
        &self,
        folders: &GameFolders,
        progress: &ProgressReporter,
    ) -> Result<(), InstallError> {
        let Some(files) = switch_files(folders) else {
            return Ok(());
        };
        if !switch::switch_was_turned_on(&files.config_ini, &files.options_ini) {
            return Ok(());
        }
        // Without a config.ini - deleted, the usual first step when the game misbehaves -
        // there is nothing to put the game's settings back into, and no reason to refuse an
        // Uninstall for it.
        let report = if files.config_ini.exists() {
            let home = installed_home(folders).map(|(_, home)| home);
            let keys = self.patch64_switch_keys(home.as_deref());
            switch::switch_off(&files.config_ini, None, &files.options_ini, &keys)
        } else {
            switch::switch_off_without_config(&files.config_ini, &files.options_ini)
        }
        .map_err(switch_failure)?;
        progress.report(
            Stage::Sync,
            "Put the original game settings back in config.ini and removed those of the 64-bit \
             patch.",
        );
        if let Some(note) = report.note {
            progress.report(Stage::Sync, format!("64-bit patch switch: {note}"));
        }
        Ok(())
    }

    /// Sync's step for the patch once the DLL is in `home`: the pack beside it, the files of Vox
    /// Populi it changes, the release's options, and the switch - unless the player had switched
    /// the patch off, which stays so.
    pub(crate) fn patch64_after_dll(
        &self,
        plan: &Plan,
        prepared: &Prepared,
        home: &Path,
        mode_off: bool,
        progress: &ProgressReporter,
    ) -> Result<(), InstallError> {
        let Some(pack) = prepared.pack() else {
            return Ok(());
        };
        layer::place(pack, prepared.built.as_ref(), home, mode_off)?;
        let label = &prepared.payload.release.label;
        progress.report(
            Stage::Sync,
            format!(
                "Installed the 64-bit patch {label}{}.",
                if pack.forty_three_civs {
                    " (43 civilizations)"
                } else {
                    ""
                }
            ),
        );
        if let Some(package) = &prepared.payload.release.package {
            crate::tree::write_file(
                &package::under(home, package::LAID_PACKAGE_FILE),
                package.text.as_bytes(),
            )?;
            self.patch64_file_changes(plan, prepared, home, progress)?;
        }
        let Some(files) = switch_files(&plan.folders) else {
            return Ok(());
        };
        let caps = prepared
            .payload
            .release
            .package
            .as_ref()
            .map(|package| package.graphics_caps.clone())
            .unwrap_or_default();
        match terrain::cap_on(&files.config_ini, &caps) {
            Ok(Some(said)) => {
                progress.report(Stage::Sync, format!("64-bit patch terrain setting: {said}"));
            }
            Ok(None) => {}
            // The patch runs without it, so the install does not stop for it.
            Err(error) => progress.report(
                Stage::Sync,
                format!("64-bit patch terrain setting: {}", error.detail),
            ),
        }
        let head = prepared
            .payload
            .release
            .package
            .as_ref()
            .map(|package| package.options_file_head.clone())
            .unwrap_or_default();
        match super::options::write_release_set(
            &files.options_ini,
            label,
            &head,
            &pack.release_options,
        ) {
            Ok(written) if !written.is_empty() => {
                progress.report(
                    Stage::Sync,
                    format!(
                        "Wrote the 64-bit patch options of this release: {}.",
                        written.join("; ")
                    ),
                );
            }
            Ok(_) => {}
            Err(error) => progress.heads_up(Stage::Sync, error.message),
        }
        if mode_off {
            progress.heads_up(
                Stage::Sync,
                "The 64-bit patch stays switched off, as you left it.",
            );
            return Ok(());
        }
        let keys = prepared.switch_keys();
        if switch::config_status(&files.config_ini, &keys) == switch::SwitchState::NoFile {
            progress.report(
                Stage::Sync,
                "The game has not made its config.ini yet. The settings of the 64-bit patch go \
                 in after the game has been started once.",
            );
            return Ok(());
        }
        let proxy_ini = home.join(PROXY_INI_FILE_NAME);
        match switch::switch_on(&files.config_ini, &proxy_ini, &files.options_ini, &keys) {
            Ok(report) => {
                progress.report(
                    Stage::Sync,
                    format!(
                        "Switched the 64-bit patch on ({}).",
                        if report.keys.is_empty() {
                            "it was on already".to_owned()
                        } else {
                            report.keys.join(", ")
                        }
                    ),
                );
            }
            Err(error) => {
                // The files are in; without the switch the patch runs with the game drawing
                // the map itself, which is safe. Said rather than undone.
                progress.report(
                    Stage::Sync,
                    format!("64-bit patch switch: {}", error.detail),
                );
                progress.heads_up(
                    Stage::Sync,
                    format!(
                        "The 64-bit patch is installed, but its settings could not be switched \
                         on: {} Until they are, the game draws the map itself.",
                        error.message
                    ),
                );
            }
        }
        Ok(())
    }

    /// The files of Vox Populi the release changes, and the note of them in the proxy's settings.
    fn patch64_file_changes(
        &self,
        plan: &Plan,
        prepared: &Prepared,
        home: &Path,
        progress: &ProgressReporter,
    ) -> Result<(), InstallError> {
        let outcome = file_changes::place(
            &prepared.payload,
            &plan.folders,
            plan.configuration.install_mode,
            home,
            &prepared.dll_sha256,
        )?;
        for path in &outcome.placed {
            progress.report(
                Stage::Sync,
                format!("Changed for the 64-bit patch: {}.", path.display()),
            );
        }
        for line in &outcome.lines {
            progress.report(Stage::Sync, format!("64-bit patch: {line}"));
        }
        if !outcome.left.is_empty() {
            progress.heads_up(
                Stage::Sync,
                format!(
                    "The 64-bit patch fixes some files of Vox Populi, and left these as they \
                     are, because something else had changed them, the modpack's second copy of \
                     them is missing, or they are not in a folder this launcher changes: {}.",
                    outcome.left.join(", ")
                ),
            );
        }
        file_changes::note_in(&home.join(PROXY_INI_FILE_NAME), &outcome.lines)
    }
}

fn restamped(
    pack: &super::Patch64Pack,
    dll: &Path,
    changed: Option<&super::built::Changed<'_>>,
    release: &super::Patch64Release,
) -> Result<super::built::Built, InstallError> {
    super::built::restamp(pack, dll, changed).map_err(|detail| {
        refusal(
            format!(
                "The compiled 64-bit DLL could not be put into the pack of the patch {}.",
                release.label
            ),
            format!("patch64 restamp: {detail}"),
        )
    })
}

/// The configuration a Deployment records: `chosen` with the patch's release named, so the
/// record says what went in rather than "the newest".
pub(crate) fn as_installed(
    chosen: &crate::InstallConfiguration,
    prepared: Option<&Prepared>,
) -> crate::InstallConfiguration {
    let mut recorded = chosen.clone();
    recorded.patch64 = match prepared {
        Some(prepared) => Patch64Choice::SixtyFourBit {
            release: prepared.payload.release.label.clone(),
        },
        None => Patch64Choice::ThirtyTwoBit,
    };
    recorded
}
