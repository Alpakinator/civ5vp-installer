//! Opening a folder in the machine's own file manager.
//!
//! The installer knows where three folders are - the game, the Documents folder, a
//! developer's checkout - and a player who wants to look inside one has to find it again by
//! hand. On Linux that is a genuine chore: the Documents folder sits nine levels inside a
//! Proton prefix, under a path nobody types twice.
//!
//! This is a one-way door: the file manager is handed a folder and the installer hears
//! nothing back. Nothing about a Deployment depends on it, so a failure is logged and
//! forgotten rather than shown - a player who clicked and saw no window will click again,
//! and a dialog explaining `xdg-open` would help nobody.

use std::path::Path;
use std::process::{Command, Stdio};

/// Open `folder` in the file manager, if it is there.
///
/// Returns whether the command could be started at all - not whether a window appeared,
/// which nothing here can know.
#[expect(
    clippy::disallowed_methods,
    reason = "rule 5's second exception: the desktop's own opener, off the install path"
)]
pub fn folder(folder: &Path) -> bool {
    if !folder.is_dir() {
        crate::log_detail(&format!("not opening {}: no such folder", folder.display()));
        return false;
    }
    let (program, args) = opener();
    // Detached, with the streams closed: the file manager outlives the click, and on Linux
    // `xdg-open` chats to stderr about desktop environments it did not find. Inheriting the
    // installer's streams would put that in the terminal a player never opened.
    match Command::new(program)
        .args(args)
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => {
            crate::log_detail(&format!("opened {} in the file manager", folder.display()));
            true
        }
        Err(error) => {
            crate::log_detail(&format!(
                "could not open {} with {program}: {error}",
                folder.display()
            ));
            false
        }
    }
}

/// Show the file `path` in the file manager: selected in its folder on Windows, its folder
/// opened elsewhere, where no file manager can be asked the same way.
pub fn file(path: &Path) -> bool {
    #[cfg(windows)]
    {
        select(path)
    }
    #[cfg(not(windows))]
    {
        path.parent().is_some_and(folder)
    }
}

/// Show `path` selected in its folder in Windows' Explorer: where a player deletes a mod, to
/// the Recycle Bin, as Explorer's own Delete does (ADR-0031). Whether it could be started.
#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "rule 5's second exception: the desktop's own file manager, off the install path"
)]
pub fn select(path: &Path) -> bool {
    use std::os::windows::process::CommandExt as _;
    if !path.exists() {
        crate::log_detail(&format!("not showing {}: not there", path.display()));
        return false;
    }
    // Explorer reads `/select,"<path>"` as one argument of its own syntax, which the usual
    // quoting of a whole argument would break; a Windows path holds no `"`.
    match Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => {
            crate::log_detail(&format!("showed {} in Explorer", path.display()));
            true
        }
        Err(error) => {
            crate::log_detail(&format!("could not show {} in Explorer: {error}", path.display()));
            false
        }
    }
}

/// Civilization V's Steam app ID.
pub(crate) const CIVILIZATION_V_APP_ID: u32 = 8930;

/// The link that has Steam start the DirectX 11 version (ADR-0043, amended 2026-12-29).
/// `Option2` is the type Steam's own entry for `CivilizationV_DX11.exe` carries. A start that
/// names it never reaches Steam's DirectX choice, asked or remembered; `steam://rungameid/`
/// does, and a player who once picked DirectX 9 there would get it at every Play.
fn steam_dx11_url() -> String {
    format!("steam://launch/{CIVILIZATION_V_APP_ID}/Option2")
}

/// Start Civilization V: by the Core's plan when there is one (ADR-0043), else through Steam.
/// Returns whether a start could be made.
pub fn start_game(direct: Option<&civ5vp_core::DirectLaunch>) -> bool {
    if let Some(plan) = direct {
        if start_directly(plan) {
            return true;
        }
        crate::log_detail("launch: asking Steam instead");
    }
    ask_steam_to_start_the_game()
}

