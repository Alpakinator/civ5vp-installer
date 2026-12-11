//! Mod Groups on the page: above the player's own mods, a tick for each group, which ticks or
//! unticks all its mods at once; under them, a name and a button that save the ticked mods as
//! a group. What a group ticks, and what unticking it leaves, is the Core's (`ModGroup`); this
//! draws it and keeps the groups.

use civ5vp_core::ModGroup;

use super::{InstallerApp, KEEP_MOD, note_under_mod};
use crate::deco::{BlocksRays as _, Tip as _};
use crate::{deco, theme};

/// Under the player's mods: saves the ticked ones as a group of the name typed beside it.
pub const SAVE_MOD_GROUP: &str = "Save the ticked mods as a group";
/// The name field beside it, for a screen reader, and its hint.
pub const MOD_GROUP_NAME: &str = "Group name";
/// Beside a group: it becomes the mods ticked now.
pub const REPLACE_MOD_GROUP: &str = "Replace with the ticked mods";
/// Beside a group: asks, then deletes it. Its mods stay as they are.
pub const DELETE_MOD_GROUP: &str = "Delete group";
/// The answer that deletes it.
pub const DELETE_MOD_GROUP_YES: &str = "Delete it";
const MOD_GROUPS_HEADING: &str = "Mod groups";
const SAVE_MOD_GROUP_TIP: &str = "Every mod ticked now, under this name, above the list: one \
                                  tick then ticks them all. A group of the same name is \
                                  replaced.";
const NAME_FIRST: &str = "Type a name for the group first.";
const TICK_FIRST: &str = "Tick the mods for the group first.";
const REPLACE_MOD_GROUP_TIP: &str = "The group becomes the mods ticked now.";

/// What a click in the groups asks for.
enum GroupAsk {
    Tick(usize),
    Untick(usize),
    Replace(usize),
    AskDelete(usize),
    Delete(usize),
    KeepIt,
}

