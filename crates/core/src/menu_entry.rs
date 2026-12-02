//! The Menu Entry (ADR-0026): the installer in the player's app menu - the Start menu on
//! Windows - at the player's asking.
//!
//! The installer is one file the player downloads and may keep anywhere, and with Launch it
//! is opened every time they play, so it needs a place that does not move. A shortcut cannot
//! follow a file that is moved or deleted; so the other way round: a copy of the installer
//! is kept in the App Data Store, and the menu's entry points at that. The downloaded file
//! can then go. A newer installer run from anywhere replaces the kept copy
//! ([`refresh_menu_entry`]), so the entry always opens the newest one the player has run.
//!
//! Written only when the player presses the button, outside the Claimed Folders: the kept
//! copy with its icon and its version, and the one entry file. Removing takes both back out.
//! An entry of the same name that this did not write - a packager's, a developer's - is
//! never replaced or removed.

use std::path::{Path, PathBuf};

use crate::AppDataStore;

/// The folder of the App Data Store the kept copy lives in. Clearing the store keeps it: the
/// menu's entry would otherwise point at nothing.
pub(crate) const KEPT_FOLDER: &str = "app";

/// The entry's file on Linux. Wayland matches a window's app id against this name to find
/// its icon, so it is the installer's app id.
const DESKTOP_FILE_NAME: &str = "civ5vp-installer.desktop";
/// The line that says a desktop entry is this module's own.
const OURS: &str = "X-Civ5vpInstaller-MenuEntry=true";
/// The shortcut on Windows.
const SHORTCUT_FILE_NAME: &str = "Vox Populi Launcher.lnk";
/// The shortcut's name before the program was renamed (2026-12-01). Only this module ever
/// wrote it, so it is the installer's own: replaced by the new one, never left beside it.
const OLD_SHORTCUT_FILE_NAME: &str = "Civ 5 VP Installer.lnk";
const VERSION_FILE_NAME: &str = "version.txt";
const ICON_FILE_NAME: &str = "civ5vp-installer.png";

const ICON: &[u8] = include_bytes!("../../../assets/icon/VP_logo.png");

/// Where the Menu Entry's two parts go on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuPlaces {
    /// The folder the kept copy lives in.
    pub kept_folder: PathBuf,
    /// The menu's entry: a `.desktop` file on Linux, a `.lnk` on Windows.
    pub entry: PathBuf,
    kind: MenuKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuKind {
    /// A freedesktop desktop entry.
    Desktop,
    /// A Windows shortcut.
    Shortcut,
}

/// How the Menu Entry stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEntryState {
    Absent,
    /// The installer's own entry is in the menu.
    Present,
    /// The menu has an entry of this name that was made another way. Left alone.
    Foreign,
}

/// Why the Menu Entry could not be written or removed. Already plain language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntryError(String);

impl MenuEntryError {
    pub fn user_message(&self) -> String {
        self.0.clone()
    }
}

impl MenuPlaces {
    /// The places on this machine, the kept copy in `store`. `None` where there is no menu
    /// this knows how to add to.
    pub fn for_this_machine(store: &AppDataStore) -> Option<Self> {
        let kept_folder = store.root().join(KEPT_FOLDER);
        let folder = crate::detect::menu_folder()?;
        Some(if crate::detect::MENU_TAKES_SHORTCUTS {
            Self::shortcut(kept_folder, &folder)
        } else {
            Self::desktop(kept_folder, &folder)
        })
    }

    /// A Windows shortcut in `programs`, the Start menu's Programs folder, the kept copy in
    /// `kept_folder`.
    pub fn shortcut(kept_folder: PathBuf, programs: &Path) -> Self {
        Self {
            kept_folder,
            entry: programs.join(SHORTCUT_FILE_NAME),
            kind: MenuKind::Shortcut,
        }
    }

