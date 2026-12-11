//! Mod Groups: named sets of the player's own mods, ticked and unticked at once (owner,
//! 2026-12-11, asked for by a player who keeps groups of mods for different games).
//!
//! A group is only a way to change the Launch Picks: it ticks its mods by the same rules a tick
//! of each would (the Mods menu's, or a Modpack's), and holds no state of its own beyond its
//! name and members. So a group is "ticked" exactly when every member in the MODS folder is,
//! whatever ticked them, and the picks stay the one truth that Play, the Mods menu and a pack
//! follow. A member that is not in the MODS folder stays in the group, named, and counts again
//! when it is back.

use std::collections::BTreeSet;

use crate::launch::{LaunchList, LaunchMod};

/// The longest a group's name is kept.
const NAME_LIMIT: usize = 60;

/// One mod of a group: its ID, and its name as it was when the group was saved - for saying
/// which one is missing once it is not in the MODS folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModGroupMember {
    /// Lowercase, as the Launch Picks hold it.
    pub id: String,
    pub name: String,
}

/// A named set of the player's own mods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModGroup {
    pub name: String,
    pub members: Vec<ModGroupMember>,
}

impl ModGroup {
    /// A group of `ticked` - the mods in `list` the picks hold, in the list's order - under
    /// the name the player typed, cleaned.
    pub fn of_ticked(name: &str, list: &LaunchList, picks: &[String]) -> Self {
        Self {
            name: clean_name(name),
            members: list
                .own_mods()
                .filter(|listed| picks.contains(&listed.id))
                .map(|listed| ModGroupMember {
                    id: listed.id.clone(),
                    name: clean_text(&listed.name),
                })
                .collect(),
        }
    }

    /// Its members in the MODS folder.
    pub fn present<'a>(&self, list: &'a LaunchList) -> Vec<&'a LaunchMod> {
        list.own_mods()
            .filter(|listed| self.members.iter().any(|member| member.id == listed.id))
            .collect()
    }

    /// Its members not in the MODS folder, by the names they had.
    pub fn missing(&self, list: &LaunchList) -> Vec<&ModGroupMember> {
        self.members
            .iter()
            .filter(|member| !list.own_mods().any(|listed| listed.id == member.id))
            .collect()
    }

    /// Whether every member in the MODS folder is ticked - and one at least is there.
    pub fn is_on(&self, list: &LaunchList, picks: &[String]) -> bool {
        let present = self.present(list);
        !present.is_empty() && present.iter().all(|listed| picks.contains(&listed.id))
    }

    /// The picks with every member in the MODS folder ticked, each with what it needs: by the
    /// Mods menu's rules, or - `regardless`, for a Modpack - by the pack's. With the members
    /// that could not be ticked, each with why, as a clause after its name.
    pub fn tick(
        &self,
        list: &LaunchList,
        picks: &[String],
        regardless: bool,
    ) -> (Vec<String>, Vec<(String, String)>) {
        let mut picks = picks.to_vec();
        let mut refused = Vec::new();
        for listed in self.present(list) {
            if picks.contains(&listed.id) {
                continue;
            }
            if regardless {
                picks = list.tick_regardless(&picks, &listed.id);
            } else if let Some(why) = list.why_not(&picks, &listed.id) {
                refused.push((listed.name.clone(), why));
            } else {
                picks = list.tick(&picks, &listed.id);
            }
        }
        (picks, refused)
    }

    /// The picks with its members unticked, and every ticked mod that needs one of them - but
    /// not a member of another group in `groups` that is ticked, nor what such a member
    /// needs: unticking one group leaves the others whole.
    pub fn untick(&self, list: &LaunchList, picks: &[String], groups: &[Self]) -> Vec<String> {
        let mut kept: BTreeSet<String> = BTreeSet::new();
        for other in groups.iter().filter(|other| *other != self) {
            if !other.is_on(list, picks) {
                continue;
            }
            for listed in other.present(list) {
                kept.extend(list.needs_of(&listed.id));
            }
        }
        let mut picks = picks.to_vec();
        for listed in self.present(list) {
            if picks.contains(&listed.id) && !kept.contains(&listed.id) {
                picks = list.untick(&picks, &listed.id);
            }
        }
        picks
    }
}

/// A name the player typed, as a group keeps it: one line, no `|`, trimmed, not too long.
pub fn clean_name(name: &str) -> String {
    let cleaned = clean_text(name);
    match cleaned.char_indices().nth(NAME_LIMIT) {
        Some((at, _)) => cleaned[..at].trim_end().to_owned(),
        None => cleaned,
    }
}

/// `text` on one line, without the `|` the settings file separates with.
fn clean_text(text: &str) -> String {
    text.chars()
        .map(|c| if c == '|' || c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A group as one line of the settings file: `name|id:mod name|id:mod name`. Mod IDs are GUIDs,
/// with no `:` or `|`; names are cleaned of `|`.
pub(crate) fn group_line(group: &ModGroup) -> String {
    let mut line = clean_name(&group.name);
    for member in &group.members {
        line.push('|');
        line.push_str(&member.id);
        line.push(':');
        line.push_str(&clean_text(&member.name));
    }
    line
}

/// The group such a line holds; `None` for one with no name.
pub(crate) fn read_group_line(line: &str) -> Option<ModGroup> {
    let mut fields = line.split('|');
    let name = clean_name(fields.next()?);
    if name.is_empty() {
        return None;
    }
    let members = fields
        .filter_map(|field| {
            let (id, name) = field.split_once(':').unwrap_or((field, ""));
            let id = id.trim().to_ascii_lowercase();
            (!id.is_empty()).then(|| ModGroupMember {
                id,
                name: name.trim().to_owned(),
            })
        })
        .collect();
    Some(ModGroup { name, members })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_group_line_reads_back_as_written() {
        let group = ModGroup {
            name: "Big | map\tgames".to_owned(),
            members: vec![
                ModGroupMember {
                    id: "a1".to_owned(),
                    name: "Wonders: More | Better".to_owned(),
                },
                ModGroupMember {
                    id: "b2".to_owned(),
                    name: String::new(),
                },
            ],
        };
        let line = group_line(&group);
        assert_eq!(line, "Big map games|a1:Wonders: More Better|b2:");
        let read = read_group_line(&line).unwrap();
        assert_eq!(read.name, "Big map games");
        assert_eq!(read.members[0].name, "Wonders: More Better", "a ':' in a name is kept");
        assert_eq!(read.members[1].id, "b2");
        assert_eq!(read_group_line(" |a1:x"), None, "no name, no group");
    }

    #[test]
    fn a_long_name_is_cut_at_a_character() {
        let name = "é".repeat(80);
        assert_eq!(clean_name(&name).chars().count(), NAME_LIMIT);
    }
}
