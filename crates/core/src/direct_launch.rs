//! Play starts the game itself instead of asking Steam to (ADR-0043).
//!
//! Through `steam://rungameid/8930` Steam spends seconds before the game exists: on Linux it
//! boots a whole Proton only to run the game's install scripts again (DirectX and the VC++
//! runtime, found installed every time), then checks shaders, the cloud and stats, and shows
//! its DirectX 9 or 11 choice. Measured 2026-12-09: the game's process 6 s after the click,
//! on every launch since at least 2026-12-06. Started directly it exists at once.
//!
//! The game still needs the Steam client running and signed in: `SteamAPI_Init` checks the
//! ownership, and registers the game with Steam, which then shows it in-game and counts its
//! playtime as for its own launch. `steam_appid.txt` beside the EXE keeps the EXE from asking
//! Steam to start it again (`SteamAPI_RestartAppIfNecessary`), which would undo all this.
//!
//! On Linux the plan is Steam's own command for the game, word for word: the player's launch
//! options through `sh -c` with `%command%` standing for Steam's launch wrapper, its reaper
//! (whose `SteamLaunch AppId=8930` is how this installer recognises the running game), the
//! Steam Linux Runtime and Proton - the Proton that last ran the game, read from the prefix's
//! `config_info`, and only while it is still the one picked in Steam. Anything not as expected
//! falls back on `steam://`, which always works.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::detect::{self, SearchLocations, platform};
use crate::proton::{self, SteamTool};
use crate::{GameFolders, proton_setup};

/// The EXE a direct launch starts: DirectX 11, the one the 64-bit patch needs and Vox Populi
/// recommends. Steam's launch choice no longer comes up.
pub const DIRECT_LAUNCH_EXE: &str = "CivilizationV_DX11.exe";

/// The file beside the EXE that tells Steamworks which game it is.
pub const STEAM_APP_ID_FILE: &str = "steam_appid.txt";

/// A process to start, ready for the shell to spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectLaunch {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// Added to the installer's own environment.
    pub environment: Vec<(OsString, OsString)>,
    pub directory: PathBuf,
}

/// How Play starts the game in `folders`: directly, or - the error says why not - through
/// Steam. `steam_running` is whether the Steam client runs now: without it the game cannot
/// start directly, and `steam://` starts Steam first.
pub fn direct_launch(
    folders: &GameFolders,
    locations: &SearchLocations,
    steam_running: bool,
) -> Result<DirectLaunch, String> {
    if !steam_running {
        return Err("Steam is not running; it starts with the game through steam://".to_owned());
    }
    let exe = folders.game_root.join(DIRECT_LAUNCH_EXE);
    if !exe.is_file() {
        return Err(format!("no {}", exe.display()));
    }
    if platform::runs_windows_programs() {
        return Ok(DirectLaunch {
            program: exe,
            arguments: Vec::new(),
            environment: app_id_environment(),
            directory: folders.game_root.clone(),
        });
    }
    proton_launch(folders, locations, &exe)
}

/// Writes `steam_appid.txt` beside the EXE unless it already names the game. Whether it wrote.
pub fn ensure_steam_app_id(folders: &GameFolders) -> Result<bool, String> {
    let path = folders.game_root.join(STEAM_APP_ID_FILE);
    if std::fs::read_to_string(&path).is_ok_and(|text| text.trim() == detect::STEAM_APP_ID) {
        return Ok(false);
    }
    std::fs::write(&path, format!("{}\n", detect::STEAM_APP_ID))
        .map(|()| true)
        .map_err(|error| format!("write {}: {error}", path.display()))
}

fn app_id_environment() -> Vec<(OsString, OsString)> {
    ["SteamAppId", "SteamGameId"]
        .into_iter()
        .map(|name| (OsString::from(name), OsString::from(detect::STEAM_APP_ID)))
        .collect()
}

