//! A bug report for Vox Populi's developers (ADR-0037): everything their issue template asks
//! for that lies on the player's machine, gathered in one place - and the game's logging, which
//! has to be on before the bug for the logs to say anything.
//!
//! The Core decides what goes in and reads nothing but what it lists; the shell packs it.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{Core, Flavor, FortyThreeCivs, GameFolders, InstallMode, Patch64Choice};

/// Where Vox Populi takes bug reports.
pub const VP_ISSUES_URL: &str = "https://github.com/VoxPopuliTeam/Vox-Populi/issues/new/choose";

/// The settings of `config.ini` Vox Populi's DEVELOPMENT.md asks to be 1 for a bug report.
const LOGGING_SETTINGS: [&str; 7] = [
    "ValidateGameDatabase",
    "LoggingEnabled",
    "MessageLog",
    "AILog",
    "AIPerfLog",
    "BuilderAILog",
    "PlayerAndCityAILogSplit",
];

/// How many of the newest crash dumps go in: the crash being reported is the newest, and the
/// ones before it say whether it happens again.
const DUMPS_KEPT: usize = 3;
/// How many of the newest saves go in: the template asks for the one from the turn before.
const SAVES_KEPT: usize = 2;
/// How recent a crash must be to be mentioned without being asked: the one just now, not the
/// dumps of last year.
const CRASH_NOTED_FOR: std::time::Duration = std::time::Duration::from_secs(3 * 24 * 60 * 60);
/// The dump of the last crash the player was told of, in the App Data Store.
const CRASH_NOTED_FILE: &str = "crash-noted.txt";
/// A file larger than this is left out and named: a forgotten AI log can reach gigabytes.
const LARGEST_FILE: u64 = 512 * 1024 * 1024;

/// One thing in a report: a file as it lies, or a text made for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportPart {
    /// `name` is its place in the report, with `/` between folders.
    File { name: String, path: PathBuf },
    Text { name: String, text: String },
}

impl ReportPart {
    pub fn name(&self) -> &str {
        match self {
            Self::File { name, .. } | Self::Text { name, .. } => name,
        }
    }
}

/// Every file the game left behind for a crash, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    /// The dump's file name: what a crash already seen is remembered by.
    pub dump: String,
    pub when: SystemTime,
}

impl Core {
    /// The game's newest crash, when it is recent and the player has not been told of it.
    pub fn new_crash(&self, folders: &GameFolders) -> Option<Crash> {
        let newest = crashes(folders).into_iter().next()?;
        let recent = newest
            .when
            .elapsed()
            .map_or(true, |age| age <= CRASH_NOTED_FOR);
        let noted = std::fs::read_to_string(self.work_dir.join(CRASH_NOTED_FILE))
            .is_ok_and(|noted| noted.trim() == newest.dump);
        (recent && !noted).then_some(newest)
    }

    /// The player has been told of the crash with this dump - by a report made, or dismissed.
    pub fn crash_noted(&self, dump: &str) {
        let _ = std::fs::write(self.work_dir.join(CRASH_NOTED_FILE), dump);
    }

    /// What a report holds, `report.txt` first. `about` is the shell's part of it - the
    /// installer's version, the system - and `installer_log` its log.
    pub fn bug_report(
        &self,
        folders: &GameFolders,
        about: &str,
        installer_log: Option<&Path>,
    ) -> Vec<ReportPart> {
        let mut parts = Vec::new();
        let mut left_out = Vec::new();
        let mut file = |name: String, path: PathBuf, parts: &mut Vec<ReportPart>| {
            match std::fs::metadata(&path) {
                Ok(meta) if meta.len() > LARGEST_FILE => left_out.push(format!(
                    "{name} ({} MB, too large)",
                    meta.len() / (1024 * 1024)
                )),
                Ok(meta) if meta.is_file() => parts.push(ReportPart::File { name, path }),
                _ => {}
            }
        };
        let documents = folders.documents_root().map(Path::to_path_buf);
        if let Some(documents) = &documents {
            for path in files_under(&documents.join("Logs")) {
                let Ok(inner) = path.strip_prefix(documents) else {
                    continue;
                };
                file(slashed(inner), path.clone(), &mut parts);
            }
            file("config.ini".to_owned(), documents.join("config.ini"), &mut parts);
            file(
                "UserSettings.ini".to_owned(),
                documents.join("UserSettings.ini"),
                &mut parts,
            );
            let mut saves: Vec<(SystemTime, PathBuf)> = ["ModdedSaves", "Saves"]
                .iter()
                .flat_map(|folder| files_under(&documents.join(folder)))
                .filter(|path| has_extension(path, "civ5save"))
                .filter_map(|path| Some((modified(&path)?, path)))
                .collect();
            saves.sort_by_key(|save| std::cmp::Reverse(save.0));
            for (_, path) in saves.into_iter().take(SAVES_KEPT) {
                let Ok(inner) = path.strip_prefix(documents) else {
                    continue;
                };
                file(slashed(inner), path.clone(), &mut parts);
            }
        }
        let crashlogs = folders.game_root.join("crashlogs");
        for name in ["crashes.log", "CvAssert.log"] {
            file(format!("crashlogs/{name}"), crashlogs.join(name), &mut parts);
        }
        for crash in crashes(folders).into_iter().take(DUMPS_KEPT) {
            file(
                format!("crashlogs/{}", crash.dump),
                crashlogs.join(&crash.dump),
                &mut parts,
            );
        }
        let record = crate::deployed::record_path(&self.work_dir);
        file("installer/installed.txt".to_owned(), record, &mut parts);
        if let Some(log) = installer_log {
            file("installer/installer.log".to_owned(), log.to_path_buf(), &mut parts);
        }

        let mut text = self.report_text(folders, about);
        text.push_str("\nIn this zip:\n");
        for part in &parts {
            text.push_str(&format!("  {}\n", part.name()));
        }
        if documents.is_none() {
            text.push_str(
                "  (The Civilization 5 Documents folder was not found, so there are no logs \
                 or saves.)\n",
            );
        }
        for skipped in &left_out {
            text.push_str(&format!("  left out: {skipped}\n"));
        }
        parts.insert(
            0,
            ReportPart::Text {
                name: "report.txt".to_owned(),
                text,
            },
        );
        parts
    }

