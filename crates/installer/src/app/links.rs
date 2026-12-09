//! The community's own places, a click from the page: where more mods are, beside the mod
//! list; and in the top bar Vox Populi's forum, where it and the 64-bit patch are made, and
//! where their players talk. The Civilopedia's top bar has the same places; here each is a card
//! with its place's mark (`deco::link_card`).

use super::InstallerApp;
use crate::deco::{self, LinkEmblem, LinkMark, Tip as _};

/// CivFanatics, the Mods Repository under the Vox Populi forum: the mods made for Vox Populi.
pub const VOX_POPULI_MODS: &str = "https://forums.civfanatics.com/forums/mods-repository.549/";
/// CivFanatics, Civ5 - Creation & Customization: the game's mods at large.
pub const CIV5_MODS: &str =
    "https://forums.civfanatics.com/forums/civ5-creation-customization.393/";
/// CivFanatics, the Vox Populi forum (the Community Patch Project's until 2026): where Vox Populi
/// is talked over, its releases announced and its changes proposed. Its old address
/// (`community-patch-project.497`, the Civilopedia's) still leads there.
pub const VOX_POPULI_FORUM: &str = "https://forums.civfanatics.com/forums/vox-populi.497/";
/// Where Vox Populi is made.
pub const VOX_POPULI_GITHUB: &str = "https://github.com/VoxPopuliTeam/Vox-Populi";
/// Vox Populi's Discord server, by the invitation the Civilopedia gives.
pub const DISCORD: &str = "https://discord.com/invite/KbgmCRU";

pub const VOX_POPULI_MODS_LABEL: &str = "Vox Populi mods on CivFanatics";
pub const CIV5_MODS_LABEL: &str = "Civ 5 mods on CivFanatics";
pub const VOX_POPULI_FORUM_LABEL: &str = "Vox Populi on CivFanatics";
pub const VOX_POPULI_GITHUB_LABEL: &str = "Vox Populi on GitHub";
pub const PATCH64_GITHUB_LABEL: &str = "64-bit patch on GitHub";
pub const DISCORD_LABEL: &str = "Vox Populi on Discord";

/// One link card; clicked, the link opens in the player's browser.
fn link(ui: &mut egui::Ui, label: &str, emblem: LinkEmblem, url: &str) {
    if deco::link_card(ui, label, emblem).tip(url).clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

impl InstallerApp {
    /// Beside the mod list: where more mods are. With the Community Patch in what is chosen,
    /// the mods made for Vox Populi - the torch with "VP"; with only the player's own mods, the
    /// game's mods at large.
    pub(super) fn mods_forum_link(&self, ui: &mut egui::Ui) {
        if self.flavor.includes_community_patch() {
            link(
                ui,
                VOX_POPULI_MODS_LABEL,
                LinkEmblem {
                    mark: LinkMark::Torch,
                    letters: Some("VP"),
                },
                VOX_POPULI_MODS,
            );
        } else {
            link(
                ui,
                CIV5_MODS_LABEL,
                LinkEmblem {
                    mark: LinkMark::Torch,
                    letters: None,
                },
                CIV5_MODS,
            );
        }
    }

    /// In the top bar, right of the wordmark: Vox Populi's forum on CivFanatics, its Discord,
    /// and where it and the 64-bit patch are made, in that order (owner, 2026-12-01). One row, at the bar's right end; where the bar has
    /// not the room for all of it, the row scrolls sideways - by the wheel, by dragging it,
    /// by its knob on the bar's lower rule, or by the chevron at an end it goes on past.
    pub(super) fn community_links(&self, ui: &mut egui::Ui, bar: &deco::HeaderTile) {
        const BETWEEN: f32 = 6.0;
        let patch64 = format!("https://github.com/{}", civ5vp_core::PATCH64_REPOSITORY);
        let cards = [
            (
                VOX_POPULI_FORUM_LABEL,
                LinkMark::Torch,
                Some("VP"),
                VOX_POPULI_FORUM,
            ),
            (DISCORD_LABEL, LinkMark::Discord, None, DISCORD),
            (
                VOX_POPULI_GITHUB_LABEL,
                LinkMark::GitHub,
                None,
                VOX_POPULI_GITHUB,
            ),
            // Last: the first to go out of sight where the bar is too short (owner,
            // 2026-12-01).
            (
                PATCH64_GITHUB_LABEL,
                LinkMark::GitHub,
                None,
                patch64.as_str(),
            ),
        ];
        let room = bar.room();
        if room.width() <= 0.0 {
            return;
        }
        let row: f32 = cards
            .iter()
            .map(|(label, ..)| deco::bar_link_card_width(ui, label))
            .sum::<f32>()
            + BETWEEN * (cards.len() - 1) as f32;
        let mut band = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("bar-links")
                .max_rect(room)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        band.set_clip_rect(room.intersect(ui.clip_rect()));
        band.spacing_mut().item_spacing.x = BETWEEN;
        let row_of_cards = |ui: &mut egui::Ui| {
            for (label, mark, letters, url) in cards {
                let emblem = LinkEmblem { mark, letters };
                if deco::bar_link_card(ui, label, emblem).tip(url).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        };
        if row <= room.width() {
            band.add_space(room.width() - row);
            row_of_cards(&mut band);
            return;
        }
        // Too long for the bar: it runs on to the window's edge and out under it, not to a
        // margin short of it, and the wheel turns it, the only way it goes.
        let room = room.with_max_x(ui.max_rect().right());
        let mut band = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("bar-links-running")
                .max_rect(room)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        band.set_clip_rect(room.intersect(ui.clip_rect()));
        band.spacing_mut().item_spacing.x = BETWEEN;
        band.style_mut().always_scroll_the_only_direction = true;
        let mut shown = egui::ScrollArea::horizontal()
            .id_salt("bar-links-row")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, false])
            .show(&mut band, row_of_cards);
        // A fade with a chevron at each end the row goes on past, and the knob over it.
        let mut offset = shown.state.offset.x;
        let glided = deco::bar_scroll_cues(ui, room, shown.content_size.x, &mut offset);
        if deco::bar_scroll_knob(ui, room, shown.content_size.x, &mut offset) || glided {
            shown.state.offset.x = offset;
            shown.state.store(ui.ctx(), shown.id);
            ui.ctx().request_repaint();
        }
    }
}
