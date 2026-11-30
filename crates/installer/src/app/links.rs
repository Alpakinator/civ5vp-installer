//! The community's own places, a click from the page: where more mods are, where Vox Populi and
//! the 64-bit patch are made, and where their players talk. The Civilopedia's top bar has the
//! same four; here each is a card with its place's mark (`deco::link_card`).

use super::InstallerApp;
use crate::deco::{self, LinkEmblem, LinkMark, Tip as _};

/// CivFanatics, the Community Patch Project's Mods Repository: the mods made for Vox Populi.
pub const VOX_POPULI_MODS: &str = "https://forums.civfanatics.com/forums/mods-repository.549/";
/// CivFanatics, Civ5 - Creation & Customization: the game's mods at large.
pub const CIV5_MODS: &str =
    "https://forums.civfanatics.com/forums/civ5-creation-customization.393/";
/// Where Vox Populi is made.
pub const VOX_POPULI_GITHUB: &str = "https://github.com/LoneGazebo/Community-Patch-DLL";
/// Vox Populi's Discord server, by the invitation the Civilopedia gives.
pub const DISCORD: &str = "https://discord.com/invite/KbgmCRU";

pub const VOX_POPULI_MODS_LABEL: &str = "Vox Populi mods on CivFanatics";
pub const CIV5_MODS_LABEL: &str = "Civ 5 mods on CivFanatics";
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

    /// Under the card: where Vox Populi and the 64-bit patch are made, and the Discord. One
    /// row, centred; on a window too narrow for the row, one card to a line.
    pub(super) fn community_links(&self, ui: &mut egui::Ui) {
        const BETWEEN: f32 = 6.0;
        let patch64 = format!("https://github.com/{}", civ5vp_core::PATCH64_REPOSITORY);
        let cards = [
            (
                VOX_POPULI_GITHUB_LABEL,
                LinkMark::GitHub,
                None,
                VOX_POPULI_GITHUB,
            ),
            (
                PATCH64_GITHUB_LABEL,
                LinkMark::GitHub,
                None,
                patch64.as_str(),
            ),
            (DISCORD_LABEL, LinkMark::Discord, None, DISCORD),
        ];
        let row: f32 = cards
            .iter()
            .map(|(label, ..)| deco::link_card_width(ui, label))
            .sum::<f32>()
            + BETWEEN * (cards.len() - 1) as f32;
        if row <= ui.available_width() {
            deco::centered_row(ui, "community-links", |ui| {
                ui.spacing_mut().item_spacing.x = BETWEEN;
                for (label, mark, letters, url) in cards {
                    link(ui, label, LinkEmblem { mark, letters }, url);
                }
            });
        } else {
            for (label, mark, letters, url) in cards {
                deco::centered_row(ui, label, |ui| {
                    link(ui, label, LinkEmblem { mark, letters }, url);
                });
            }
        }
    }
}
