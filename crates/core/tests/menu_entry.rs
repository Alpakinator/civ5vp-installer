//! The Menu Entry (ADR-0026): the installer kept in its own folder and put in the player's
//! app menu, taken out again, and kept the newest one the player has run.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{
    AppDataStore, MenuEntryState, MenuPlaces, add_menu_entry, refresh_menu_entry,
    remove_menu_entry,
};

/// A home with a downloaded installer in it, an App Data Store and an applications folder.
struct Home {
    temp: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join("Downloads")).unwrap();
        fs::write(temp.path().join("Downloads/civ5vp-installer"), "the installer, 1.0.0").unwrap();
        Self { temp }
    }

    fn downloaded(&self) -> PathBuf {
        self.temp.path().join("Downloads/civ5vp-installer")
    }

    fn store(&self) -> AppDataStore {
        AppDataStore::at(self.temp.path().join("store"))
    }

    fn places(&self) -> MenuPlaces {
        MenuPlaces::desktop(
            self.store().root().join("app"),
            &self.temp.path().join("share/applications"),
        )
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// Adding keeps a copy of the installer in its own folder and writes an entry that opens
/// that copy, with its icon: the downloaded file is no longer needed.
///
/// The entry here is the Linux one, a `.desktop` file, read for what it says of a Linux path:
/// on Windows the entry is a shortcut, and a Windows path in a `.desktop` file is nobody's.
#[cfg(unix)]
#[test]
fn adding_keeps_a_copy_and_writes_an_entry_that_opens_it() {
    let home = Home::new();
    let places = home.places();
    assert_eq!(places.state(), MenuEntryState::Absent);

    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();

    assert_eq!(places.state(), MenuEntryState::Present);
    let kept = places.kept_copy();
    assert_eq!(read(&kept), "the installer, 1.0.0");
    let entry = read(&places.entry);
    assert!(entry.contains(&format!("Exec=\"{}\"\n", kept.display())));
    let icon = places.kept_folder.join("civ5vp-installer.png");
    assert!(entry.contains(&format!("Icon={}\n", icon.display())));
    assert!(fs::read(&icon).unwrap().starts_with(b"\x89PNG"));
    assert!(entry.contains("StartupWMClass=civ5vp-installer\n"));
    assert_eq!(places.entry.file_name().unwrap(), "civ5vp-installer.desktop");

    // The downloaded file can go: the entry does not need it.
    fs::remove_file(home.downloaded()).unwrap();
    assert_eq!(places.state(), MenuEntryState::Present);
    assert!(kept.is_file());
}

/// On Unix the kept copy can be run, as the downloaded one could.
#[cfg(unix)]
#[test]
fn the_kept_copy_can_be_run() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = Home::new();
    fs::set_permissions(home.downloaded(), fs::Permissions::from_mode(0o755)).unwrap();
    add_menu_entry(&home.places(), &home.downloaded(), "1.0.0").unwrap();
    let mode = fs::metadata(home.places().kept_copy()).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
}

/// Removing takes the entry and the kept copy back out, and nothing else.
#[test]
fn removing_takes_both_back_out() {
    let home = Home::new();
    let places = home.places();
    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();

    assert!(remove_menu_entry(&places).unwrap());

    assert_eq!(places.state(), MenuEntryState::Absent);
    assert!(!places.entry.exists());
    assert!(!places.kept_folder.exists());
    assert!(home.downloaded().is_file());
}

/// An entry of the same name made another way - a packager's, a developer's own - is never
/// replaced and never removed.
#[test]
fn an_entry_made_another_way_is_left_alone() {
    let home = Home::new();
    let places = home.places();
    fs::create_dir_all(places.entry.parent().unwrap()).unwrap();
    let theirs = "[Desktop Entry]\nType=Application\nName=Mine\nExec=/opt/mine\n";
    fs::write(&places.entry, theirs).unwrap();

    assert_eq!(places.state(), MenuEntryState::Foreign);
    assert!(add_menu_entry(&places, &home.downloaded(), "1.0.0").is_err());
    assert!(remove_menu_entry(&places).is_err());
    assert_eq!(read(&places.entry), theirs);
    assert!(!places.kept_folder.exists());
    assert_eq!(refresh_menu_entry(&places, &home.downloaded(), "9.0.0"), None);
}

/// A newer installer run from anywhere becomes the kept copy; an older one does not, and
/// the kept copy running itself changes nothing.
#[test]
fn a_newer_installer_replaces_the_kept_copy_and_an_older_one_does_not() {
    let home = Home::new();
    let places = home.places();
    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();
    let kept = places.kept_copy();

    assert_eq!(refresh_menu_entry(&places, &kept, "1.0.0"), None);
    assert_eq!(refresh_menu_entry(&places, &home.downloaded(), "1.0.0"), None);

    let newer = home.temp.path().join("Downloads/civ5vp-installer-1.1");
    fs::write(&newer, "the installer, 1.1.0").unwrap();
    assert!(refresh_menu_entry(&places, &newer, "1.1.0").is_some());
    assert_eq!(read(&kept), "the installer, 1.1.0");

    // The old download, opened again by mistake.
    assert_eq!(refresh_menu_entry(&places, &home.downloaded(), "1.0.0"), None);
    assert_eq!(read(&kept), "the installer, 1.1.0");

    // The same version rebuilt.
    let rebuilt = home.temp.path().join("Downloads/rebuilt");
    fs::write(&rebuilt, "the installer, 1.1.0, rebuilt").unwrap();
    assert!(refresh_menu_entry(&places, &rebuilt, "1.1.0").is_some());
    assert_eq!(read(&kept), "the installer, 1.1.0, rebuilt");
}