fn proton_launch(
    folders: &GameFolders,
    locations: &SearchLocations,
    exe: &Path,
) -> Result<DirectLaunch, String> {
    let setup = proton_setup(folders, locations)
        .map_err(|error| format!("no Proton setup to read: {error:?}"))?;
    let prefix_home = proton::steams_prefix_home(&folders.mods)
        .ok_or_else(|| "the game is not in Steam's Proton prefix".to_owned())?;
    let config_info = std::fs::read_to_string(prefix_home.join("config_info"))
        .map_err(|error| format!("no config_info beside the prefix: {error}"))?;
    let proton_dir = proton_folder(&config_info)
        .ok_or_else(|| "config_info names no Proton folder".to_owned())?;
    let SteamTool::Named(tool) = &setup.steam_tool else {
        return Err(format!("Steam's compatibility tool for the game: {:?}", setup.steam_tool));
    };
    let folder_name = proton_dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !tool_is_folder(tool, &folder_name) {
        return Err(format!(
            "Steam now runs the game with {tool}, and {folder_name} ran it last: Steam starts \
             it this once"
        ));
    }

    let manifest = std::fs::read_to_string(proton_dir.join("toolmanifest.vdf"))
        .map_err(|error| format!("no toolmanifest.vdf in {}: {error}", proton_dir.display()))?;
    if detect::vdf_value(&manifest, "commandline").as_deref() != Some("/proton %verb%") {
        return Err(format!("{} is not started as Proton is", proton_dir.display()));
    }
    let runtime_app = detect::vdf_value(&manifest, "require_tool_appid")
        .ok_or_else(|| format!("{} names no runtime", proton_dir.display()))?;
    let steam = detect::steam_client_for(&folders.game_root, &locations.steam_roots)
        .ok_or_else(|| "no Steam client".to_owned())?;
    let runtime_dir = installed_app(&steam, locations, &runtime_app)
        .ok_or_else(|| format!("the Steam Linux Runtime (app {runtime_app}) is not installed"))?;
    let entry_point = runtime_dir.join("_v2-entry-point");
    if !entry_point.is_file() {
        return Err(format!("no {}", entry_point.display()));
    }
    let (wrapper, reaper) = steams_launchers(&steam)
        .ok_or_else(|| format!("no reaper in {}", steam.display()))?;

    let mut command: Vec<OsString> = Vec::new();
    if let Some(wrapper) = wrapper {
        command.push(wrapper.into());
        command.push("--".into());
    }
    command.extend([
        reaper.into_os_string(),
        "SteamLaunch".into(),
        format!("AppId={}", detect::STEAM_APP_ID).into(),
        "--".into(),
        entry_point.into_os_string(),
        "--verb=waitforexitandrun".into(),
        "--".into(),
        proton_dir.join("proton").into_os_string(),
        "waitforexitandrun".into(),
        exe.as_os_str().to_owned(),
    ]);
    let line = launch_line(&setup.launch_options, &shell_words(&command));

    let game_library = folders
        .game_root
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "the game is not in a Steam library".to_owned())?
        .to_path_buf();
    let runtime_library = runtime_dir
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| game_library.clone(), Path::to_path_buf);
    let mut libraries = vec![game_library.clone()];
    if runtime_library != game_library {
        libraries.push(runtime_library);
    }
    let mut tools = vec![proton_dir, runtime_dir];
    tools.dedup();

    let mut environment = app_id_environment();
    environment.extend(
        [
            ("STEAM_COMPAT_APP_ID", OsString::from(detect::STEAM_APP_ID)),
            ("STEAM_COMPAT_DATA_PATH", prefix_home.into_os_string()),
            ("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam.into_os_string()),
            ("STEAM_COMPAT_INSTALL_PATH", folders.game_root.clone().into_os_string()),
            ("STEAM_COMPAT_LIBRARY_PATHS", joined(&libraries)),
            ("STEAM_COMPAT_TOOL_PATHS", joined(&tools)),
            (
                "STEAM_COMPAT_SHADER_PATH",
                game_library
                    .join("shadercache")
                    .join(detect::STEAM_APP_ID)
                    .into_os_string(),
            ),
        ]
        .into_iter()
        .map(|(name, value)| (OsString::from(name), value)),
    );
    Ok(DirectLaunch {
        program: PathBuf::from("/bin/sh"),
        arguments: vec!["-c".into(), line],
        environment,
        directory: folders.game_root.clone(),
    })
}

/// The Proton folder `config_info` names: Proton writes its fonts folder there,
/// `<Proton>/files/share/fonts/`.
fn proton_folder(config_info: &str) -> Option<PathBuf> {
    config_info.lines().find_map(|line| {
        let folder = line.trim().trim_end_matches('/').strip_suffix("/files/share/fonts")?;
        let folder = PathBuf::from(folder);
        folder.join("proton").is_file().then_some(folder)
    })
}

