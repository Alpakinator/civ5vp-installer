//! Check a Local Repo without installing it (ticket 24).
//!
//! A developer's question before a Release - or before pushing - is "would this break in the
//! game?", and until now the only way to ask it was to install. Check answers it from the
//! checkout alone, and writes nothing into it (rule 6):
//!
//! - **The game's data**: the merge a Mods Deployment's data check runs (ADR-0017), with the
//!   game's own `ValidateGameDatabase` on it. Each finding is pointed back into the sources:
//!   where the broken value is written, and names in the merged files one or two letters from
//!   it - which is how upstream's Master Shipwright typo would have read
//!   (`TXT_KEY_BUILDING_MASTER_SHIPWRIGHTE`, in `NewBuildingText.xml`).
//! - **Each mod's `.modinfo` against its `.civ5proj`**, the way ModBuddy's Build sees them:
//!   what the project lists that the modinfo lacks (what Modinfo Completion adds at install,
//!   ADR-0014), what the modinfo lists that the project lacks (what regenerating would lose),
//!   and how many md5s no longer match their file.
//!
//! Fixing is ticket 22's: Check only says.

use std::path::{Path, PathBuf};

use crate::error::InstallError;
use crate::progress::{ProgressReporter, Stage};

/// What Check found in a Local Repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoCheck {
    /// The game's database check.
    pub data: DataCheck,
    /// Each database file of the checkout that failed, a sentence each: the game stops it
    /// where it fails, and the check took it as the game does (ADR-0046).
    pub failed_files: Vec<String>,
    /// Every mod whose `.modinfo` is not what its `.civ5proj` would generate, in folder order.
    pub modinfos: Vec<ModinfoDrift>,
}

impl RepoCheck {
    /// Nothing the game or ModBuddy would object to. Stale md5s alone don't count: the game
    /// never reads them, and every commit between Releases has some.
    pub fn is_clean(&self) -> bool {
        matches!(&self.data, DataCheck::Checked(findings) if findings.is_empty())
            && self.failed_files.is_empty()
            && self
                .modinfos
                .iter()
                .all(|drift| drift.missing.is_empty() && drift.only_in_modinfo.is_empty())
    }
}

/// The game's database check of a Local Repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataCheck {
    /// It ran: what the mods brought, each pointed back into the sources.
    Checked(Vec<DataFinding>),
    /// It could not run, and the sentence says why.
    Skipped(String),
}

/// One line the game's check would log, and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFinding {
    /// The game's own words.
    pub line: String,
    /// Where the broken value is written in the merged files.
    pub written_at: Vec<SourceSpot>,
    /// Names in the merged files one or two letters from the broken value: likely what was
    /// meant, or the misspelt side.
    pub near_misses: Vec<NearMiss>,
}

/// A line of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpot {
    /// Relative to the checkout, with forward slashes; absolute for a file outside it.
    pub file: String,
    /// From 1.
    pub line: usize,
}

/// A name close to a broken one, and where it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearMiss {
    pub name: String,
    pub at: Vec<SourceSpot>,
}

/// How a mod's committed `.modinfo` differs from what its `.civ5proj` generates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModinfoDrift {
    /// The mod's folder, as in the checkout.
    pub folder: String,
    /// What the project lists and the modinfo lacks ("file X", "action Y", "entry point Z").
    pub missing: Vec<String>,
    /// What the modinfo lists and the project lacks: regenerating would delete it.
    pub only_in_modinfo: Vec<String>,
    /// `<File>` md5s that no longer match the file.
    pub stale_md5s: usize,
}

/// Each spot list keeps this many; a value written in hundreds of places is not one typo.
const SPOTS_KEPT: usize = 5;
/// Near misses kept per finding, closest first.
const NEAR_MISSES_KEPT: usize = 3;

