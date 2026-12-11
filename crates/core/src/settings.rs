//! The App Data Store, what the installer remembers in it, and what it knows at launch.
//!
//! The store is the single installer-owned directory in the platform's app-data location. The
//! Upstream Cache, the Toolchain Cache and the log file share it with the settings file and
//! the Core's work directory.
//!
//! The file format is hand-rolled `key = value` lines. That is a deliberate choice, made for
//! the same reason as the VDF parser and the CLI parser: the Core has no dependencies, and a
//! settings file a player can open and read is worth more here than a schema.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::configuration::{
    BuildConfiguration, DllSource, Eui, Flavor, FortyThreeCivs, InstallConfiguration, InstallMode,
    InstallationSource, LuaJitEngine, MenuTheme, Version,
};
use crate::detect::{self, Detection, FolderRejected, SearchLocations};
use crate::mod_groups::{self, ModGroup};

/// The settings file's name inside the App Data Store.
const SETTINGS_FILE_NAME: &str = "settings.txt";

const HEADER: &str = "\
# Civ 5 VP Installer - remembered settings.
# Written by the installer whenever something worth remembering changes.
# Lines it does not understand are ignored, so editing this by hand is safe enough.
";

/// Something that stopped the installer remembering, or reading what it remembered.
#[derive(Debug)]
pub enum SettingsError {
    /// The platform did not say where app data goes.
    NoAppDataLocation { variable: &'static str },
    /// A file operation against the App Data Store failed.
    Io {
        /// What was being attempted, e.g. "read" - used to build the log line.
        action: &'static str,
        path: PathBuf,
        cause: io::Error,
    },
}

impl SettingsError {
    /// The sentence shown in the UI.
    pub fn user_message(&self) -> String {
        match self {
            Self::NoAppDataLocation { .. } => "Could not find a place to keep the files of the \
                 installer, so your settings will not be remembered."
                .to_owned(),
            Self::Io { path, .. } => format!(
                "Could not use {}, so your settings will not be remembered. Check that the \
                 folder exists and is not read-only.",
                path.display()
            ),
        }
    }

    /// The full detail, for the log file.
    pub fn log_detail(&self) -> String {
        match self {
            Self::NoAppDataLocation { variable } => {
                format!("app data store: {variable} is not set")
            }
            Self::Io {
                action,
                path,
                cause,
            } => format!(
                "app data store: {action} {} failed: {cause}",
                path.display()
            ),
        }
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for SettingsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { cause, .. } => Some(cause),
            Self::NoAppDataLocation { .. } => None,
        }
    }
}

/// The installer-owned directory in the platform's app-data location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDataStore {
    root: PathBuf,
}

impl AppDataStore {
    /// The real one: `%LOCALAPPDATA%\Civ 5 VP Installer` on Windows, the XDG data directory on
    /// Linux. The directory is not created until something is written to it.
    pub fn for_this_platform() -> Result<Self, SettingsError> {
        match detect::app_data_root() {
            Some(root) => Ok(Self { root }),
            None => Err(SettingsError::NoAppDataLocation {
                variable: detect::APP_DATA_VARIABLE,
            }),
        }
    }