/// Whether Steam's tool name is the Proton in `folder`: Valve's by their names in Steam
/// (`proton_experimental` is "Proton - Experimental", `proton_11` "Proton 11.0", `proton_63`
/// "Proton 6.3"), any other tool by its folder's name, as `compatibilitytools.d` holds them.
fn tool_is_folder(tool: &str, folder: &str) -> bool {
    let lower = tool.to_ascii_lowercase();
    match lower.as_str() {
        "proton_experimental" => folder == "Proton - Experimental",
        "proton_hotfix" => folder == "Proton Hotfix",
        _ => match lower.strip_prefix("proton_") {
            Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                let version = if digits.len() >= 2 && digits.as_bytes()[0] >= b'3' {
                    format!("{}.{}", &digits[..1], &digits[1..])
                } else {
                    format!("{digits}.")
                };
                folder
                    .strip_prefix("Proton ")
                    .is_some_and(|number| number.starts_with(&version))
            }
            _ => tool == folder,
        },
    }
}

/// The folder of an installed Steam app, from its `appmanifest_<id>.acf` in any library.
fn installed_app(steam: &Path, locations: &SearchLocations, app: &str) -> Option<PathBuf> {
    let mut roots = vec![steam.to_path_buf()];
    roots.extend(locations.steam_roots.iter().cloned());
    detect::steam_libraries(&roots).into_iter().find_map(|library| {
        let steamapps = library.join("steamapps");
        let manifest = std::fs::read_to_string(steamapps.join(format!("appmanifest_{app}.acf")))
            .ok()?;
        let folder = steamapps
            .join("common")
            .join(detect::vdf_value(&manifest, "installdir")?);
        folder.is_dir().then_some(folder)
    })
}

/// Steam's launch wrapper (newer clients only) and its reaper.
fn steams_launchers(steam: &Path) -> Option<(Option<PathBuf>, PathBuf)> {
    ["steamrt64", "ubuntu12_32"].into_iter().find_map(|folder| {
        let reaper = steam.join(folder).join("reaper");
        let wrapper = steam.join(folder).join("steam-launch-wrapper");
        reaper
            .is_file()
            .then(|| (wrapper.is_file().then_some(wrapper), reaper))
    })
}

/// The launch options as Steam runs them: `%command%` replaced by the game's command, or the
/// options after it as the game's arguments when they hold no `%command%`.
fn launch_line(options: &str, command: &str) -> OsString {
    let options = options.trim();
    if options.contains("%command%") {
        options.replace("%command%", command).into()
    } else if options.is_empty() {
        command.into()
    } else {
        format!("{command} {options}").into()
    }
}

/// Each word in single quotes, for `sh`.
fn shell_words(words: &[OsString]) -> String {
    words
        .iter()
        .map(|word| format!("'{}'", word.to_string_lossy().replace('\'', "'\\''")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn joined(paths: &[PathBuf]) -> OsString {
    let mut out = OsString::new();
    for (index, path) in paths.iter().enumerate() {
        if index > 0 {
            out.push(":");
        }
        out.push(path);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steams_tool_names_match_their_folders() {
        assert!(tool_is_folder("proton_11", "Proton 11.0"));
        assert!(tool_is_folder("proton_9", "Proton 9.0 (Beta)"));
        assert!(tool_is_folder("proton_63", "Proton 6.3"));
        assert!(tool_is_folder("proton_experimental", "Proton - Experimental"));
        assert!(tool_is_folder("GE-Proton10-25", "GE-Proton10-25"));
        assert!(!tool_is_folder("proton_1", "Proton 11.0"));
        assert!(!tool_is_folder("proton_10", "Proton 11.0"));
        assert!(!tool_is_folder("proton_experimental", "Proton 11.0"));
    }

    #[test]
    fn the_launch_line_is_steams() {
        let command = shell_words(&["/a b/proton".into(), "it's".into()]);
        assert_eq!(command, "'/a b/proton' 'it'\\''s'");
        assert_eq!(
            launch_line("X=1 gamemoderun %command% -dx11", "'cmd'"),
            OsString::from("X=1 gamemoderun 'cmd' -dx11")
        );
        assert_eq!(launch_line("-novideo", "'cmd'"), OsString::from("'cmd' -novideo"));
        assert_eq!(launch_line("  ", "'cmd'"), OsString::from("'cmd'"));
    }
}