/// Every `.modinfo` against its `.civ5proj`, for each top-level folder of `root` that has both.
/// ModBuddy's view: every file the project lists that exists, whatever a configuration deploys.
pub(crate) fn modinfo_drift(
    root: &Path,
    progress: &ProgressReporter,
) -> Result<Vec<ModinfoDrift>, InstallError> {
    let read_dir = |path: &Path| {
        std::fs::read_dir(path).map_err(|cause| InstallError::Deployment {
            action: "read",
            path: path.to_path_buf(),
            cause,
        })
    };
    let mut folders: Vec<PathBuf> = read_dir(root)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort_unstable();

    let mut drifts = Vec::new();
    for folder in folders {
        let name = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(project_path) = crate::completion::find_project(&folder) else {
            continue;
        };
        let Some(modinfo_path) = crate::modinfo::find(&folder)? else {
            progress.heads_up(
                Stage::Check,
                format!("{name} has a .civ5proj and no .modinfo: the game would not see it."),
            );
            continue;
        };
        let project = match std::fs::read(&project_path)
            .map_err(|cause| cause.to_string())
            .and_then(|bytes| {
                String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())
            })
            .and_then(|text| crate::civ5proj::parse(&text))
        {
            Ok(project) => project,
            Err(why) => {
                progress.heads_up(
                    Stage::Check,
                    format!(
                        "Could not read the .civ5proj of {name} ({why}), so its .modinfo is \
                         not compared."
                    ),
                );
                continue;
            }
        };
        let committed = std::fs::read(&modinfo_path).map_err(|cause| InstallError::Deployment {
            action: "read",
            path: modinfo_path.clone(),
            cause,
        })?;
        let text = String::from_utf8_lossy(&committed);
        let exists = |relative: &str| crate::modinfo::resolve_case_insensitive(&folder, relative);
        let missing = match crate::completion::complete(&committed, &project, &exists) {
            Ok(completion) => completion
                .map(|completion| completion.added)
                .unwrap_or_default(),
            Err(why) => {
                progress.heads_up(
                    Stage::Check,
                    format!("Could not compare the .modinfo of {name} with its .civ5proj: {why}."),
                );
                continue;
            }
        };
        let drift = ModinfoDrift {
            folder: name,
            missing,
            only_in_modinfo: crate::completion::not_in_project(&text, &project),
            stale_md5s: crate::completion::stale_md5s(&text, &folder),
        };
        report_drift(&drift, progress);
        if !drift.missing.is_empty() || !drift.only_in_modinfo.is_empty() || drift.stale_md5s > 0 {
            drifts.push(drift);
        }
    }
    Ok(drifts)
}