    /// A desktop entry in `applications`, the kept copy in `kept_folder`: Linux's, and what
    /// the tests use.
    pub fn desktop(kept_folder: PathBuf, applications: &Path) -> Self {
        Self {
            kept_folder,
            entry: applications.join(DESKTOP_FILE_NAME),
            kind: MenuKind::Desktop,
        }
    }

    /// What the player calls the menu.
    pub fn menu_name(&self) -> &'static str {
        match self.kind {
            MenuKind::Desktop => "app menu",
            MenuKind::Shortcut => "Start menu",
        }
    }

    /// The kept copy of the installer.
    pub fn kept_copy(&self) -> PathBuf {
        self.kept_folder.join(match self.kind {
            MenuKind::Desktop => "civ5vp-installer",
            MenuKind::Shortcut => "civ5vp-installer.exe",
        })
    }

    /// Where the shortcut of the old name would be: beside the new one.
    fn old_shortcut(&self) -> PathBuf {
        self.entry.with_file_name(OLD_SHORTCUT_FILE_NAME)
    }

    pub fn state(&self) -> MenuEntryState {
        match self.kind {
            MenuKind::Desktop => match std::fs::read_to_string(&self.entry) {
                Ok(text) if text.lines().any(|line| line.trim() == OURS) => {
                    MenuEntryState::Present
                }
                Ok(_) => MenuEntryState::Foreign,
                Err(_) if self.entry.exists() => MenuEntryState::Foreign,
                Err(_) => MenuEntryState::Absent,
            },
            // The shortcut's name is the installer's own, and only this writes it.
            MenuKind::Shortcut if self.entry.exists() || self.old_shortcut().exists() => {
                MenuEntryState::Present
            }
            MenuKind::Shortcut => MenuEntryState::Absent,
        }
    }
}

/// Put the installer in the menu: `running`, the installer's own file, is copied into the
/// kept folder as version `version`, and the entry is written to open that copy. Refused
/// over an entry made another way.
pub fn add_menu_entry(
    places: &MenuPlaces,
    running: &Path,
    version: &str,
) -> Result<(), MenuEntryError> {
    if places.state() == MenuEntryState::Foreign {
        return Err(MenuEntryError(format!(
            "Your {} already has an entry for the installer that was made another way ({}). \
             It is left as it is.",
            places.menu_name(),
            places.entry.display()
        )));
    }
    keep(places, running, version)?;
    let kept = places.kept_copy();
    match places.kind {
        MenuKind::Desktop => {
            let icon = places.kept_folder.join(ICON_FILE_NAME);
            write(&icon, ICON)?;
            write(&places.entry, desktop_entry(&kept, &icon).as_bytes())
        }
        MenuKind::Shortcut => {
            write_shortcut(&places.entry, &kept)?;
            remove_old_shortcut(places)
        }
    }
}

/// The shortcut of the old name gone, the new one standing in its place.
fn remove_old_shortcut(places: &MenuPlaces) -> Result<(), MenuEntryError> {
    let old = places.old_shortcut();
    match std::fs::remove_file(&old) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(&old, &error)),
        _ => Ok(()),
    }
}

/// The installer's entry as this version writes it: under the program's present name, and
/// opening the kept copy. An entry written by an older version - under the old name - is
/// written again. A line for the log when it was.
fn entry_up_to_date(places: &MenuPlaces) -> Option<String> {
    let kept = places.kept_copy();
    match places.kind {
        MenuKind::Desktop => {
            let icon = places.kept_folder.join(ICON_FILE_NAME);
            // The icon kept beside the copy is this version's: the program's icon can change
            // (the top bar's hex since 2026-12-02), and the menu shows the one kept.
            if std::fs::read(&icon).ok()? != ICON {
                return Some(match write(&icon, ICON) {
                    Ok(()) => "menu entry: its icon is this version's now".to_owned(),
                    Err(error) => format!("menu entry: the icon could not be written: {}", error.0),
                });
            }
            let wanted = desktop_entry(&kept, &icon);
            if std::fs::read_to_string(&places.entry).ok()? == wanted {
                return None;
            }
            Some(match write(&places.entry, wanted.as_bytes()) {
                Ok(()) => "menu entry: written again as this version writes it".to_owned(),
                Err(error) => format!("menu entry: could not be written again: {}", error.0),
            })
        }
        MenuKind::Shortcut => {
            if !places.old_shortcut().exists() {
                return None;
            }
            Some(
                match write_shortcut(&places.entry, &kept).and_then(|()| remove_old_shortcut(places))
                {
                    Ok(()) => format!("menu entry: the shortcut is {SHORTCUT_FILE_NAME} now"),
                    Err(error) => format!("menu entry: the shortcut was not renamed: {}", error.0),
                },
            )
        }
    }
}