impl InstallerApp {
    /// The groups, above the player's mods: the picks a tick or untick of one made, if one
    /// did. A group tick that left a mod out says which and why under the group.
    pub(super) fn mod_groups_block(&mut self, ui: &mut egui::Ui, picks: &[String]) -> Option<Vec<String>> {
        if self.mod_groups.is_empty() {
            return None;
        }
        let modpack = self.install_mode == civ5vp_core::InstallMode::Modpack;
        let _ = ui
            .label(egui::RichText::new(MOD_GROUPS_HEADING).small().color(theme::PARCHMENT_DIM))
            .blocks_rays(ui);
        let mut asked = None;
        for (at, group) in self.mod_groups.iter().enumerate() {
            let present = group.present(&self.launch_list);
            let missing = group.missing(&self.launch_list);
            let mut on = group.is_on(&self.launch_list, picks);
            let was = on;
            ui.horizontal(|ui| {
                let label = match group.members.len() {
                    1 => format!("{} (1 mod)", group.name),
                    count => format!("{} ({count} mods)", group.name),
                };
                let names: Vec<&str> = group.members.iter().map(|member| member.name.as_str()).collect();
                let tick = ui
                    .add_enabled_ui(!present.is_empty(), |ui| deco::checkbox(ui, &mut on, &label))
                    .inner
                    .tip_with(|| format!("Ticks and unticks: {}.", names.join(", ")));
                ui.ctx().accesskit_node_builder(tick.id, |node| {
                    node.set_label(group.name.clone());
                });
                if on != was {
                    asked = Some(if on { GroupAsk::Tick(at) } else { GroupAsk::Untick(at) });
                }
                let replace = deco::blocking_rays(ui, |ui| {
                    deco::button(
                        ui,
                        !own_ticked(&self.launch_list, picks).is_empty(),
                        egui::Button::new(egui::RichText::new(REPLACE_MOD_GROUP).small()),
                    )
                })
                .tip(if own_ticked(&self.launch_list, picks).is_empty() {
                    TICK_FIRST
                } else {
                    REPLACE_MOD_GROUP_TIP
                });
                ui.ctx().accesskit_node_builder(replace.id, |node| {
                    node.set_label(format!("{REPLACE_MOD_GROUP}: {}", group.name));
                });
                if replace.clicked() {
                    asked = Some(GroupAsk::Replace(at));
                }
                let delete = deco::blocking_rays(ui, |ui| {
                    deco::button(
                        ui,
                        true,
                        egui::Button::new(egui::RichText::new(DELETE_MOD_GROUP).small()),
                    )
                });
                ui.ctx().accesskit_node_builder(delete.id, |node| {
                    node.set_label(format!("{DELETE_MOD_GROUP} {}", group.name));
                });
                if delete.clicked() {
                    asked = Some(GroupAsk::AskDelete(at));
                }
            });
            if !missing.is_empty() {
                let names: Vec<&str> = missing
                    .iter()
                    .map(|member| if member.name.is_empty() { member.id.as_str() } else { member.name.as_str() })
                    .collect();
                note_under_mod(
                    ui,
                    &format!(
                        "not in the MODS folder, so not ticked: {}. Put {} back and the group \
                         ticks {} again.",
                        names.join(", "),
                        if names.len() == 1 { "it" } else { "them" },
                        if names.len() == 1 { "it" } else { "them" },
                    ),
                );
            }
            if let Some((name, refused)) = &self.mod_group_refused
                && *name == group.name
            {
                for (mod_name, why) in refused {
                    note_under_mod(ui, &format!("{mod_name} is not ticked: {why}."));
                }
            }
            if self.mod_group_deleting.as_deref() == Some(group.name.as_str()) {
                note_under_mod(
                    ui,
                    &format!("Delete the group \"{}\"? Its mods stay ticked or unticked as they are.", group.name),
                );
                let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    // Keeping it is what nothing changes: on the left.
                    if deco::button(ui, true, egui::Button::new(egui::RichText::new(KEEP_MOD).small()))
                        .clicked()
                    {
                        asked = Some(GroupAsk::KeepIt);
                    }
                    if deco::button(
                        ui,
                        true,
                        egui::Button::new(egui::RichText::new(DELETE_MOD_GROUP_YES).small()),
                    )
                    .clicked()
                    {
                        asked = Some(GroupAsk::Delete(at));
                    }
                });
            }
        }
        ui.add_space(4.0);
        let asked = asked?;
        ui.ctx().request_discard("the groups follow the ticks");
        self.mod_group_refused = None;
        match asked {
            GroupAsk::Tick(at) => {
                let group = &self.mod_groups[at];
                let (ticked, refused) = group.tick(&self.launch_list, picks, modpack);
                if !refused.is_empty() {
                    self.mod_group_refused = Some((group.name.clone(), refused));
                }
                Some(ticked)
            }
            GroupAsk::Untick(at) => {
                Some(self.mod_groups[at].untick(&self.launch_list, picks, &self.mod_groups))
            }
            GroupAsk::Replace(at) => {
                let name = self.mod_groups[at].name.clone();
                self.mod_groups[at] = ModGroup::of_ticked(&name, &self.launch_list, picks);
                self.mod_groups_changed = true;
                None
            }
            GroupAsk::AskDelete(at) => {
                let name = self.mod_groups[at].name.clone();
                // Asked again, the question goes.
                self.mod_group_deleting =
                    (self.mod_group_deleting.as_deref() != Some(name.as_str())).then_some(name);
                None
            }
            GroupAsk::Delete(at) => {
                self.mod_groups.remove(at);
                self.mod_group_deleting = None;
                self.mod_groups_changed = true;
                None
            }
            GroupAsk::KeepIt => {
                self.mod_group_deleting = None;
                None
            }
        }
    }

    /// Under the player's mods: a name, and the button that saves the ticked mods as a group
    /// of it - a new one, or in place of the one of that name.
    pub(super) fn save_mod_group_row(&mut self, ui: &mut egui::Ui, picks: &[String]) {
        let ticked = !own_ticked(&self.launch_list, picks).is_empty();
        ui.add_space(4.0);
        let mut saved = None;
        ui.horizontal_wrapped(|ui| {
            let field = deco::text_field(
                ui,
                egui::TextEdit::singleline(&mut self.mod_group_name)
                    .hint_text(MOD_GROUP_NAME)
                    .desired_width(180.0),
            );
            ui.ctx().accesskit_node_builder(field.id, |node| {
                node.set_label(MOD_GROUP_NAME);
            });
            let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            // After the field, so what was just typed counts.
            let name = civ5vp_core::clean_mod_group_name(&self.mod_group_name);
            let why_not = if !ticked {
                Some(TICK_FIRST)
            } else if name.is_empty() {
                Some(NAME_FIRST)
            } else {
                None
            };
            let save = deco::blocking_rays(ui, |ui| {
                deco::button(
                    ui,
                    why_not.is_none(),
                    egui::Button::new(egui::RichText::new(SAVE_MOD_GROUP).small()),
                )
            })
            .tip(why_not.unwrap_or(SAVE_MOD_GROUP_TIP));
            if why_not.is_none() && (save.clicked() || entered) {
                saved = Some(name);
            }
        });
        let Some(name) = saved else {
            return;
        };
        let group = ModGroup::of_ticked(&name, &self.launch_list, picks);
        match self
            .mod_groups
            .iter_mut()
            .find(|old| old.name.eq_ignore_ascii_case(&group.name))
        {
            Some(old) => *old = group,
            None => self.mod_groups.push(group),
        }
        self.mod_group_name.clear();
        self.mod_groups_changed = true;
        ui.ctx().request_discard("the new group is listed");
    }
}

/// The player's own mods the picks tick.
fn own_ticked<'a>(list: &'a civ5vp_core::LaunchList, picks: &[String]) -> Vec<&'a str> {
    list.own_mods()
        .filter(|listed| picks.contains(&listed.id))
        .map(|listed| listed.name.as_str())
        .collect()
}