fn report_drift(drift: &ModinfoDrift, progress: &ProgressReporter) {
    let ModinfoDrift {
        folder,
        missing,
        only_in_modinfo,
        stale_md5s,
    } = drift;
    if !missing.is_empty() {
        progress.heads_up(
            Stage::Check,
            format!(
                "{folder}: the .civ5proj lists {} that the .modinfo lacks: the {}.",
                count(missing.len(), "entry", "entries"),
                missing.join(", the ")
            ),
        );
    }
    if !only_in_modinfo.is_empty() {
        progress.heads_up(
            Stage::Check,
            format!(
                "{folder}: the .modinfo lists {} that its .civ5proj lacks. A rebuild in \
                 ModBuddy would remove the {}.",
                count(only_in_modinfo.len(), "entry", "entries"),
                only_in_modinfo.join(", the ")
            ),
        );
    }
    if *stale_md5s > 0 {
        progress.report(
            Stage::Check,
            format!(
                "{folder}: the .modinfo has {}.",
                count(
                    *stale_md5s,
                    "md5 that no longer matches its file",
                    "md5s that no longer match their files"
                )
            ),
        );
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Point each of the game's findings back into the files the merge read.
pub(crate) fn locate(lines: Vec<String>, updates: &[PathBuf], root: &Path) -> Vec<DataFinding> {
    let wanted: Vec<Option<String>> = lines.iter().map(|line| broken_value(line)).collect();
    let mut findings: Vec<DataFinding> = lines
        .into_iter()
        .map(|line| DataFinding {
            line,
            written_at: Vec::new(),
            near_misses: Vec::new(),
        })
        .collect();
    if wanted.iter().all(Option::is_none) {
        return findings;
    }
    // Per finding, every near name: (distance, name, spots).
    let mut near: Vec<Vec<(usize, String, Vec<SourceSpot>)>> = vec![Vec::new(); findings.len()];
    for update in updates {
        let Ok(bytes) = std::fs::read(update) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let file = shown_path(update, root);
        for (number, line) in text.lines().enumerate() {
            for token in tokens(line) {
                for (index, value) in wanted.iter().enumerate() {
                    let Some(value) = value else { continue };
                    let spot = || SourceSpot {
                        file: file.clone(),
                        line: number + 1,
                    };
                    if token == value {
                        let spots = &mut findings[index].written_at;
                        if spots.len() < SPOTS_KEPT && !spots.contains(&spot()) {
                            spots.push(spot());
                        }
                    } else if let Some(distance) = near_enough(value, token) {
                        let names = &mut near[index];
                        match names.iter_mut().find(|(_, name, _)| name == token) {
                            Some((_, _, spots)) => {
                                if spots.len() < SPOTS_KEPT && !spots.contains(&spot()) {
                                    spots.push(spot());
                                }
                            }
                            None => names.push((distance, token.to_owned(), vec![spot()])),
                        }
                    }
                }
            }
        }
    }
    for (finding, mut names) in findings.iter_mut().zip(near) {
        names.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        finding.near_misses = names
            .into_iter()
            .take(NEAR_MISSES_KEPT)
            .map(|(_, name, at)| NearMiss { name, at })
            .collect();
    }
    findings
}

/// The value an `Invalid Reference` line says is missing; `None` for the other kinds.
fn broken_value(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Invalid Reference on ")?;
    let (_, rest) = rest.split_once(" - \"")?;
    let (value, _) = rest.rsplit_once("\" does not exist in ")?;
    (!value.is_empty()).then(|| value.to_owned())
}

/// The identifier-like words of a line: `[A-Za-z0-9_]+`.
fn tokens(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|token| !token.is_empty())
}

/// The edit distance between a broken value and a name, when it is small enough to be a typo:
/// one edit for short names, two from twelve characters on. Adjacent swaps count as one.
fn near_enough(value: &str, name: &str) -> Option<usize> {
    let limit = if value.len() >= 12 { 2 } else { 1 };
    if value.len() < 4 || value.len().abs_diff(name.len()) > limit {
        return None;
    }
    let distance = edit_distance(value.as_bytes(), name.as_bytes());
    (distance <= limit).then_some(distance)
}

/// Optimal string alignment distance.
fn edit_distance(a: &[u8], b: &[u8]) -> usize {
    let width = b.len() + 1;
    let mut rows = vec![0usize; (a.len() + 1) * width];
    for (j, cell) in rows.iter_mut().take(width).enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        rows[i * width] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[(i - 1) * width + j] + 1)
                .min(rows[i * width + j - 1] + 1)
                .min(rows[(i - 1) * width + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[(i - 2) * width + j - 2] + 1);
            }
            rows[i * width + j] = best;
        }
    }
    rows[a.len() * width + b.len()]
}

fn shown_path(path: &Path, root: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(inside) => inside.to_string_lossy().replace('\\', "/"),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_broken_value_is_read_from_the_games_line() {
        assert_eq!(
            broken_value(
                "Invalid Reference on Buildings.Description - \
                 \"TXT_KEY_BUILDING_MASTER_SHIPWRIGHT\" does not exist in Language_en_US"
            )
            .as_deref(),
            Some("TXT_KEY_BUILDING_MASTER_SHIPWRIGHT")
        );
        assert_eq!(
            broken_value("Missing Entry for UNIT_X in UnitGameplay2DScripts"),
            None
        );
    }

    #[test]
    fn a_typo_is_near_and_a_sibling_key_is_not() {
        let value = "TXT_KEY_BUILDING_MASTER_SHIPWRIGHT";
        assert_eq!(
            near_enough(value, "TXT_KEY_BUILDING_MASTER_SHIPWRIGHTE"),
            Some(1)
        );
        assert_eq!(
            near_enough(value, "TXT_KEY_BUILDING_MASTER_SHIPWIRGHT"),
            Some(1)
        );
        assert_eq!(
            near_enough(value, "TXT_KEY_BUILDING_MASTER_SHIPWRIGHT_STRATEGY"),
            None
        );
        assert_eq!(near_enough("ABC", "ABD"), None, "too short to say");
        assert_eq!(near_enough("UNIT_X", "UNIT_Y"), Some(1));
        assert_eq!(near_enough("UNIT_X", "UNIT_YZ"), None);
    }
}