    /// The template's first three answers, in its own words, and the rest of what the
    /// installer knows about the install.
    fn report_text(&self, folders: &GameFolders, about: &str) -> String {
        let mut text = String::from(
            "Vox Populi bug report\n\
             Attach this zip to a bug report at\n  ",
        );
        text.push_str(VP_ISSUES_URL);
        text.push_str(
            "\nand describe there what happened and how to make it happen again.\n\n",
        );
        text.push_str(about.trim_end());
        text.push_str("\n\n");
        match crate::deployed::recorded(&self.work_dir, folders) {
            Some(installed) => {
                let community = installed.flavor.includes_community_patch();
                text.push_str(&format!(
                    "1. Mod version: {}\n",
                    if community {
                        installed.source.version_label()
                    } else {
                        "none (no Community Patch)".to_owned()
                    }
                ));
                text.push_str(&format!(
                    "2. Installed Components: {}\n",
                    components(installed.flavor, installed.forty_three_civs)
                ));
                text.push_str(&format!(
                    "   Installed as: {}\n",
                    match installed.install_mode {
                        InstallMode::Mods => "mods, ticked in the Mods menu",
                        InstallMode::Modpack => "a modpack, loaded at startup",
                    }
                ));
                text.push_str(&format!(
                    "   64-bit patch: {}\n",
                    match crate::deployed::patch64_on_disk(folders) {
                        Patch64Choice::ThirtyTwoBit => "no (32-bit)".to_owned(),
                        Patch64Choice::SixtyFourBit { release } if release.is_empty() =>
                            "yes".to_owned(),
                        Patch64Choice::SixtyFourBit { release } => format!("yes, {release}"),
                    }
                ));
                text.push_str(&format!(
                    "   LuaJIT: {}\n",
                    if installed.luajit == crate::LuaJitEngine::LuaJit { "yes" } else { "no" }
                ));
                if installed.install_mode == InstallMode::Modpack
                    && !installed.extra_mods.is_empty()
                {
                    text.push_str("   Other mods in the modpack:\n");
                    for name in &installed.extra_mods {
                        text.push_str(&format!("     {name}\n"));
                    }
                }
            }
            None => text.push_str(
                "1. Mod version: not installed by the launcher, or the record is gone\n",
            ),
        }
        text.push_str("3. Additional mods (the MODS folder):\n");
        let mut names: Vec<String> = std::fs::read_dir(&folders.mods)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.path().is_dir())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    // Hidden folders are no mods: a tool's, the system's.
                    .filter(|name| !name.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        names.sort_by_key(|name| name.to_lowercase());
        if names.is_empty() {
            text.push_str("   none\n");
        }
        for name in names {
            text.push_str(&format!("   {name}\n"));
        }
        text.push_str(&format!(
            "\nLogging for bug reports: {}\n",
            match bug_logging(folders) {
                Some(true) => "on",
                Some(false) => "off - the logs may not show the bug",
                None => "unknown (no config.ini)",
            }
        ));
        text
    }
}

/// The template's "Installed Components", word for word.
fn components(flavor: Flavor, forty_three: FortyThreeCivs) -> String {
    let base = match flavor {
        Flavor::VoxPopuli {
            eui: crate::Eui::Enabled,
        } => "Vox Populi with EUI",
        Flavor::VoxPopuli {
            eui: crate::Eui::Disabled,
        } => "Vox Populi Non-EUI",
        Flavor::CommunityPatch => "Community Patch only",
        Flavor::OwnModsOnly => return "none - only other mods, in a modpack".to_owned(),
    };
    if forty_three == FortyThreeCivs::Enabled {
        format!("{base} (43 Civ version)")
    } else {
        base.to_owned()
    }
}