    /// A store wherever the caller says. How the tests get one that is not the user's.
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join(SETTINGS_FILE_NAME)
    }

    /// Read what was remembered. A store that has never been written to is a first run, not a
    /// failure, and neither is a line this version does not understand.
    pub fn load(&self) -> Result<Settings, SettingsError> {
        let path = self.settings_file();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(cause) => {
                return Err(SettingsError::Io {
                    action: "read",
                    path,
                    cause,
                });
            }
        };
        Ok(Settings::parse(&text))
    }

    /// Everything the store currently holds, in bytes - the Upstream Cache, the Toolchain
    /// Cache, settings, logs. Unreadable entries count as zero rather than
    /// failing: the answer is for a label, not an audit.
    pub fn size_on_disk(&self) -> u64 {
        directory_size(&self.root)
    }

    /// The one thing in the store that is not the installer's to throw away.
    ///
    /// Everything else here can be fetched or rebuilt: the Upstream Cache, the Toolchain
    /// Cache, built objects, logs, settings. The Backup Store holds a *game* file that the
    /// installer overwrote, and there is no second copy of it anywhere.
    pub const KEPT_ON_CLEAR: &'static str = "backups";

    /// Empty the App Data Store - and only the store; the game is never touched from here.
    /// The directory itself stays. The next install re-bootstraps from nothing.
    ///
    /// # The Backup Store is kept
    ///
    /// Deleting it does touch the game, in the only way that matters: it makes an overwrite
    /// the installer already performed permanent. A player who clears while LuaJIT is
    /// installed would lose their stock `lua51_Win32.dll` outright, and the next install would
    /// then save *LuaJIT* as "the original" - so clearing the cache quietly cost them a game
    /// file and left an uninstall that restores the wrong thing.
    ///
    /// The saving in keeping it is nothing: one DLL against the gigabytes this is for.
    pub fn clear(&self) -> Result<(), SettingsError> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            // A store that does not exist is already clear.
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(cause) => {
                return Err(SettingsError::Io {
                    action: "list",
                    path: self.root.clone(),
                    cause,
                });
            }
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            // The backups, and the copy of the installer the menu's entry opens.
            if entry.file_name() == Self::KEPT_ON_CLEAR
                || entry.file_name() == crate::menu_entry::KEPT_FOLDER
            {
                continue;
            }
            let removed = if path.is_dir() && !path.is_symlink() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            removed.map_err(|cause| SettingsError::Io {
                action: "clear",
                path,
                cause,
            })?;
        }
        Ok(())
    }

    /// Write what to remember, creating the store if it is not there yet.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        fs::create_dir_all(&self.root).map_err(|cause| SettingsError::Io {
            action: "create",
            path: self.root.clone(),
            cause,
        })?;
        let path = self.settings_file();
        // Keys this build does not know are carried across rather than dropped - see
        // `unknown_lines`. A file that cannot be read is not a failure here: it means there
        // is nothing to carry, and the write that follows is what creates it.
        let carried = fs::read_to_string(&path)
            .map(|existing| unknown_lines(&existing))
            .unwrap_or_default();
        fs::write(&path, settings.to_text() + &carried).map_err(|cause| SettingsError::Io {
            action: "write",
            path,
            cause,
        })
    }
}

/// What the installer remembers between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// The Game Installation the player last used.
    pub game_installation: Option<PathBuf>,
    /// The Documents side that went with it.
    pub documents_folder: Option<PathBuf>,
    /// The last Install Configuration.
    pub configuration: Option<InstallConfiguration>,
    /// The Dev-mode checkout the player last named, kept even while the GitHub source is
    /// the active choice - the configuration stores only the active source, and switching
    /// back to Dev mode must not cost the player their path.
    pub dev_checkout: Option<PathBuf>,
    /// The Launch Picks: the mod IDs a Launch ticks in the game's Mods menu (ticket 25).
    /// `None` until the player has had any, which is different from having unticked them all:
    /// only then does the installer start from what the game itself has ticked.
    pub launch_picks: Option<Vec<String>>,
    /// The player has read the first-run notice - what the installer is and what it changes -
    /// and pressed OK. It is shown until then.
    pub notice_read: bool,
    /// The player has agreed to the build tools' download (Microsoft's files come under
    /// Microsoft's terms). Asked once, before the first install that compiles.
    pub build_tools_agreed: bool,
    /// The player said no to the first-run notice's offer of a place in the app menu
    /// (ADR-0026): the notice stops offering it. The button under More options stays.
    pub menu_offer_declined: bool,
    /// The kinds of mod the player folded away under "Mods to download" (`Custom Civ`, `UI`):
    /// every kind is open until folded.
    pub folded_mod_kinds: Vec<String>,
    /// The remembered Release is the one "Latest release" named when it was saved: the player
    /// follows the newest Release, not that one. The configuration holds the tag itself, so
    /// that the page knows what is installed before the list of Releases arrives; without this
    /// line a newer Release was never offered, the tag reading as a Release picked by name.
    pub follows_newest_release: bool,
    /// Play starts the game's EXE itself, not through Steam (ADR-0043): faster, without
    /// Steam's overlay - its Shift+Tab, F12 screenshots and the game's "Invite friends" - and,
    /// on Windows, without the player's launch options. Off until the player turns it on
    /// (owner, 2026-12-09).
    pub start_directly: bool,
    /// The player's Mod Groups, in the order they made them: named sets of their own mods,
    /// ticked at once.
    pub mod_groups: Vec<ModGroup>,
}

