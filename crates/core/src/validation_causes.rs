//! What brought the Database Validation's findings, said for a player (ADR-0017).
//!
//! The game's lines name a table and a value, not a mod: "Invalid Reference on
//! Resource_YieldChanges.ResourceType - "RESOURCE_BEER" does not exist in Resources" leaves a
//! player with ten such lines guessing which of their mods to take out. The merge says which of
//! the player's mods wrote each broken row ([`crate::MergeReport::written_by`]); this puts that
//! into sentences, one for each mod and kind of problem. And a value nothing in the selection
//! adds may be added by a mod the player has but left out - in the MODS folder and not
//! selected - which is said too: the mod that writes the rows was most likely made to go with it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What the player's selection is called in a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selected {
    /// The mods a Modpack carries.
    Pack,
    /// The mods ticked for the Mods menu.
    Ticked,
}

impl Selected {
    fn nothing(self) -> &'static str {
        match self {
            Self::Pack => "nothing in the pack",
            Self::Ticked => "nothing ticked",
        }
    }

    fn left_out(self) -> &'static str {
        match self {
            Self::Pack => "not in the pack",
            Self::Ticked => "not ticked",
        }
    }
}

/// A line's subject, as far as a sentence goes.
enum Finding {
    /// `table` rows point with `value` at a `parent` row that is not there.
    Reference {
        table: String,
        value: String,
        parent: String,
    },
    /// A unit without its 2D script.
    Unit(String),
}

fn finding(line: &str) -> Option<Finding> {
    if let Some(rest) = line.strip_prefix("Invalid Reference on ") {
        let (place, rest) = rest.split_once(" - \"")?;
        let (table, _) = place.split_once('.')?;
        let (value, parent) = rest.rsplit_once("\" does not exist in ")?;
        return Some(Finding::Reference {
            table: table.to_owned(),
            value: value.to_owned(),
            parent: parent.to_owned(),
        });
    }
    let unit = line
        .strip_prefix("Missing Entry for ")?
        .strip_suffix(" in UnitGameplay2DScripts")?;
    Some(Finding::Unit(unit.to_owned()))
}

/// The sentences for `lines`, whose writers `written_by` gives by position: for each mod that
/// wrote broken rows, what it wrote; then, for values nothing selected adds, the mods in
/// `mods_folder` outside `selected_folders` that add them. In the order the lines come.
pub(crate) fn causes(
    lines: &[String],
    written_by: &[Vec<String>],
    selected: Selected,
    mods_folder: &Path,
    selected_folders: &[String],
) -> Vec<String> {
    // Each mod with what it wrote: references by the table they point into, and units.
    struct Wrote {
        name: String,
        references: Vec<(String, Vec<String>, Vec<String>)>,
        units: Vec<String>,
    }
    let mut wrote: Vec<Wrote> = Vec::new();
    // Every (parent, value) nothing adds, for the mods left out.
    let mut missing: Vec<(String, String)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some(found) = finding(line) else {
            continue;
        };
        if let Finding::Reference { value, parent, .. } = &found {
            let pair = (parent.clone(), value.clone());
            if !missing.contains(&pair) {
                missing.push(pair);
            }
        }
        for name in written_by.get(index).into_iter().flatten() {
            let at = match wrote.iter().position(|known| known.name == *name) {
                Some(at) => at,
                None => {
                    wrote.push(Wrote {
                        name: name.clone(),
                        references: Vec::new(),
                        units: Vec::new(),
                    });
                    wrote.len() - 1
                }
            };
            let mod_wrote = &mut wrote[at];
            match &found {
                Finding::Reference {
                    table,
                    value,
                    parent,
                } => {
                    let at = match mod_wrote
                        .references
                        .iter()
                        .position(|(known, _, _)| known == parent)
                    {
                        Some(at) => at,
                        None => {
                            mod_wrote
                                .references
                                .push((parent.clone(), Vec::new(), Vec::new()));
                            mod_wrote.references.len() - 1
                        }
                    };
                    let (_, tables, values) = &mut mod_wrote.references[at];
                    push_new(tables, table);
                    push_new(values, value);
                }
                Finding::Unit(unit) => push_new(&mut mod_wrote.units, unit),
            }
        }
    }

    let mut sentences = Vec::new();
    for Wrote {
        name,
        references,
        units,
    } in &wrote
    {
        for (parent, tables, values) in references {
            sentences.push(format!(
                "{name} writes rows of {} for {}, and {} adds {} to {parent}.",
                listed(tables, 3),
                listed(values, 4),
                selected.nothing(),
                if values.len() == 1 { "it" } else { "them" },
            ));
        }
        if !units.is_empty() {
            sentences.push(format!(
                "{name} adds {} without a row in UnitGameplay2DScripts.",
                listed(units, 4)
            ));
        }
    }

    if missing.is_empty() {
        return sentences;
    }
    // Each mod left out, with the (parent, value) pairs it adds of those missing.
    let mut adders: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for (folder, files) in left_out_mods(mods_folder, selected_folders) {
        let mut adds: Vec<(String, String)> = Vec::new();
        for file in files {
            for (table, names) in crate::parts::keys_added(&file) {
                for (parent, value) in &missing {
                    let pair = (parent.clone(), value.clone());
                    if table == parent.to_ascii_lowercase()
                        && names.contains(&value.to_ascii_lowercase())
                        && !adds.contains(&pair)
                    {
                        adds.push(pair);
                    }
                }
            }
        }
        if !adds.is_empty() {
            adders.push((folder, adds));
        }
    }
    for (folder, adds) in adders {
        let mut parents: Vec<String> = Vec::new();
        for (parent, _) in &adds {
            push_new(&mut parents, parent);
        }
        for parent in &parents {
            let values: Vec<String> = adds
                .iter()
                .filter(|(known, _)| known == parent)
                .map(|(_, value)| value.clone())
                .collect();
            sentences.push(format!(
                "{} {} added to {parent} by {folder}, which is in the MODS folder but {}.",
                listed(&values, 4),
                if values.len() == 1 { "is" } else { "are" },
                selected.left_out(),
            ));
        }
    }
    sentences
}

fn push_new(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|known| known == item) {
        list.push(item.to_owned());
    }
}

fn listed(names: &[String], limit: usize) -> String {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    crate::modpack::named_list(&names, limit)
}

/// Every MODS folder that is neither selected nor the installer's, sorted, with the database
/// files its mods have the game run.
fn left_out_mods(mods_folder: &Path, selected_folders: &[String]) -> Vec<(String, Vec<PathBuf>)> {
    let selected: BTreeSet<&str> = selected_folders.iter().map(String::as_str).collect();
    let mut found = Vec::new();
    for entry in crate::tree::sorted_entries(mods_folder).unwrap_or_default() {
        let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !entry.is_dir() || selected.contains(name) || crate::modpack::is_claimed_name(name) {
            continue;
        }
        let mut modinfos = Vec::new();
        crate::modpack::find_modinfos(&entry, &mut modinfos);
        let mut files = Vec::new();
        for modinfo in modinfos {
            let (Some(root), Ok(bytes)) = (modinfo.parent(), std::fs::read(&modinfo)) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            for update in crate::modinfo::update_database_entries(&text) {
                files.extend(crate::modinfo::resolve_case_insensitive(root, &update));
            }
        }
        if !files.is_empty() {
            found.push((name.to_owned(), files));
        }
    }
    found
}