/// The game's crash dumps in `crashlogs`, newest first.
pub fn crashes(folders: &GameFolders) -> Vec<Crash> {
    let mut found: Vec<Crash> = std::fs::read_dir(folders.game_root.join("crashlogs"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| has_extension(path, "dmp"))
                .filter_map(|path| {
                    Some(Crash {
                        dump: path.file_name()?.to_string_lossy().into_owned(),
                        when: modified(&path)?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort_by_key(|crash| std::cmp::Reverse(crash.when));
    found
}

/// Whether the game logs as Vox Populi asks for a bug report: every one of its settings 1.
/// `None` without a `config.ini` - the game writes it the first time it runs.
pub fn bug_logging(folders: &GameFolders) -> Option<bool> {
    let text = std::fs::read_to_string(folders.documents_root()?.join("config.ini")).ok()?;
    Some(
        LOGGING_SETTINGS
            .iter()
            .all(|setting| setting_value(&text, setting).as_deref() == Some("1")),
    )
}

/// Turn the logging for bug reports on or off; on also autosaves every turn, so there is
/// always a save from the turn before. Off leaves the autosaves as they are: they are the
/// player's choice in the game's options as much as ours. Not while the game runs, which
/// writes its settings back when it closes.
pub fn set_bug_logging(folders: &GameFolders, on: bool) -> Result<(), String> {
    let documents = folders
        .documents_root()
        .ok_or("The Civilization 5 Documents folder was not found.")?;
    let config = documents.join("config.ini");
    let text = std::fs::read_to_string(&config)
        .map_err(|_| "Start the game once first: it writes its settings the first time.")?;
    let value = if on { "1" } else { "0" };
    let mut changed = text;
    for setting in LOGGING_SETTINGS {
        changed = with_setting(&changed, setting, value);
    }
    write_through(&config, &changed)?;
    if on {
        let user = documents.join("UserSettings.ini");
        if let Ok(text) = std::fs::read_to_string(&user) {
            write_through(&user, &with_setting(&text, "TurnsBetweenAutosave", "1"))?;
        }
    }
    Ok(())
}

fn write_through(path: &Path, text: &str) -> Result<(), String> {
    let partial = path.with_extension("ini.partial");
    std::fs::write(&partial, text)
        .and_then(|()| std::fs::rename(&partial, path))
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
}

/// The value of `name = value` in an ini text, the first line that sets it.
pub(crate) fn setting_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == name).then(|| value.trim().to_owned())
    })
}

/// The ini text with `name` set to `value`: every line that sets it, in place, its line endings
/// as they were; appended when no line does.
fn with_setting(text: &str, name: &str, value: &str) -> String {
    let crlf = text.contains("\r\n");
    let mut found = false;
    let mut out: Vec<String> = text
        .split('\n')
        .map(|line| {
            let bare = line.strip_suffix('\r').unwrap_or(line);
            match bare.split_once('=') {
                Some((key, _)) if key.trim() == name && !bare.trim_start().starts_with(';') => {
                    found = true;
                    let ending = if line.ends_with('\r') { "\r" } else { "" };
                    format!("{name} = {value}{ending}")
                }
                _ => line.to_owned(),
            }
        })
        .collect();
    if !found {
        if out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        out.push(format!("{name} = {value}{}", if crlf { "\r" } else { "" }));
        out.push(String::new());
    }
    out.join("\n")
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

fn slashed(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every file under `folder`, in name order, folders after the files beside them.
fn files_under(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|path| path.is_dir());
    let mut all = files;
    for inner in folders {
        all.extend(files_under(&inner));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_changed_in_place_and_added_when_missing() {
        let text = "; Enable AI logging\r\nAILog = 0\r\n;AILog = 0\r\nOther = 3\r\n";
        let changed = with_setting(text, "AILog", "1");
        assert_eq!(changed, "; Enable AI logging\r\nAILog = 1\r\n;AILog = 0\r\nOther = 3\r\n");
        let added = with_setting("A = 1\n", "B", "1");
        assert_eq!(added, "A = 1\nB = 1\n");
        assert_eq!(setting_value(&changed, "AILog").as_deref(), Some("1"));
    }

    #[test]
    fn the_components_are_said_as_the_template_says_them() {
        assert_eq!(
            components(
                Flavor::VoxPopuli {
                    eui: crate::Eui::Enabled
                },
                FortyThreeCivs::Enabled
            ),
            "Vox Populi with EUI (43 Civ version)"
        );
        assert_eq!(
            components(Flavor::CommunityPatch, FortyThreeCivs::Disabled),
            "Community Patch only"
        );
    }
}