/// Take the installer out of the menu: the entry, when it is the installer's own, and the
/// kept copy. Returns whether the kept copy is gone too - on Windows a program that is
/// running cannot be deleted, so an installer opened from the menu leaves its own file.
pub fn remove_menu_entry(places: &MenuPlaces) -> Result<bool, MenuEntryError> {
    match places.state() {
        MenuEntryState::Foreign => {
            return Err(MenuEntryError(format!(
                "The entry in your {} was made another way ({}). It is left as it is.",
                places.menu_name(),
                places.entry.display()
            )));
        }
        MenuEntryState::Present => {
            if places.entry.exists() {
                std::fs::remove_file(&places.entry)
                    .map_err(|error| failed(&places.entry, &error))?;
            }
            if places.kind == MenuKind::Shortcut {
                remove_old_shortcut(places)?;
            }
        }
        MenuEntryState::Absent => {}
    }
    Ok(match std::fs::remove_dir_all(&places.kept_folder) {
        Ok(()) => true,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    })
}

/// Keep the kept copy the newest installer the player has run: with the installer's own
/// entry in the menu, `running` of a later `version` than the kept copy - or of the same
/// version and different bytes - replaces it. Returns a line for the log when it did.
/// Nothing when `running` is the kept copy itself, and never a failure the player sees: the
/// entry still opens the copy that is there.
pub fn refresh_menu_entry(places: &MenuPlaces, running: &Path, version: &str) -> Option<String> {
    if places.state() != MenuEntryState::Present {
        return None;
    }
    let rewritten = entry_up_to_date(places);
    let replaced = refresh_kept_copy(places, running, version);
    match (rewritten, replaced) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (a, b) => a.or(b),
    }
}

/// The kept-copy half of [`refresh_menu_entry`].
fn refresh_kept_copy(places: &MenuPlaces, running: &Path, version: &str) -> Option<String> {
    let kept = places.kept_copy();
    let version_file = places.kept_folder.join(VERSION_FILE_NAME);
    let kept_version = std::fs::read_to_string(&version_file).unwrap_or_default();
    if same_file(running, &kept) {
        // The kept copy is what runs. Updated in its own place (ADR-0030), it is a later
        // version than the note beside it says: the note follows, or an older installer run
        // afterwards would be taken for a rebuild of the same version and put over it.
        if kept_version.trim() != version {
            let _ = write(&version_file, format!("{version}\n").as_bytes());
            return Some(format!("menu entry: the kept copy is {version} now, updated in place"));
        }
        return None;
    }
    let newer = match (numbers(version), numbers(kept_version.trim())) {
        (Some(running), Some(kept)) if running != kept => running > kept,
        // The same version, or one that cannot be read: a different file is a rebuild.
        _ => !same_bytes(running, &kept),
    };
    if !newer {
        return None;
    }
    Some(match keep(places, running, version) {
        Ok(()) => format!(
            "menu entry: the kept copy is now {version}, from {}",
            running.display()
        ),
        Err(error) => format!("menu entry: the kept copy was not replaced: {}", error.0),
    })
}