/// Start the game's process as the plan says, detached from the installer: it outlives it.
#[expect(
    clippy::disallowed_methods,
    reason = "rule 5's third exception: the game itself, at the player's Play (ADR-0043)"
)]
fn start_directly(plan: &civ5vp_core::DirectLaunch) -> bool {
    match Command::new(&plan.program)
        .args(&plan.arguments)
        .envs(plan.environment.iter().map(|(name, value)| (name, value)))
        .current_dir(&plan.directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            let pid = child.id();
            // Waited for off the UI thread, so that it ends as a process and not as a zombie
            // under the installer.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            crate::log_detail(&format!(
                "launch: started the game directly (pid {pid}): {} {}",
                plan.program.display(),
                plan.arguments
                    .iter()
                    .map(|argument| argument.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
            true
        }
        Err(error) => {
            crate::log_detail(&format!(
                "launch: could not start {}: {error}",
                plan.program.display()
            ));
            false
        }
    }
}

/// Ask Steam to start Civilization V, through the desktop's handler for `steam://` links -
/// the way a desktop shortcut to the game does, in DirectX 11. Returns whether the command
/// could be started; whether Steam took it is not something anything here can know.
#[expect(
    clippy::disallowed_methods,
    reason = "rule 5's second exception: the desktop's own opener, off the install path"
)]
fn ask_steam_to_start_the_game() -> bool {
    let url = steam_dx11_url();
    let (program, args) = opener();
    match Command::new(program)
        .args(args)
        .arg(&url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => {
            crate::log_detail(&format!("launch: asked Steam to start the game ({url})"));
            true
        }
        Err(error) => {
            crate::log_detail(&format!(
                "launch: could not open {url} with {program}: {error}"
            ));
            false
        }
    }
}

/// Ask Steam to close, through the desktop's handler for `steam://` links, so the game's launch
/// options can be written (ADR-0024). Steam closes as its own Exit menu would close it.
#[expect(
    clippy::disallowed_methods,
    reason = "rule 5's second exception: the desktop's own opener, off the install path"
)]
pub fn close_steam() -> bool {
    let url = "steam://exit";
    let (program, args) = opener();
    match Command::new(program)
        .args(args)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => {
            crate::log_detail(&format!("proton setup: asked Steam to close ({url})"));
            true
        }
        Err(error) => {
            crate::log_detail(&format!(
                "proton setup: could not open {url} with {program}: {error}"
            ));
            false
        }
    }
}

/// The command this platform opens a folder with.
///
/// Windows' `explorer` returns a non-zero exit code even when it succeeds, which is one more
/// reason nothing here waits for it. On Linux `xdg-open` is the freedesktop entry point every
/// desktop environment implements; the installer already requires a desktop session, since it
/// draws a window.
const fn opener() -> (&'static str, &'static [&'static str]) {
    if cfg!(windows) {
        ("explorer", &[])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A folder that is not there is refused before anything is spawned. This is the case a
    /// half-typed path puts the button in, and it must not launch a file manager on a
    /// directory the player has not finished naming.
    #[test]
    fn a_missing_folder_is_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!folder(&dir.path().join("not-there")));
    }

    /// A file is not a folder. `xdg-open` would happily open it in whatever application
    /// claims the extension, which is not what a button labelled with a folder promises.
    #[test]
    fn a_file_is_not_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("CvGameCore_Expansion2.dll");
        std::fs::write(&file, "not a folder").unwrap();
        assert!(!folder(&file));
    }

    /// Steam is asked for the DirectX 11 entry by its type, never for the game in general:
    /// that would follow a DirectX 9 choice Steam remembers.
    #[test]
    fn steam_is_asked_for_the_directx_11_version() {
        assert_eq!(steam_dx11_url(), "steam://launch/8930/Option2");
    }

    /// The platform gets the opener its desktop actually provides.
    #[test]
    fn each_platform_has_an_opener() {
        let (program, _) = opener();
        assert!(!program.is_empty());
        if cfg!(windows) {
            assert_eq!(program, "explorer");
        } else if !cfg!(target_os = "macos") {
            assert_eq!(program, "xdg-open");
        }
    }
}