impl Settings {
    fn to_text(&self) -> String {
        let mut text = String::from(HEADER);
        write_path(
            &mut text,
            "game-installation",
            self.game_installation.as_ref(),
        );
        write_path(
            &mut text,
            "documents-folder",
            self.documents_folder.as_ref(),
        );
        write_path(&mut text, "dev-checkout", self.dev_checkout.as_ref());
        if let Some(picks) = &self.launch_picks {
            // Mod IDs are GUIDs: no `|`, no line break.
            write_line(&mut text, "launch-picks", &picks.join("|"));
        }
        // Written only once true: a file from before these lines reads as not yet.
        if self.notice_read {
            write_line(&mut text, "notice-read", on_off(true));
        }
        if self.build_tools_agreed {
            write_line(&mut text, "build-tools-agreed", on_off(true));
        }
        if self.menu_offer_declined {
            write_line(&mut text, "menu-offer-declined", on_off(true));
        }
        if !self.folded_mod_kinds.is_empty() {
            write_line(&mut text, "folded-mod-kinds", &self.folded_mod_kinds.join("|"));
        }
        if self.follows_newest_release {
            write_line(&mut text, "follow-newest-release", on_off(true));
        }
        if self.start_directly {
            write_line(&mut text, "start-directly", on_off(true));
        }
        // A line a group: the one setting that is read more than once.
        for group in &self.mod_groups {
            write_line(&mut text, "mod-group", &mod_groups::group_line(group));
        }

        let Some(configuration) = &self.configuration else {
            return text;
        };
        match &configuration.source {
            // A Local Repo with no path is "not chosen yet", not a choice. Writing it would
            // produce a `local-repo = ` line that reads back as nothing useful; leaving the
            // source out entirely says the same thing and reads back the same way.
            InstallationSource::LocalRepo { path } if path.as_os_str().is_empty() => {}
            // A Release with no name yet - "Latest release" before the list says which - is not
            // chosen either: `release:` reads back as nothing, which dropped the whole
            // configuration. A pack of the player's own mods built before the list arrived was
            // recorded that way, and read as not installed right after it was (found
            // 2026-12-05).
            InstallationSource::UpstreamCache {
                version: Version::Release(tag),
            } if tag.is_empty() => {}
            InstallationSource::LocalRepo { path } => {
                write_line(&mut text, "source", "local-repo");
                write_path(&mut text, "local-repo", Some(path));
            }
            InstallationSource::UpstreamCache { version } => {
                write_line(&mut text, "source", "upstream-cache");
                write_line(&mut text, "version", &version_value(version));
            }
        }
        match &configuration.flavor {
            Flavor::CommunityPatch => write_line(&mut text, "flavor", "community-patch"),
            Flavor::VoxPopuli { eui } => {
                write_line(&mut text, "flavor", "vox-populi");
                write_line(&mut text, "eui", on_off(*eui == Eui::Enabled));
            }
            Flavor::OwnModsOnly => write_line(&mut text, "flavor", "own-mods-only"),
        }
        write_line(
            &mut text,
            "forty-three-civs",
            on_off(configuration.forty_three_civs == FortyThreeCivs::Enabled),
        );
        write_line(
            &mut text,
            "build-configuration",
            configuration.build_configuration.token(),
        );
        write_line(
            &mut text,
            "install-mode",
            configuration.install_mode.token(),
        );
        write_line(
            &mut text,
            "luajit",
            on_off(configuration.luajit == LuaJitEngine::LuaJit),
        );
        write_line(
            &mut text,
            "menu-theme-silent",
            on_off(configuration.menu_theme == MenuTheme::Silent),
        );
        write_line(&mut text, "dll-source", configuration.dll_source.token());
        write_line(&mut text, "patch64", &configuration.patch64.token());
        if !configuration.extra_mods.is_empty() {
            // `|` cannot appear in a folder name the game accepts (Windows forbids it),
            // so it is a safe separator for the one list-valued line.
            write_line(&mut text, "extra-mods", &configuration.extra_mods.join("|"));
        }
        text
    }