/// Copy `running` into the kept folder, with its version beside it.
fn keep(places: &MenuPlaces, running: &Path, version: &str) -> Result<(), MenuEntryError> {
    let kept = places.kept_copy();
    if !same_file(running, &kept) {
        std::fs::create_dir_all(&places.kept_folder)
            .map_err(|error| failed(&places.kept_folder, &error))?;
        // Beside and renamed over: a copy cut short never stands where the menu points.
        let partial = places.kept_folder.join("civ5vp-installer.partial");
        std::fs::copy(running, &partial).map_err(|error| failed(&partial, &error))?;
        std::fs::rename(&partial, &kept).map_err(|error| failed(&kept, &error))?;
    }
    write(
        &places.kept_folder.join(VERSION_FILE_NAME),
        format!("{version}\n").as_bytes(),
    )
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    match (std::fs::read(a), std::fs::read(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// A version's numbers: "0.1.11" as `[0, 1, 11]`, a leading `v` and anything after a `-`
/// left out. `None` for anything else.
fn numbers(version: &str) -> Option<Vec<u64>> {
    let plain = version.trim().trim_start_matches('v');
    let plain = plain.split('-').next().unwrap_or(plain);
    let numbers: Option<Vec<u64>> = plain.split('.').map(|part| part.parse().ok()).collect();
    numbers.filter(|numbers| !numbers.is_empty())
}

/// The desktop entry that opens `kept`, with `icon`.
fn desktop_entry(kept: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Vox Populi Launcher\n\
         GenericName=Civilization V Vox Populi installer and launcher\n\
         Comment=Install, update and play Vox Populi and Civ 5 mods\n\
         Exec={}\n\
         Icon={}\n\
         Terminal=false\n\
         Categories=Game;StrategyGame;\n\
         StartupWMClass=civ5vp-installer\n\
         {OURS}\n",
        exec_quoted(kept),
        icon.display()
    )
}

/// A path as a desktop entry's `Exec` takes it: in double quotes, with the four characters
/// that mean something inside them escaped, and `%` doubled.
fn exec_quoted(path: &Path) -> String {
    let mut quoted = String::from("\"");
    for character in path.display().to_string().chars() {
        match character {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(character);
            }
            '%' => quoted.push_str("%%"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// A Windows shortcut at `shortcut` to `target`.
fn write_shortcut(shortcut: &Path, target: &Path) -> Result<(), MenuEntryError> {
    let unreadable = || {
        MenuEntryError(format!(
            "The path {} cannot be written into a shortcut.",
            target.display()
        ))
    };
    let path = target.to_str().ok_or_else(unreadable)?;
    let folder = target.parent().and_then(Path::to_str).ok_or_else(unreadable)?;
    let bytes = shortcut_bytes(path, folder, SHORTCUT_DESCRIPTION).ok_or_else(unreadable)?;
    write(shortcut, &bytes)
}

const SHORTCUT_DESCRIPTION: &str = "Install, update and play Vox Populi and Civ 5 mods";

/// The longest target a shortcut's environment block holds, without its closing zero.
const SHORTCUT_LONGEST_TARGET: usize = 259;

/// The bytes of a Windows shortcut (`.lnk`, the Shell Link format, MS-SHLLINK) that opens
/// the program at `target` in `folder`, written here because the Core runs no tools and has
/// no libraries: a header, the target's place as a path on a fixed drive, the description
/// and the working folder, and the target once more as the string Windows expands and
/// follows when a shortcut names no item list - which this one does not, an item list being
/// Explorer's own private spelling of a path. `None` for a target longer than that string
/// holds.
///
/// **Checked under Wine, not on Windows** (ADR-0026): Wine's shell reads it back to the
/// target.
fn shortcut_bytes(target: &str, folder: &str, description: &str) -> Option<Vec<u8>> {
    const HAS_LINK_INFO: u32 = 0x02;
    const HAS_NAME: u32 = 0x04;
    const HAS_WORKING_DIR: u32 = 0x10;
    const IS_UNICODE: u32 = 0x80;
    const HAS_EXP_STRING: u32 = 0x200;
    const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
    const SHOW_NORMAL: u32 = 1;

    let wide = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    // The system code page is not known here: anything past ASCII is a `?` in the fields of
    // that kind, and whole in the Unicode ones beside them, which Windows prefers.
    let narrow = |text: &str| -> Vec<u8> {
        text.chars()
            .map(|character| if character.is_ascii() { character as u8 } else { b'?' })
            .collect()
    };
    if target.encode_utf16().count() > SHORTCUT_LONGEST_TARGET
        || narrow(target).len() > SHORTCUT_LONGEST_TARGET
    {
        return None;
    }

    let mut bytes = Vec::new();
    // The header: its size, the format's class id, what follows, and a plain window.
    bytes.extend_from_slice(&0x4Cu32.to_le_bytes());
    bytes.extend_from_slice(&[
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x46,
    ]);
    let flags = HAS_LINK_INFO | HAS_NAME | HAS_WORKING_DIR | IS_UNICODE | HAS_EXP_STRING;
    bytes.extend_from_slice(&flags.to_le_bytes());
    bytes.extend_from_slice(&FILE_ATTRIBUTE_ARCHIVE.to_le_bytes());
    // Three times, the target's size and the icon's number: not known, and not needed.
    bytes.extend_from_slice(&[0; 24 + 4 + 4]);
    bytes.extend_from_slice(&SHOW_NORMAL.to_le_bytes());
    // No hot key, and the reserved fields.
    bytes.extend_from_slice(&[0; 2 + 2 + 4 + 4]);

    // Where the target is: a fixed drive without a label, and the path on it, once in each
    // spelling, each closed by a zero; nothing of it on a network.
    const LINK_INFO_HEADER: u32 = 0x24;
    const VOLUME_AND_LOCAL_PATH: u32 = 1;
    const DRIVE_FIXED: u32 = 3;
    let mut volume = Vec::new();
    volume.extend_from_slice(&0x11u32.to_le_bytes());
    volume.extend_from_slice(&DRIVE_FIXED.to_le_bytes());
    volume.extend_from_slice(&0u32.to_le_bytes());
    volume.extend_from_slice(&0x10u32.to_le_bytes());
    volume.push(0);
    let mut local = narrow(target);
    local.push(0);
    let mut local_wide = wide(target);
    local_wide.extend_from_slice(&[0, 0]);
    let local_at = LINK_INFO_HEADER + volume.len() as u32;
    let suffix_at = local_at + local.len() as u32;
    let local_wide_at = suffix_at + 1;
    let suffix_wide_at = local_wide_at + local_wide.len() as u32;
    let link_info_size = suffix_wide_at + 2;
    for field in [
        link_info_size,
        LINK_INFO_HEADER,
        VOLUME_AND_LOCAL_PATH,
        LINK_INFO_HEADER,
        local_at,
        0,
        suffix_at,
        local_wide_at,
        suffix_wide_at,
    ] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(&volume);
    bytes.extend_from_slice(&local);
    bytes.push(0);
    bytes.extend_from_slice(&local_wide);
    bytes.extend_from_slice(&[0, 0]);

    // The description, then the working folder: each its length in characters and its text.
    for text in [description, folder] {
        let count = u16::try_from(text.encode_utf16().count()).ok()?;
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend_from_slice(&wide(text));
    }

    // The target as a string to expand: 260 bytes of the one spelling, 520 of the other.
    const EXP_BLOCK_SIZE: u32 = 0x314;
    const EXP_BLOCK_SIGNATURE: u32 = 0xA000_0001;
    bytes.extend_from_slice(&EXP_BLOCK_SIZE.to_le_bytes());
    bytes.extend_from_slice(&EXP_BLOCK_SIGNATURE.to_le_bytes());
    let mut ansi = narrow(target);
    ansi.resize(260, 0);
    bytes.extend_from_slice(&ansi);
    let mut unicode = wide(target);
    unicode.resize(520, 0);
    bytes.extend_from_slice(&unicode);
    // Nothing more.
    bytes.extend_from_slice(&0u32.to_le_bytes());
    Some(bytes)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), MenuEntryError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| failed(parent, &error))?;
    }
    std::fs::write(path, bytes).map_err(|error| failed(path, &error))
}

fn failed(path: &Path, error: &std::io::Error) -> MenuEntryError {
    MenuEntryError(format!("Could not write {}: {error}", path.display()))
}

#[cfg(test)]
#[allow(clippy::unreachable, reason = "a test stops where its setup fails")]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_as_its_numbers() {
        assert_eq!(numbers("0.1.11"), Some(vec![0, 1, 11]));
        assert_eq!(numbers("v1.0.0-rc1"), Some(vec![1, 0, 0]));
        assert_eq!(numbers("nightly"), None);
        assert!(numbers("1.0.0") > numbers("0.9.12"));
        assert!(numbers("0.1.11") > numbers("0.1.9"));
    }

    /// The shortcut's parts are where the format says, and the target is in it in both
    /// spellings.
    #[test]
    fn a_shortcut_holds_its_target_where_the_format_says() {
        let target = r"C:\Users\Zoë\AppData\Local\Civ 5 VP Installer\app\civ5vp-installer.exe";
        let folder = r"C:\Users\Zoë\AppData\Local\Civ 5 VP Installer\app";
        let Some(bytes) = shortcut_bytes(target, folder, "About it") else {
            unreachable!("a short path makes a shortcut");
        };
        let u32_at = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        assert_eq!(u32_at(0), 0x4C);
        assert_eq!(u32_at(20), 0x02 | 0x04 | 0x10 | 0x80 | 0x200);
        // The link info starts after the 76-byte header and says where its two paths are.
        let info = 76;
        assert_eq!(u32_at(info + 4), 0x24);
        let local = info + u32_at(info + 16) as usize;
        assert!(bytes[local..].starts_with(b"C:\\Users\\Zo?\\AppData"));
        let wide: Vec<u8> = target.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let local_wide = info + u32_at(info + 28) as usize;
        assert!(bytes[local_wide..].starts_with(&wide));
        // After it, the description: its length, then its text.
        let strings = info + u32_at(info) as usize;
        assert_eq!(u16::from_le_bytes([bytes[strings], bytes[strings + 1]]), 8);
        // The block at the end: its size, its signature, the target twice, and the closing zero.
        let block = bytes.len() - 4 - 0x314;
        assert_eq!(u32_at(block), 0x314);
        assert_eq!(u32_at(block + 4), 0xA000_0001);
        assert!(bytes[block + 8 + 260..].starts_with(&wide));
        assert_eq!(u32_at(bytes.len() - 4), 0);

        assert_eq!(shortcut_bytes(&"x".repeat(260), folder, ""), None);
    }

    /// Writes a shortcut to the target `CIV5VP_SHORTCUT_TARGET` names at the path
    /// `CIV5VP_SHORTCUT_OUT` names, to open under Wine or on Windows.
    #[test]
    #[ignore = "writes a file where the environment says, for checking by hand"]
    fn write_a_shortcut_for_checking() {
        let (Ok(target), Ok(out)) = (
            std::env::var("CIV5VP_SHORTCUT_TARGET"),
            std::env::var("CIV5VP_SHORTCUT_OUT"),
        ) else {
            unreachable!("set CIV5VP_SHORTCUT_TARGET and CIV5VP_SHORTCUT_OUT");
        };
        let folder = target.rsplit_once('\\').map_or("", |(folder, _)| folder);
        let Some(bytes) = shortcut_bytes(&target, folder, SHORTCUT_DESCRIPTION) else {
            unreachable!("the target is too long for a shortcut");
        };
        assert!(std::fs::write(out, bytes).is_ok());
    }

    #[test]
    fn a_path_is_quoted_for_exec() {
        assert_eq!(
            exec_quoted(Path::new("/home/a b/100% \"mine\"/$x")),
            "\"/home/a b/100%% \\\"mine\\\"/\\$x\""
        );
    }
}