/// The kept copy updated in its own place (ADR-0030) is a later version from then on: the old
/// download, opened afterwards, is not put over it.
#[test]
fn a_kept_copy_updated_in_place_is_not_put_back_by_an_old_download() {
    let home = Home::new();
    let places = home.places();
    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();
    let kept = places.kept_copy();
    // What Update does: the new version under the kept copy's own name.
    fs::write(&kept, "the installer, 1.1.0").unwrap();

    // Its next start, from the menu.
    assert!(refresh_menu_entry(&places, &kept, "1.1.0").is_some());
    assert_eq!(refresh_menu_entry(&places, &kept, "1.1.0"), None, "said once");
    assert_eq!(refresh_menu_entry(&places, &home.downloaded(), "1.0.0"), None);
    assert_eq!(read(&kept), "the installer, 1.1.0");
}

/// Without the entry nothing is kept: running the installer never copies it by itself.
#[test]
fn nothing_is_kept_until_the_player_asks() {
    let home = Home::new();
    let places = home.places();
    assert_eq!(refresh_menu_entry(&places, &home.downloaded(), "1.0.0"), None);
    assert!(!places.kept_folder.exists());
}

/// Clearing the App Data Store keeps the copy the menu's entry opens.
#[test]
fn clearing_the_store_keeps_the_kept_copy() {
    let home = Home::new();
    let places = home.places();
    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();
    fs::create_dir_all(home.store().root().join("upstream-cache")).unwrap();

    home.store().clear().unwrap();

    assert!(!home.store().root().join("upstream-cache").exists());
    assert!(places.kept_copy().is_file());
    assert_eq!(places.state(), MenuEntryState::Present);
}

/// A folder name with a space, a quote or a percent sign reaches the menu whole. On Linux:
/// Windows allows no quote in a folder's name.
#[cfg(unix)]
#[test]
fn an_awkward_folder_name_is_written_so_the_menu_reads_it_back() {
    let temp = tempfile::tempdir().unwrap();
    let odd = temp.path().join("my \"games\" 100%");
    fs::create_dir_all(&odd).unwrap();
    fs::write(odd.join("installer"), "x").unwrap();
    let places = MenuPlaces::desktop(odd.join("app"), &temp.path().join("applications"));
    add_menu_entry(&places, &odd.join("installer"), "1.0.0").unwrap();
    let entry = read(&places.entry);
    assert!(entry.contains("my \\\"games\\\" 100%%/app/civ5vp-installer\"\n"), "{entry}");
}

/// An entry an older installer wrote, under the old name: written again under the new one at
/// the next start, not left as it was.
#[cfg(unix)]
#[test]
fn an_entry_of_the_old_name_is_written_again_at_start() {
    let home = Home::new();
    let places = home.places();
    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();
    let written = read(&places.entry);
    fs::write(
        &places.entry,
        written.replace("Name=Vox Populi Launcher", "Name=Civ 5 VP Installer"),
    )
    .unwrap();

    let line = refresh_menu_entry(&places, &places.kept_copy(), "1.0.0");

    assert!(line.is_some(), "the log says so");
    assert_eq!(read(&places.entry), written);
    assert!(read(&places.entry).contains("Name=Vox Populi Launcher\n"));
    // Once written, a start leaves it be.
    assert_eq!(refresh_menu_entry(&places, &places.kept_copy(), "1.0.0"), None);
}

/// The Windows shortcut of the old name is the installer's own: a start puts the new one in
/// its place, and removing the entry takes out whichever is there.
#[test]
fn a_shortcut_of_the_old_name_is_replaced_by_the_new_one() {
    let home = Home::new();
    let programs = home.temp.path().join("Programs");
    fs::create_dir_all(&programs).unwrap();
    let places = MenuPlaces::shortcut(home.store().root().join("app"), &programs);
    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();
    let old = programs.join("Civ 5 VP Installer.lnk");
    fs::rename(&places.entry, &old).unwrap();
    assert_eq!(places.state(), MenuEntryState::Present, "the old one is ours too");

    let line = refresh_menu_entry(&places, &places.kept_copy(), "1.0.0");

    assert!(line.is_some());
    assert!(!old.exists(), "not left beside the new one");
    assert_eq!(places.entry.file_name().unwrap(), "Vox Populi Launcher.lnk");
    assert!(places.entry.is_file());

    fs::rename(&places.entry, &old).unwrap();
    remove_menu_entry(&places).unwrap();
    assert!(!old.exists() && !places.entry.exists());
    assert_eq!(places.state(), MenuEntryState::Absent);
}

/// The icon kept for the menu is this version's: one an older installer kept - the old VP logo,
/// before the top bar's hex became the icon - is written again at start, and then left be.
#[cfg(unix)]
#[test]
fn an_old_icon_is_written_again_at_start() {
    let home = Home::new();
    let places = home.places();
    add_menu_entry(&places, &home.downloaded(), "1.0.0").unwrap();
    let icon = fs::read_dir(&places.kept_folder)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|extension| extension == "png"))
        .unwrap();
    let ours = fs::read(&icon).unwrap();
    fs::write(&icon, b"the old logo").unwrap();

    let line = refresh_menu_entry(&places, &places.kept_copy(), "1.0.0");

    assert!(line.is_some_and(|line| line.contains("icon")), "the log says so");
    assert_eq!(fs::read(&icon).unwrap(), ours);
    assert_eq!(refresh_menu_entry(&places, &places.kept_copy(), "1.0.0"), None);
}