    fn parse(text: &str) -> Self {
        let values = Values::parse(text);
        Self {
            game_installation: values.path("game-installation"),
            documents_folder: values.path("documents-folder"),
            configuration: read_configuration(&values),
            dev_checkout: values.path("dev-checkout"),
            launch_picks: values.get("launch-picks").map(|line| {
                line.split('|')
                    .map(|id| id.trim().to_ascii_lowercase())
                    .filter(|id| !id.is_empty())
                    .collect()
            }),
            notice_read: values.get("notice-read") == Some("on"),
            build_tools_agreed: values.get("build-tools-agreed") == Some("on"),
            menu_offer_declined: values.get("menu-offer-declined") == Some("on"),
            follows_newest_release: values.get("follow-newest-release") == Some("on"),
            start_directly: values.get("start-directly") == Some("on"),
            mod_groups: values
                .all("mod-group")
                .filter_map(mod_groups::read_group_line)
                .collect(),
            folded_mod_kinds: values
                .get("folded-mod-kinds")
                .map(|line| {
                    line.split('|')
                        .map(str::trim)
                        .filter(|kind| !kind.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// An Install Configuration in the settings file's own lines, for the record of what was
/// deployed (`deployed.rs`).
pub(crate) fn configuration_text(configuration: &InstallConfiguration) -> String {
    Settings {
        configuration: Some(configuration.clone()),
        ..Settings::default()
    }
    .to_text()
}

/// The Install Configuration such lines hold.
pub(crate) fn configuration_from_text(text: &str) -> Option<InstallConfiguration> {
    Settings::parse(text).configuration
}

/// Everything the installer knows at launch: what it remembered, reconciled with what it can
/// find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Startup {
    /// What to put in the game folder field, if anything.
    pub game_installation: Option<PathBuf>,
    /// What to put in the Documents folder field, if anything.
    pub documents_folder: Option<PathBuf>,
    /// The Install Configuration to start from, if one was remembered.
    pub configuration: Option<InstallConfiguration>,
    /// What to tell the player, when the folders could not be settled. Already plain language.
    pub note: Option<String>,
    /// Lines for the log file.
    pub log: Vec<String>,
    /// The remembered Dev-mode checkout, whatever the active source is.
    pub dev_checkout: Option<PathBuf>,
    /// The remembered Launch Picks - see [`Settings::launch_picks`].
    pub launch_picks: Option<Vec<String>>,
    /// See [`Settings::notice_read`].
    pub notice_read: bool,
    /// See [`Settings::build_tools_agreed`].
    pub build_tools_agreed: bool,
    /// See [`Settings::menu_offer_declined`].
    pub menu_offer_declined: bool,
    /// See [`Settings::folded_mod_kinds`].
    pub folded_mod_kinds: Vec<String>,
    /// See [`Settings::follows_newest_release`].
    pub follows_newest_release: bool,
    /// See [`Settings::start_directly`].
    pub start_directly: bool,
    /// See [`Settings::mod_groups`].
    pub mod_groups: Vec<ModGroup>,
}

impl Startup {
    /// The sentence to show when the game folders could not be settled.
    ///
    /// Two explanations can apply at once, and the more specific one wins. `note` is about this
    /// machine - that the game found is the native Aspyr port, or that nothing was found at
    /// all - while `rejected` is about one field being wrong. "This is the Linux port and Vox
    /// Populi cannot use it" tells a player far more than "choose your Documents folder".
    pub fn explanation(&self, rejected: &FolderRejected) -> String {
        self.note.clone().unwrap_or_else(|| rejected.user_message())
    }
}

/// Work out what the installer knows at launch.
///
/// What was remembered wins, as long as both folders are still the real thing: a player who
/// picked their folders by hand does not want them quietly replaced by a guess. Otherwise
/// detection has the last word, and when that finds nothing usable its explanation becomes
/// the note the shell shows.
pub fn start_up(store: &AppDataStore, locations: &SearchLocations) -> Startup {
    let mut log = Vec::new();

    let settings = match store.load() {
        Ok(settings) => settings,
        Err(err) => {
            log.push(err.log_detail());
            Settings::default()
        }
    };

    let dev_checkout = settings.dev_checkout.clone();
    let launch_picks = settings.launch_picks.clone();
    let (notice_read, build_tools_agreed) = (settings.notice_read, settings.build_tools_agreed);
    let menu_offer_declined = settings.menu_offer_declined;
    let folded_mod_kinds = settings.folded_mod_kinds.clone();
    let follows_newest_release = settings.follows_newest_release;
    let start_directly = settings.start_directly;
    let mod_groups = settings.mod_groups.clone();
    let mut remembered_problem = None;
    if let (Some(game), Some(documents)) = (&settings.game_installation, &settings.documents_folder)
    {
        match detect::resolve_game_folders(game, documents) {
            Ok(_) => {
                log.push(format!(
                    "startup: using the remembered folders {} and {}",
                    game.display(),
                    documents.display()
                ));
                return Startup {
                    game_installation: Some(game.clone()),
                    documents_folder: Some(documents.clone()),
                    configuration: settings.configuration,
                    note: None,
                    log,
                    dev_checkout: dev_checkout.clone(),
                    launch_picks: launch_picks.clone(),
                    notice_read,
                    build_tools_agreed,
                    menu_offer_declined,
                    folded_mod_kinds: folded_mod_kinds.clone(),
                    follows_newest_release,
                    start_directly,
                    mod_groups: mod_groups.clone(),
                };
            }
            Err(rejected) => {
                log.push(format!("startup: {}", rejected.log_detail()));
                remembered_problem = Some(rejected);
            }
        }
    }

    let detection = detect::detect_game(locations);
    log.push(detection.log_detail());

    match detection {
        Detection::Found(game) => Startup {
            game_installation: Some(game.game_installation.root().to_path_buf()),
            documents_folder: Some(game.documents.root().to_path_buf()),
            configuration: settings.configuration,
            note: None,
            log,
            dev_checkout: dev_checkout.clone(),
            launch_picks: launch_picks.clone(),
            notice_read,
            build_tools_agreed,
            menu_offer_declined,
            folded_mod_kinds: folded_mod_kinds.clone(),
            follows_newest_release,
            start_directly,
            mod_groups: mod_groups.clone(),
        },
        Detection::DocumentsNotFound {
            ref game_installation,
            ..
        } => Startup {
            game_installation: Some(game_installation.root().to_path_buf()),
            documents_folder: settings.documents_folder,
            configuration: settings.configuration,
            note: detection.user_message(),
            log,
            dev_checkout: dev_checkout.clone(),
            launch_picks: launch_picks.clone(),
            notice_read,
            build_tools_agreed,
            menu_offer_declined,
            folded_mod_kinds: folded_mod_kinds.clone(),
            follows_newest_release,
            start_directly,
            mod_groups: mod_groups.clone(),
        },
        Detection::Refused(_) | Detection::NotFound { .. } => Startup {
            // Whatever was remembered is shown even though it did not check out, so that a
            // player who moved one folder can correct it instead of retyping both.
            game_installation: settings.game_installation,
            documents_folder: settings.documents_folder,
            configuration: settings.configuration,
            // A remembered folder that stopped working is the more useful thing to explain:
            // it is about this player's machine, not about a search that came up empty.
            note: remembered_problem
                .map(|rejected| rejected.user_message())
                .or_else(|| detection.user_message()),
            log,
            dev_checkout: dev_checkout.clone(),
            launch_picks: launch_picks.clone(),
            notice_read,
            build_tools_agreed,
            menu_offer_declined,
            folded_mod_kinds: folded_mod_kinds.clone(),
            follows_newest_release,
            start_directly,
            mod_groups: mod_groups.clone(),
        },
    }
}

fn version_value(version: &Version) -> String {
    match version {
        Version::Release(tag) => format!("release:{tag}"),
        Version::LatestDevelopmentVersion => "latest-development".to_owned(),
        Version::ArbitraryRef(reference) => format!("ref:{reference}"),
        Version::UnofficialBuild { label, commit } => format!("unofficial:{commit}:{label}"),
    }
}

fn read_version(value: &str) -> Option<Version> {
    if value == "latest-development" {
        return Some(Version::LatestDevelopmentVersion);
    }
    match value.split_once(':') {
        Some(("release", tag)) if !tag.is_empty() => Some(Version::Release(tag.to_owned())),
        Some(("ref", reference)) if !reference.is_empty() => {
            Some(Version::ArbitraryRef(reference.to_owned()))
        }
        // `unofficial:<commit>:<label>` - the commit first because a hash never contains a
        // colon, so the label may (even though today's labels never do).
        Some(("unofficial", rest)) => match rest.split_once(':') {
            Some((commit, label)) if !commit.is_empty() && !label.is_empty() => {
                Some(Version::UnofficialBuild {
                    label: label.to_owned(),
                    commit: commit.to_owned(),
                })
            }
            _ => None,
        },
        _ => None,
    }
}

/// An Install Configuration is remembered whole or not at all: half of one restored from a
/// file written by a different version would be a configuration the player never chose.
///
/// The Installation Source is the exception, and deliberately. A player who has not yet said
/// where the sources come from has still said which Flavor they want, and dropping the whole
/// configuration for the sake of the one part they have not filled in would mean their Flavor
/// silently never persisted. An unset source reads back as a Local Repo with no path - which
/// is exactly what it is, and which the Core already refuses with a sentence saying so.
fn read_configuration(values: &Values) -> Option<InstallConfiguration> {
    let source = match values.get("source") {
        Some("local-repo") => InstallationSource::LocalRepo {
            path: values.path("local-repo").unwrap_or_default(),
        },
        Some("upstream-cache") => InstallationSource::UpstreamCache {
            version: read_version(values.get("version")?)?,
        },
        None => InstallationSource::LocalRepo {
            path: PathBuf::new(),
        },
        Some(_) => return None,
    };
    let flavor = match values.get("flavor")? {
        "community-patch" => Flavor::CommunityPatch,
        "vox-populi" => Flavor::VoxPopuli {
            eui: if values.get("eui") == Some("on") {
                Eui::Enabled
            } else {
                Eui::Disabled
            },
        },
        "own-mods-only" => Flavor::OwnModsOnly,
        _ => return None,
    };
    let forty_three_civs = if values.get("forty-three-civs") == Some("on") {
        FortyThreeCivs::Enabled
    } else {
        FortyThreeCivs::Disabled
    };
    // Anything but an explicit "debug" - including a file from before the line existed -
    // reads as Release, the configuration every player gets.
    let build_configuration = if values.get("build-configuration") == Some("debug") {
        BuildConfiguration::Debug
    } else {
        BuildConfiguration::Release
    };
    // Anything but an explicit "modpack" - including a file from before the line existed -
    // reads as the classic Mods install.
    let install_mode = if values.get("install-mode") == Some("modpack") {
        InstallMode::Modpack
    } else {
        InstallMode::Mods
    };
    // Anything but an explicit "on" - and in particular a file written before the line
    // existed - reads as the stock engine. Replacing a file belonging to the game must never
    // be something a player is opted into by an upgrade.
    let luajit = if values.get("luajit") == Some("on") {
        LuaJitEngine::LuaJit
    } else {
        LuaJitEngine::Stock
    };
    // Absent means Stock, so a settings file written before this choice existed reads as
    // "leave the game's theme alone" rather than as a silence nobody asked for.
    let menu_theme = if values.get("menu-theme-silent") == Some("on") {
        MenuTheme::Silent
    } else {
        MenuTheme::Stock
    };
    // `opening-movie-vp`, in a file from an installer that offered the Vox Populi intro, is
    // read past: the intro is gone (ADR-0032), and the next install puts the game's movie back.
    // Anything but an explicit "always-compile" - including a file written before the line
    // existed - reads as the default. That is the right way round: an older file records an
    // installer that always compiled, and reading it as "compile always" would keep a
    // multi-gigabyte download alive for someone the change was meant to spare.
    let dll_source = if values.get("dll-source") == Some(DllSource::AlwaysCompile.token()) {
        DllSource::AlwaysCompile
    } else {
        DllSource::ShippedWhenCurrent
    };
    // Absent means 32-bit: a settings file from before the choice existed is a player who has
    // not made it, and the patch goes in only where it was chosen (ADR-0022). What
    // is *installed* is not read from here - a Deployment's record says that, and a record
    // without the line was a 32-bit install (`deployed.rs`).
    let patch64 = values
        .get("patch64")
        .map(crate::Patch64Choice::from_token)
        .unwrap_or_default();
    let extra_mods = values
        .get("extra-mods")
        .map(|line| {
            line.split('|')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Some(InstallConfiguration {
        source,
        flavor,
        forty_three_civs,
        build_configuration,
        install_mode,
        extra_mods,
        luajit,
        menu_theme,
        dll_source,
        patch64,
    })
}

/// Recursive size of one directory; anything unreadable counts as zero. Symlinks are sized
/// as themselves, not followed - a link into the store must not double-count, and a link out
/// of it must not count someone else's data.
fn directory_size(directory: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(directory) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            total += directory_size(&path);
        } else {
            total += metadata.len();
        }
    }
    total
}

fn on_off(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

fn write_line(text: &mut String, key: &str, value: &str) {
    text.push_str(key);
    text.push_str(" = ");
    text.push_str(value);
    text.push('\n');
}

/// A path is written only if it is text. A path that is not valid UTF-8 is simply not
/// remembered - the file stays readable, and the worst that happens is one folder to pick
/// again. Nor is one containing a line break, which would be read back as two settings.
fn write_path(text: &mut String, key: &str, path: Option<&PathBuf>) {
    let Some(value) = path.and_then(|path| path.to_str()) else {
        return;
    };
    if value.contains(['\n', '\r']) || value.trim() != value {
        return;
    }
    write_line(text, key, value);
}

/// Every key this build writes.
///
/// The list is what lets [`unknown_lines`] tell a key this build simply did not write on this
/// run - a `version` line with no configuration - from a key it has never heard of. The first
/// must not be resurrected; the second must not be lost.
const KNOWN_KEYS: &[&str] = &[
    "game-installation",
    "documents-folder",
    "dev-checkout",
    "source",
    "local-repo",
    "version",
    "flavor",
    "eui",
    "forty-three-civs",
    "build-configuration",
    "install-mode",
    "luajit",
    "menu-theme-silent",
    "opening-movie-vp",
    "dll-source",
    "patch64",
    "extra-mods",
    "launch-picks",
    "notice-read",
    "build-tools-agreed",
    "menu-offer-declined",
    "folded-mod-kinds",
    "follow-newest-release",
    "start-directly",
    "mod-group",
];

/// The lines of an existing settings file whose keys this build never writes, ready to be
/// appended to a freshly written one.
///
/// Settings are rewritten whole from the fields this build knows, so without this an older
/// installer, run once, silently drops every choice only a newer one understands. That is not
/// hypothetical: it is what happens the first time someone keeps two versions on one machine,
/// and the loss is invisible until they go looking for the setting again.
fn unknown_lines(existing: &str) -> String {
    let pairs = Values::parse(existing).pairs;
    let mut carried = String::new();
    for (index, (key, value)) in pairs.iter().enumerate() {
        if KNOWN_KEYS.contains(&key.as_str()) {
            continue;
        }
        // The last value wins, exactly as `Values::get` reads it back.
        if pairs[index + 1..].iter().any(|(later, _)| later == key) {
            continue;
        }
        if carried.is_empty() {
            carried.push_str(
                "\n# Written by a different version of the installer. This build does not\n\
                 # understand these lines and keeps them so that version still finds them.\n",
            );
        }
        write_line(&mut carried, key, value);
    }
    carried
}

/// The `key = value` lines of a settings file, in the order they were read. Anything else in
/// the file - comments, blank lines, keys from another version - is dropped here.
struct Values {
    pairs: Vec<(String, String)>,
}

impl Values {
    fn parse(text: &str) -> Self {
        let mut pairs = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            pairs.push((key.trim().to_owned(), value.trim().to_owned()));
        }
        Self { pairs }
    }

    /// Every value given for `key`, in the file's order.
    fn all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> {
        self.pairs
            .iter()
            .filter(move |(candidate, _)| candidate == key)
            .map(|(_, value)| value.as_str())
    }

    /// The last value given for `key`, so a file that somehow names one twice reads the way it
    /// would have been written.
    fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .rev()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, value)| value.as_str())
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        self.get(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }
}
