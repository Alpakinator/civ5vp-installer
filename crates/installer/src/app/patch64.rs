//! The 64-bit patch on the page (ADR-0022): the card's 64-bit / 32-bit choice, the line on
//! how the installed patch stands, the patch release picker under More options, and the
//! patch's own options. What is offered, and why not, is the Core's; this draws it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use civ5vp_core::{
    Patch64Catalog, Patch64Choice, Patch64Lookup, Patch64Offer, Patch64OptionGroup,
    Patch64OptionKind, Patch64OptionSection, Patch64OptionState, Patch64Preset, Patch64Release,
    Patch64Status, ProgressReporter,
};

use super::{GAME_POLL, InstallerApp};
use crate::deco::Tip as _;
use crate::{deco, theme};

pub const SIXTY_FOUR_BIT_CHOICE: &str = "64-bit";
/// Beside the patch's main switches under the 32/64-bit choice: the rest of its options.
pub const ALL_PATCH64_OPTIONS: &str = "All 64-bit options";
pub const THIRTY_TWO_BIT_CHOICE: &str = "32-bit";
pub const PATCH64_OPTIONS_CAPTION: &str = "64-bit patch options";
/// Under the patch's options: every one back to what the release ships it with.
pub const PATCH64_RESET_OPTIONS: &str = "Reset to defaults";
/// Over the presets the release brings, one button each.
pub const PATCH64_PRESETS: &str = "Presets";
/// The link beside a failed patch's reports: they go to the patch's developers.
pub const PATCH64_REPORT_LINK: &str = "Report it to the patch developers";
/// On the toggle under a ticked main switch of the patch.
const PATCH64_PARTS_TIP: &str = "The switch turns these on and off together. Each one is also \
                                 turned on and off on its own, and only the ones ticked are used.";

/// Where the lookup of the patch's releases is.
pub(super) enum Patch64Releases {
    NotAsked,
    Fetching(Receiver<Result<Patch64Catalog, String>>),
    Ready(Patch64Catalog),
    Failed(String),
}

/// The installed patch's options: its tree, read once from its installer on a thread, and
/// the values `VP64Options.ini` holds, re-read every few seconds and after every click.
pub(super) enum Patch64Options {
    NotAsked,
    Loading {
        label: String,
        vp_release: String,
        receiver: Receiver<Result<Vec<Patch64OptionGroup>, String>>,
    },
    Ready {
        label: String,
        vp_release: String,
        tree: Vec<Patch64OptionGroup>,
        values: Vec<Patch64OptionSection>,
        read: Instant,
    },
    Failed(String),
}

impl InstallerApp {
    /// The lookup as the Core takes it.
    pub(super) fn patch64_lookup(&self) -> Patch64Lookup<'_> {
        match &self.patch64_releases {
            Patch64Releases::Ready(catalog) => Patch64Lookup::Ready(catalog),
            Patch64Releases::Failed(reason) => Patch64Lookup::Failed(reason),
            Patch64Releases::NotAsked | Patch64Releases::Fetching(_) => Patch64Lookup::Pending,
        }
    }

    pub(super) fn patch64_catalog(&self) -> Option<&Patch64Catalog> {
        match &self.patch64_releases {
            Patch64Releases::Ready(catalog) => Some(catalog),
            _ => None,
        }
    }

    /// Look the patch's releases up once, on a thread: one small call, nothing downloaded.
    pub(super) fn poll_patch64_releases(&mut self, ui: &egui::Ui) {
        if matches!(self.patch64_releases, Patch64Releases::NotAsked) {
            let (sender, receiver) = channel();
            let core = Arc::clone(&self.core);
            std::thread::spawn(move || {
                let looked_up =
                    core.patch64_releases(&ProgressReporter::silent())
                        .map_err(|error| {
                            crate::log_detail(&error.log_detail());
                            error.user_message()
                        });
                let _ = sender.send(looked_up);
            });
            self.patch64_releases = Patch64Releases::Fetching(receiver);
        }
        if let Patch64Releases::Fetching(receiver) = &self.patch64_releases {
            match receiver.try_recv() {
                Ok(Ok(catalog)) => {
                    self.patch64_releases = Patch64Releases::Ready(catalog);
                    self.deployment = None;
                }
                Ok(Err(message)) => self.patch64_releases = Patch64Releases::Failed(message),
                Err(TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
                Err(TryRecvError::Disconnected) => {
                    self.patch64_releases = Patch64Releases::Failed(
                        "Could not look up the 64-bit patch. Check your internet connection."
                            .to_owned(),
                    );
                }
            }
        }
    }

    /// What the 64-bit choice offers for the configuration on screen, asked as if it were
    /// chosen: the button is offered or greyed by that.
    fn patch64_offer_here(&self) -> Patch64Offer {
        let mut configuration = self.configuration();
        configuration.patch64 = match (&self.patch64, self.patch64_for_a_mod()) {
            (Patch64Choice::ThirtyTwoBit, _) => Patch64Choice::newest(),
            (_, Some(taken)) => taken.choice,
            (chosen, None) => chosen.clone(),
        };
        self.core
            .patch64_offer(&configuration, self.patch64_lookup())
    }

    /// The card's second choice: the 64-bit patch, or the mod's DLL inside the game's 32-bit EXE - two
    /// buttons as "Through the Mods menu" and "As a modpack" are, said in a line under them.
    pub(super) fn bitness_choice(&mut self, ui: &mut egui::Ui) -> bool {
        let offer = self.patch64_offer_here();
        let not_offered = matches!(offer, Patch64Offer::NotOffered(_));
        // What installs: the patch where there is one, else 32-bit - the choice as the Core
        // settles it, while the player's own preference stays for a Version that has one.
        let shown_before = self.patch64.is_sixty_four_bit() && !not_offered;
        let mut shown = shown_before;
        deco::centered_row(ui, "bitness", |ui| {
            let reason = match &offer {
                Patch64Offer::NotOffered(reason) => reason.clone(),
                _ => String::new(),
            };
            // 32-bit first: it is the one a new player starts on, and the leftmost of a
            // row is its default (owner, 2026-11-30).
            deco::emblem_choice(
                ui,
                &mut shown,
                false,
                THIRTY_TWO_BIT_CHOICE,
                deco::ChoiceIcon::CommunityPatchInstaller,
            )
            .tip(if self.flavor == civ5vp_core::Flavor::CommunityPatch {
                "This is the Community Patch as it ships: the game runs as a 32-bit program, \
                 with 4 GB of memory."
            } else {
                "This is Vox Populi as it ships: the game runs as a 32-bit program, with 4 GB \
                 of memory. Saves load either way."
            });
            ui.add_space(6.0);
            ui.add_enabled_ui(!not_offered, |ui| {
                deco::emblem_choice(
                    ui,
                    &mut shown,
                    true,
                    SIXTY_FOUR_BIT_CHOICE,
                    deco::ChoiceIcon::Patch64,
                )
                .tip(if not_offered {
                    reason
                } else {
                    // What the release that installs says about itself, where it says something:
                    // it is the newest word on what the patch does and does not do.
                    //
                    // Else from the patch's own README (64bit/README.md, "Mission Statement"): what it
                    // fixes, how much faster, and - the point beyond either - that the world is
                    // now drawn by code that can change, which its options already use. Then
                    // what a player choosing it must know (owner, 2026-11-30): it is a beta, it
                    // is not Vox Populi's, and its problems are not Vox Populi's to answer.
                    about_the_patch(&offer).unwrap_or_else(|| {
                        "The patch runs the game logic and draws the map in a separate 64-bit \
                         program. Long games no longer crash out of memory, and turns are 35-55% \
                         faster. Old map bugs like grey tiles are fixed, and the options can \
                         already improve the map art.\n\nIt is a beta from separate developers, \
                         not part of Vox Populi. Multiplayer is hardly tested. Report its \
                         problems to the patch developers, not to Vox Populi."
                            .to_owned()
                    })
                });
            });
        });
        // What either is, is said by its tooltip (owner, 2026-11-30): the card holds only why
        // the choice is not the player's, when it is not.
        // Or that a newer Vox Populi Release and the patch do not line up with the pick: the
        // version list is under More options, which a player need never open.
        let says = match &offer {
            Patch64Offer::NotOffered(reason) => Some(format!("32-bit: {reason}")),
            _ => self.patch64_release_news().or_else(|| {
                self.patch64_for_a_mod().map(|taken| {
                    format!(
                        "This installs the 64-bit patch {}, not the latest: your mod {} is made \
                         for it.",
                        taken.release, taken.name
                    )
                })
            }),
        };
        crate::motion::reveal(ui, "bitness-says", says.is_some(), |ui| {
            if let Some(says) = &says {
                deco::centered_note(
                    ui,
                    egui::RichText::new(says)
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
            }
        });
        // The patch's main switches, on the first screen under the choice, whenever 64-bit is:
        // the patch's own installer walks every player through its options page, and a fold
        // at the foot of the page went unseen (owner, 2026-12-10: "users who install 64-bit
        // are aware of the options" - no pop-up).
        let release = match &offer {
            Patch64Offer::Offered(release) if shown => Some(release.clone()),
            _ => None,
        };
        let show_all = crate::motion::reveal(ui, "patch64-extras", release.is_some(), |ui| {
            release
                .as_ref()
                .is_some_and(|release| self.patch64_main_switches(ui, release))
        })
        .unwrap_or(false);
        let changed = shown != shown_before;
        if changed {
            self.patch64 = if shown {
                Patch64Choice::newest()
            } else {
                Patch64Choice::ThirtyTwoBit
            };
            ui.ctx()
                .request_discard("the page follows the 64-bit choice");
        }
        if show_all {
            self.patch64_options_open = true;
            self.patch64_options_scroll = true;
        }
        changed
    }

    /// How the installed patch stands, re-read with the deployment state.
    pub(super) fn patch64_status(&mut self) -> Patch64Status {
        let fresh = self
            .patch64_status
            .as_ref()
            .is_some_and(|(_, when)| when.elapsed() < GAME_POLL);
        if !fresh {
            let status = match &self.resolved {
                Ok(folders) => self.core.patch64_status(folders),
                Err(_) => Patch64Status::NotInstalled,
            };
            self.patch64_status = Some((status, Instant::now()));
        }
        self.patch64_status
            .as_ref()
            .map_or(Patch64Status::NotInstalled, |(status, _)| status.clone())
    }

    /// The installed patch's version, for the line under the dropdown.
    pub(super) fn installed_patch64_label(&mut self) -> Option<String> {
        match self.patch64_status() {
            Patch64Status::NotInstalled => None,
            Patch64Status::On { label }
            | Patch64Status::WaitingForTheGame { label }
            | Patch64Status::SwitchedOff { label }
            | Patch64Status::Failed { label } => Some(label.unwrap_or_default()),
        }
    }

    /// A line, and a way out, when the installed patch is not simply on.
    pub(super) fn patch64_status_line(&mut self, ui: &mut egui::Ui) {
        let status = self.patch64_status();
        let (says, action) = match &status {
            Patch64Status::NotInstalled | Patch64Status::On { .. } => return,
            Patch64Status::WaitingForTheGame { .. } => (
                "The 64-bit patch settings go into config.ini once the game has been started \
                 once."
                    .to_owned(),
                None,
            ),
            Patch64Status::SwitchedOff { .. } => (
                "The 64-bit patch is switched off, so the game runs 32-bit.".to_owned(),
                Some("Switch the 64-bit patch on"),
            ),
            Patch64Status::Failed { .. } => (
                "The 64-bit patch failed at the last start and switched itself off. Its report \
                 says why."
                    .to_owned(),
                Some("Try the 64-bit patch again"),
            ),
        };
        deco::centered_note(ui, egui::RichText::new(says).small().color(theme::EMBER));
        let Some(action) = action else {
            return;
        };
        ui.horizontal(|ui| {
            if deco::button(
                ui,
                !self.game_running && !self.busy(),
                egui::Button::new(egui::RichText::new(action).small()),
            )
            .clicked()
                && let Ok(folders) = &self.resolved
            {
                match self.core.switch_patch64_on(folders) {
                    Ok(()) => {
                        crate::log_detail("64-bit patch: switched on again");
                        self.launch_note = Some((
                            "The 64-bit patch is on for the next game.".to_owned(),
                            false,
                        ));
                    }
                    Err(error) => {
                        crate::log_detail(&error.log_detail());
                        self.launch_note = Some((error.user_message(), true));
                    }
                }
                self.patch64_status = None;
        self.patch64_installed = None;
            }
            if matches!(status, Patch64Status::Failed { .. })
                && let Ok(folders) = &self.resolved
                && let Some(documents) = folders.mods.parent()
            {
                let reports = documents.join("VP64").join("reports");
                if super::dir_there(ui.ctx(), &reports)
                    && deco::button(
                        ui,
                        true,
                        egui::Button::new(egui::RichText::new("Open its reports").small()),
                    )
                    .tip(reports.display().to_string())
                    .clicked()
                {
                    crate::reveal::folder(&reports);
                }
            }
            if matches!(status, Patch64Status::Failed { .. }) {
                let page = self
                    .installed_patch64()
                    .and_then(|release| release.package.clone())
                    .and_then(|package| package.issues_page.clone())
                    .unwrap_or_else(|| civ5vp_core::PATCH64_ISSUES_PAGE.to_owned());
                ui.hyperlink_to(egui::RichText::new(PATCH64_REPORT_LINK).small(), &page)
                    .tip(page.as_str());
            }
        });
    }

    /// Before a Launch and when the game closes: the switch made whole where it is on.
    pub(super) fn settle_patch64_switch(&mut self) {
        if let Ok(folders) = &self.resolved
            && let Some(note) = self.core.settle_patch64_switch(folders)
        {
            crate::log_detail(&format!("64-bit patch: {note}"));
        }
        self.patch64_status = None;
        self.patch64_installed = None;
    }

    /// Under More options: which release of the patch, the newest by default.
    pub(super) fn patch64_release_picker(&mut self, ui: &mut egui::Ui) -> bool {
        let Patch64Offer::Offered(offered) = self.patch64_offer_here() else {
            return false;
        };
        if !self.patch64.is_sixty_four_bit() {
            return false;
        }
        let Some(catalog) = self.patch64_catalog() else {
            return false;
        };
        let releases: Vec<Patch64Release> = catalog
            .for_vp_release(&offered.vp_release)
            .into_iter()
            .cloned()
            .collect();
        let newest = releases.first().map(|release| release.label.clone());
        let offered_for_a_mod = self
            .patch64_for_a_mod()
            .map(|taken| format!("{}, for {}", taken.release, taken.name));
        ui.label(egui::RichText::new("Which 64-bit patch").color(theme::GOLD_BRIGHT));
        let selected = match &self.patch64 {
            Patch64Choice::SixtyFourBit { release } if !release.is_empty() => release.clone(),
            _ if offered_for_a_mod.is_some() => offered_for_a_mod.unwrap_or_default(),
            _ => format!("Latest {}", newest.clone().unwrap_or_default()),
        };
        let mut changed = false;
        let dropdown = ui.visuals().clone();
        ui.horizontal(|ui| {
            let plate = deco::plate(ui);
            let combo = ui
                .scope(|ui| {
                    deco::blank_frames(ui);
                    egui::ComboBox::from_id_salt("patch64-release")
                        .selected_text(selected)
                        .show_ui(ui, |ui| {
                            *ui.visuals_mut() = dropdown;
                            if let Some(newest) = &newest {
                                changed |= ui
                                    .selectable_value(
                                        &mut self.patch64,
                                        Patch64Choice::newest(),
                                        format!("Latest {newest}"),
                                    )
                                    .changed();
                            }
                            for release in releases.iter().skip(1) {
                                let caption = if release.forty_three_civs {
                                    release.label.clone()
                                } else {
                                    format!("{} (no 43-civ version)", release.label)
                                };
                                changed |= ui
                                    .selectable_value(
                                        &mut self.patch64,
                                        Patch64Choice::SixtyFourBit {
                                            release: release.label.clone(),
                                        },
                                        caption,
                                    )
                                    .tip(format!("Published on {}.", release.published))
                                    .changed();
                            }
                        })
                })
                .inner;
            plate.settle(ui, &combo.response);
            combo.response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "Which 64-bit patch")
            });
        });
        changed
    }

    /// The release of the patch that is in the game, re-read every few seconds: the options'
    /// section asks at every frame, and the answer is on the disk.
    pub(super) fn installed_patch64(&mut self) -> Option<Patch64Release> {
        if let Some((found, when)) = &self.patch64_installed
            && when.elapsed() < GAME_POLL
        {
            return found.clone();
        }
        let found = match (&self.resolved, self.patch64_catalog()) {
            (Ok(folders), Some(catalog)) => self.core.installed_patch64_release(folders, catalog),
            // Not known yet: asked again at the next frame, which costs nothing.
            _ => return None,
        };
        self.patch64_installed = Some((found.clone(), Instant::now()));
        found
    }

    /// The installed patch's options, folded, under More options: a checkbox or a list for
    /// each, indented under the one it needs, greyed while that one is off.
    /// Whether it drew anything.
    pub(super) fn patch64_options_section(&mut self, ui: &mut egui::Ui) -> bool {
        let installed = if self.patch64_installed_stated.is_some() {
            self.patch64_installed_stated.clone()
        } else {
            self.installed_patch64()
        };
        // The release 64-bit installs, when it is chosen and there is one - so its options can
        // be set before the install, which keeps whatever VP64Options.ini already sets - and
        // else the one in the game.
        let offered = if self.patch64.is_sixty_four_bit() {
            self.patch64_offer_here().release().cloned()
        } else {
            None
        };
        // Not in the game yet: no patch there, or another release goes in with the next install.
        let pending = match (&installed, &offered) {
            (None, _) => true,
            (Some(installed), Some(offered)) => installed.label != offered.label,
            (Some(_), None) => false,
        };
        let Some(release) = offered.or(installed) else {
            return false;
        };
        if std::mem::take(&mut self.patch64_options_scroll) {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        let mut open = self.patch64_options_open;
        deco::fold(ui, PATCH64_OPTIONS_CAPTION, &mut open, |ui| {
            crate::motion::morph(ui, "patch64-options", |ui| {
                self.patch64_options_body(ui, &release, pending);
            });
        });
        self.patch64_options_open = open;
        true
    }

    /// Whether the options of `release` can be changed now: not during an install, and while
    /// the game runs only where the patch in the game is this one and takes them then.
    fn patch64_options_editable(&mut self, release: &Patch64Release) -> bool {
        let live = release.takes_options_in_the_running_game(self.installed_patch64().as_ref());
        !self.busy() && (!self.game_running || live)
    }

    /// The patch's main switches in a row - [`civ5vp_core::Patch64Option::main_switch`], each
    /// turning on a group (bugfixes, visual additions, gameplay changes) - and the way to all
    /// of its options. Each switch's tip is the patch's own help and the parts it turns on.
    /// Returns whether "All 64-bit options" was clicked.
    fn patch64_main_switches(&mut self, ui: &mut egui::Ui, release: &Patch64Release) -> bool {
        self.load_patch64_options(ui.ctx(), release);
        let extras = match &self.patch64_options {
            Patch64Options::Ready { values, .. } => values
                .iter()
                .filter(|section| section.options.iter().any(|state| state.option.main_switch))
                .flat_map(|section| section.options.clone())
                .collect(),
            Patch64Options::Failed(message) => {
                let message = message.clone();
                deco::centered_note(
                    ui,
                    egui::RichText::new(message).small().color(theme::EMBER),
                );
                Vec::new()
            }
            Patch64Options::NotAsked | Patch64Options::Loading { .. } => {
                deco::centered_note(
                    ui,
                    egui::RichText::new("Reading the patch options…")
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
                return false;
            }
        };
        let main: Vec<&Patch64OptionState> = extras
            .iter()
            .filter(|state| {
                state.option.main_switch
                    && !state.option.locked
                    && state.option.kind == Patch64OptionKind::Switch
            })
            .collect();
        let editable = self.patch64_options_editable(release);
        let locked_by_the_game = self.game_running && !editable;
        let mut set = None;
        let show_all = deco::centered_row(ui, "patch64-main-switches", |ui| {
            for state in &main {
                let option = &state.option;
                let parts: Vec<&str> = extras
                    .iter()
                    .filter(|part| part.option.needs.as_deref() == Some(option.key.as_str()))
                    .map(|part| part.option.title.as_str())
                    .collect();
                let mut tip = option.help.clone();
                if !parts.is_empty() {
                    tip.push_str(&format!(
                        "\n\nEach of these can be turned on and off in {ALL_PATCH64_OPTIONS}: {}.",
                        parts.join(", ")
                    ));
                }
                if locked_by_the_game {
                    tip.push_str("\n\nClose the game to change it.");
                }
                let mut on = state.value != 0;
                let clicked = ui
                    .add_enabled_ui(editable, |ui| deco::checkbox(ui, &mut on, &option.title))
                    .inner
                    .tip(tip)
                    .changed();
                if clicked {
                    set = Some((option.clone(), i32::from(on)));
                }
                ui.add_space(10.0);
            }
            deco::button(
                ui,
                true,
                egui::Button::new(egui::RichText::new(ALL_PATCH64_OPTIONS).small()),
            )
            .clicked()
        });
        // What each ticked switch turns on, one toggle each under the row, saying how many of
        // its parts are on: a switch is only a gate, and the parts are what the game uses
        // (owner, 2026-12-11: Visual additions ticked, every part off, and nothing happened).
        let groups: Vec<(&Patch64OptionState, Vec<&Patch64OptionState>)> = main
            .iter()
            .map(|state| (*state, parts_of(&extras, &state.option.key)))
            .filter(|(_, parts)| !parts.is_empty())
            .collect();
        let ticked: Vec<&(&Patch64OptionState, Vec<&Patch64OptionState>)> =
            groups.iter().filter(|(state, _)| state.value != 0).collect();
        let mut toggled = None;
        crate::motion::reveal(ui, "patch64-parts-toggles", !ticked.is_empty(), |ui| {
            ui.add_space(2.0);
            deco::centered_row(ui, "patch64-parts-toggles", |ui| {
                for (state, parts) in &ticked {
                    let caption = parts_caption(&state.option.title, parts);
                    let open = self.patch64_parts_open.contains(&state.option.key);
                    if deco::detail_toggle(ui, &caption, open)
                        .tip(PATCH64_PARTS_TIP)
                        .clicked()
                    {
                        toggled = Some(state.option.key.clone());
                    }
                    ui.add_space(6.0);
                }
            });
        });
        if let Some(key) = toggled
            && !self.patch64_parts_open.remove(&key)
        {
            self.patch64_parts_open.insert(key);
        }
        let mut part_set = None;
        for (state, parts) in &groups {
            let key = &state.option.key;
            let shown = state.value != 0 && self.patch64_parts_open.contains(key);
            crate::motion::reveal(ui, &format!("patch64-parts-{key}"), shown, |ui| {
                ui.add_space(4.0);
                // A column on the centre line, under the toggle that opened it, its rows
                // aligned on their left as in the full list.
                deco::centered_row(ui, &format!("patch64-parts-{key}"), |ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Parts of {}", state.option.title))
                                .small()
                                .color(theme::GOLD_BRIGHT),
                        );
                        if parts.iter().all(|part| part.value == 0) {
                            ui.label(
                                egui::RichText::new(format!(
                                    "None of these is on yet, so {} changes nothing. Tick the \
                                     ones you want.",
                                    state.option.title
                                ))
                                .small()
                                .color(theme::PARCHMENT),
                            );
                        }
                        for part in parts {
                            if let Some(value) = option_row(ui, part, editable) {
                                part_set = Some(((*part).clone(), value));
                            }
                        }
                    });
                });
            });
        }
        // Ticked, its parts open under it at once; unticked, they go, keeping their values.
        if let Some((option, value)) = &set {
            if *value != 0 {
                self.patch64_parts_open.insert(option.key.clone());
            } else {
                self.patch64_parts_open.remove(&option.key);
            }
        }
        let written = set.or(part_set.map(|(state, value)| (state.option, value)));
        if let (Some((option, value)), Ok(folders)) = (written, &self.resolved) {
            let written = self
                .core
                .set_patch64_option(folders, &option, value)
                .map(|line| vec![line]);
            self.patch64_options_written(written);
        }
        show_all
    }

    /// After a write into `VP64Options.ini`: what was written goes in the log, a failure on
    /// the page, and the values are read again so every place showing them agrees.
    fn patch64_options_written(&mut self, written: Result<Vec<String>, civ5vp_core::InstallError>) {
        match written {
            Ok(lines) => lines.iter().for_each(|line| crate::log_detail(line)),
            Err(error) => {
                crate::log_detail(&error.log_detail());
                self.launch_note = Some((error.user_message(), true));
            }
        }
        if let (
            Patch64Options::Ready {
                tree, values, read, ..
            },
            Ok(folders),
        ) = (&mut self.patch64_options, &self.resolved)
        {
            *values = self.core.patch64_option_values(folders, tree);
            *read = Instant::now();
        }
    }

    /// The options of `release`, its tree read once on a thread and the values of
    /// `VP64Options.ini` read again every few seconds, into [`Self::patch64_options`].
    pub(super) fn load_patch64_options(&mut self, ctx: &egui::Context, release: &Patch64Release) {
        // The tree once per release, on a thread. A release with a `vp64-package.json` came with
        // its options; for one without, this is a read after an install, as the patch's installer
        // is in the App Data Store then, and before one the download the install would make,
        // made early and kept for it.
        let current = match &self.patch64_options {
            Patch64Options::Loading { label, vp_release, .. }
            | Patch64Options::Ready { label, vp_release, .. } => {
                *label == release.label && *vp_release == release.vp_release
            }
            _ => false,
        };
        if !current
            && !matches!(self.patch64_options, Patch64Options::Failed(_))
        {
            let (sender, receiver) = channel();
            let core = Arc::clone(&self.core);
            let asked = release.clone();
            std::thread::spawn(move || {
                let tree = core
                    .patch64_option_tree(&asked, &ProgressReporter::silent())
                    .map_err(|error| {
                        crate::log_detail(&error.log_detail());
                        error.user_message()
                    });
                let _ = sender.send(tree);
            });
            self.patch64_options = Patch64Options::Loading {
                label: release.label.clone(),
                vp_release: release.vp_release.clone(),
                receiver,
            };
        }
        if let Patch64Options::Loading { label, vp_release, receiver } = &self.patch64_options {
            match receiver.try_recv() {
                Ok(Ok(tree)) => {
                    let values = match &self.resolved {
                        Ok(folders) => self.core.patch64_option_values(folders, &tree),
                        Err(_) => Vec::new(),
                    };
                    self.patch64_options = Patch64Options::Ready {
                        label: label.clone(),
                        vp_release: vp_release.clone(),
                        tree,
                        values,
                        read: Instant::now(),
                    };
                }
                Ok(Err(message)) => self.patch64_options = Patch64Options::Failed(message),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                Err(TryRecvError::Disconnected) => {
                    self.patch64_options =
                        Patch64Options::Failed("Could not read the patch options.".to_owned());
                }
            }
        }
        // The file is the truth - the player may edit it, the patch writes it - so it is read
        // again every few seconds.
        if let (
            Patch64Options::Ready {
                tree, values, read, ..
            },
            Ok(folders),
        ) = (&mut self.patch64_options, &self.resolved)
            && read.elapsed() >= GAME_POLL
        {
            *values = self.core.patch64_option_values(folders, tree);
            *read = Instant::now();
        }
    }

    /// `pending`: `installed` is not in the game yet - it goes in with the next install.
    fn patch64_options_body(
        &mut self,
        ui: &mut egui::Ui,
        installed: &Patch64Release,
        pending: bool,
    ) {
        self.load_patch64_options(ui.ctx(), installed);
        let sections = match &self.patch64_options {
            Patch64Options::NotAsked | Patch64Options::Loading { .. } => {
                ui.label(
                    egui::RichText::new("Reading the patch options…")
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
                return;
            }
            Patch64Options::Failed(message) => {
                ui.label(
                    egui::RichText::new(message.as_str())
                        .small()
                        .color(theme::EMBER),
                );
                return;
            }
            Patch64Options::Ready { values, .. } if values.is_empty() => {
                ui.label(
                    egui::RichText::new(
                        "This release of the patch does not list its options. They are in \
                         VP64Options.ini, in the Civilization 5 Documents folder.",
                    )
                    .small()
                    .color(theme::PARCHMENT_DIM),
                );
                return;
            }
            Patch64Options::Ready { values, .. } => values.clone(),
        };
        let editable = self.patch64_options_editable(installed);
        let locked_by_the_game = self.game_running && !editable;
        ui.label(
            egui::RichText::new(if locked_by_the_game {
                "The patch reads these at every game start. Close the game to change them."
            } else if self.game_running {
                "The game is running and takes changes made here, except where an option says \
                 otherwise. They are kept in VP64Options.ini, in the Civilization 5 Documents \
                 folder."
            } else if pending {
                "The patch is not installed yet. Options you leave alone show what the install \
                 will set. Changes made here are kept in VP64Options.ini, in the Civilization 5 \
                 Documents folder, and the patch reads them once it is installed."
            } else {
                "The patch reads these at every game start, from VP64Options.ini in the \
                 Civilization 5 Documents folder."
            })
            .small()
            .color(theme::PARCHMENT_DIM),
        );
        let preset = installed
            .package
            .as_ref()
            .and_then(|package| preset_row(ui, &package.presets, &sections, editable))
            .cloned();
        let mut set: Option<(Patch64OptionState, i32)> = None;
        for section in &sections {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(section.section.as_str()).color(theme::GOLD_BRIGHT));
            for state in &section.options {
                if let Some(value) = option_row(ui, state, editable) {
                    set = Some((state.clone(), value));
                }
            }
        }
        // Every option back to what this release ships it with (owner, 2026-12-01).
        ui.add_space(6.0);
        let as_shipped = sections
            .iter()
            .flat_map(|section| &section.options)
            .all(Patch64OptionState::is_as_shipped);
        let reset = deco::button(
            ui,
            editable && !as_shipped,
            egui::Button::new(PATCH64_RESET_OPTIONS),
        )
        .tip(if as_shipped {
            "Every option is at its default."
        } else if locked_by_the_game {
            "Close the game to change them."
        } else {
            "Sets every option back to its default."
        })
        .clicked();
        let done = match (&self.resolved, &self.patch64_options) {
            (Ok(folders), _) if set.is_some() => set.map(|(state, value)| {
                self.core
                    .set_patch64_option(folders, &state.option, value)
                    .map(|line| vec![line])
            }),
            (Ok(folders), Patch64Options::Ready { tree, .. }) if reset => {
                Some(self.core.reset_patch64_options(folders, tree))
            }
            (Ok(folders), Patch64Options::Ready { tree, .. }) => preset
                .map(|preset| self.core.set_patch64_preset(folders, tree, &preset)),
            _ => None,
        };
        if let Some(done) = done {
            self.patch64_options_written(done);
        }
    }
}

/// The release's presets, one button each: the one pressed. How many there are and what they say
/// is the release's; without any there is no row.
fn preset_row<'a>(
    ui: &mut egui::Ui,
    presets: &'a [Patch64Preset],
    sections: &[Patch64OptionSection],
    editable: bool,
) -> Option<&'a Patch64Preset> {
    if presets.is_empty() {
        return None;
    }
    let mut pressed = None;
    ui.add_space(4.0);
    ui.label(egui::RichText::new(PATCH64_PRESETS).color(theme::GOLD_BRIGHT));
    ui.horizontal_wrapped(|ui| {
        for preset in presets {
            let changes = preset.changes(sections).len();
            let clicked = deco::button(
                ui,
                editable && changes > 0,
                egui::Button::new(preset.title.as_str()),
            )
            .tip(format!("{}\n\n{}", preset.help, preset_effect(changes)))
            .clicked();
            if clicked {
                pressed = Some(preset);
            }
        }
    });
    pressed
}

/// What pressing a preset would do now, in its tip.
fn preset_effect(changes: usize) -> String {
    match changes {
        0 => "Every option it sets is already so.".to_owned(),
        1 => "It changes 1 option below. Each can still be set on its own afterwards.".to_owned(),
        _ => format!(
            "It changes {changes} options below. Each can still be set on its own afterwards."
        ),
    }
}

/// One option's row: its new value when the player changed it.
fn option_row(ui: &mut egui::Ui, state: &Patch64OptionState, editable: bool) -> Option<i32> {
    let option = &state.option;
    // The switch's own options are the switch's: shown as they stand, lit, and left alone - a
    // greyed box would look off when it is on.
    if option.locked {
        ui.horizontal(|ui| {
            ui.add_space(18.0 * f32::from(option.depth.saturating_sub(1)));
            let mut on = state.value != 0;
            deco::checkbox(ui, &mut on, &option.title).tip(format!(
                "{} It follows the patch: it is on while the patch is on.",

                option.help
            ));
        });
        return None;
    }
    let enabled = editable && state.in_effect;
    let mut changed = None;
    ui.horizontal(|ui| {
        ui.add_space(18.0 * f32::from(option.depth.saturating_sub(1)));
        ui.add_enabled_ui(enabled, |ui| match &option.kind {
            Patch64OptionKind::Switch | Patch64OptionKind::Text { .. } => {
                let mut on = state.value != 0;
                if deco::checkbox(ui, &mut on, &option.title)
                    .tip(option.help.as_str())
                    .changed()
                {
                    changed = Some(i32::from(on));
                }
            }
            Patch64OptionKind::Choice(choices) => {
                ui.label(egui::RichText::new(option.title.as_str()))
                    .tip(option.help.as_str());
                let current = choices
                    .iter()
                    .find(|choice| (choice.low..=choice.high).contains(&state.value));
                let selected = match current {
                    Some(choice) if choice.low == choice.high => choice.caption.clone(),
                    Some(_) => format!("{}", state.value),
                    None => format!("{}", state.value),
                };
                let mut picked = state.value;
                egui::ComboBox::from_id_salt(("patch64-option", option.key.as_str()))
                    .selected_text(truncate(&selected, 48))
                    .show_ui(ui, |ui| {
                        for choice in choices {
                            let value = if (choice.low..=choice.high).contains(&state.value) {
                                state.value
                            } else {
                                first_of(choice, option.offer)
                            };
                            ui.selectable_value(&mut picked, value, choice.caption.as_str());
                        }
                    })
                    .response
                    .tip(option.help.as_str());
                // A range ("0 to 128 = ...") takes its number here.
                if let Some(range) = choices.iter().find(|choice| {
                    choice.low != choice.high && (choice.low..=choice.high).contains(&picked)
                }) {
                    ui.add(egui::DragValue::new(&mut picked).range(range.low..=range.high));
                }
                if picked != state.value {
                    changed = Some(picked);
                }
            }
        });
    });
    changed
}

/// What the release on offer says about itself.
fn about_the_patch(offer: &Patch64Offer) -> Option<String> {
    offer.release()?.package.as_ref()?.about.clone()
}

/// The value a pick of `choice` begins with: the one the patch offers, where that is in it.
fn first_of(choice: &civ5vp_core::Patch64ValueChoice, offer: Option<i32>) -> i32 {
    offer
        .filter(|offer| (choice.low..=choice.high).contains(offer))
        .unwrap_or(choice.low)
}

/// The options under the main switch `key`: every option whose chain of needs reaches it.
fn parts_of<'a>(extras: &'a [Patch64OptionState], key: &str) -> Vec<&'a Patch64OptionState> {
    extras
        .iter()
        .filter(|state| {
            let mut needs = state.option.needs.as_deref();
            // At most as deep as there are options: a loop in the patch's tree cannot hang it.
            for _ in 0..extras.len() {
                match needs {
                    Some(needed) if needed == key => return true,
                    Some(needed) => {
                        needs = extras
                            .iter()
                            .find(|other| other.option.key == needed)
                            .and_then(|other| other.option.needs.as_deref());
                    }
                    None => return false,
                }
            }
            false
        })
        .collect()
}

/// A main switch's toggle: its name and how many of its parts are on.
fn parts_caption(title: &str, parts: &[&Patch64OptionState]) -> String {
    let on = parts.iter().filter(|part| part.value != 0).count();
    format!("{title}: {on} of {} on", parts.len())
}

fn truncate(text: &str, at: usize) -> String {
    if text.chars().count() <= at {
        text.to_owned()
    } else {
        format!("{}…", text.chars().take(at).collect::<String>())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::app::Screen;

    /// A release's description with one option of each sort, and `presets` in it.
    fn package_with(presets: &str) -> Arc<civ5vp_core::Patch64Package> {
        use civ5vp_core::SourceProvider as _;
        let sha = "ab".repeat(32);
        let files: Vec<String> = [
            "CvGameCore_Expansion2.dll",
            "vp64helper.exe",
            "vpproxy.ini",
            "VP64\\\\manifest.json",
        ]
        .iter()
        .map(|path| {
            let zip = path.replace("\\\\", "/");
            format!(
                r#"{{"zip": "payload/{zip}", "root": "cpdir", "path": "{path}", "sha256": "{sha}"}}"#
            )
        })
        .collect();
        let text = format!(
            r#"{{
              "format": 1, "needs_reader": 1,
              "release": {{"label": "0.9", "vp_release": "Release-5.2"}},
              "requires": {{"exe_builds": [
                {{"steam_build": "1", "time_date_stamp": 1, "size_of_image": 1}}]}},
              "packages": [{{"variant": "std", "asset": "a.zip", "size": 1, "sha256": "{sha}",
                "x86_dlls": ["{sha}"], "x86_dll_kept_as": "CvGameCore_Expansion2_x86.dll",
                "replaces": "CvGameCore_Expansion2.dll", "files": [{files}]}}],
              "switch": {{
                "config_ini": {{"section": "DisableSystems", "former": [], "stock_off": [],
                  "on": {{"Decal": "1"}}}},
                "vp64options_ini": {{"section": "Renderer", "on": {{"ServerRenderer": 1}}}},
                "vpproxy_ini": {{"on": ["mode=on"], "off": ["mode=off"]}}}},
              "options": [
                {{"section": "Extras", "key": "Lamps", "title": "Lamps", "help": "h",
                  "kind": "bool", "default": 0, "shipped": 0, "min": 0, "max": 1}},
                {{"section": "Extras", "key": "Rings", "title": "Rings", "help": "h",
                  "kind": "int", "default": 4, "shipped": 4, "min": 0, "max": 128}}],
              "presets": {presets}
            }}"#,
            files = files.join(", ")
        );
        let nowhere = std::env::temp_dir().join("civ5vp-no-such-folder");
        civ5vp_sources::InstallationSources::new(
            civ5vp_sources::UpstreamCache::new(nowhere.clone(), "none"),
            civ5vp_sources::LuaJitCache::new(nowhere),
        )
        .read_patch64_package(&text)
        .expect("the test's own description reads")
    }

    /// The presets on the page are the ones the release's description lists: with a fourth in
    /// the file there are four buttons, and the fourth sets its values.
    #[test]
    fn a_fourth_preset_in_the_file_is_a_fourth_button_that_sets_its_values() {
        use egui_kittest::kittest::{NodeT as _, Queryable as _};
        let preset = |id: &str, title: &str, lamps: i32, rings: i32| {
            format!(
                r#"{{"id": "{id}", "title": "{title}", "help": "What {title} does.",
                  "values": {{"Lamps": {lamps}, "Rings": {rings}}}}}"#
            )
        };
        let mut presets = vec![
            preset("plain", "Plain", 0, 4),
            preset("dusk", "Dusk", 1, 8),
            preset("night", "Night", 1, 128),
        ];
        let shown = |presets: &[String], press: Option<&str>| {
            let game = tempfile::tempdir().unwrap();
            for folder in ["documents/MODS", "documents/Text", "game/Assets/DLC"] {
                std::fs::create_dir_all(game.path().join(folder)).unwrap();
            }
            let mut app = InstallerApp::preview(Screen::Patch64Options);
            app.resolved = Ok(civ5vp_core::GameFolders {
                mods: game.path().join("documents/MODS"),
                dlc: game.path().join("game/Assets/DLC"),
                text: game.path().join("documents/Text"),
                game_root: game.path().join("game"),
            });
            let mut release = crate::placeholder::fixture_patch64_catalog().releases()[0].clone();
            release.label = "0.9".to_owned();
            release.package = Some(package_with(&format!("[{}]", presets.join(", "))));
            app.patch64 = civ5vp_core::Patch64Choice::ThirtyTwoBit;
            app.patch64_installed_stated = Some(release);
            app.patch64_options = Patch64Options::NotAsked;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::Vec2::new(900.0, 2400.0))
                .build_ui_state(|ui, app: &mut InstallerApp| app.show(ui), app);
            let deadline = Instant::now() + Duration::from_secs(20);
            while harness.query_by_label("Lamps").is_none() {
                assert!(Instant::now() < deadline, "the options never came");
                std::thread::sleep(Duration::from_millis(20));
                harness.step();
            }
            let titles = ["Plain", "Dusk", "Night", "Aurora"];
            let there: Vec<&str> = titles
                .into_iter()
                .filter(|title| harness.query_by_label(title).is_some())
                .collect();
            assert_eq!(harness.query_by_label(PATCH64_PRESETS).is_some(), !presets.is_empty());
            if let Some(title) = press {
                harness.get_by_label(title).click_accesskit();
                harness.step();
                harness.step();
                assert!(
                    harness.get_by_label(title).accesskit_node().is_disabled(),
                    "nothing left for it to change"
                );
            }
            let written = std::fs::read_to_string(game.path().join("documents/VP64Options.ini"));
            (there, written.unwrap_or_default())
        };
        let (there, written) = shown(&[], None);
        assert!(there.is_empty() && written.is_empty(), "{there:?} {written}");
        assert_eq!(shown(&presets, None).0, ["Plain", "Dusk", "Night"]);
        presets.push(preset("aurora", "Aurora", 1, 77));
        let (there, written) = shown(&presets, Some("Aurora"));
        assert_eq!(there, ["Plain", "Dusk", "Night", "Aurora"]);
        assert!(written.contains("Lamps = 1\r\n"), "{written}");
        assert!(written.contains("Rings = 77\r\n"), "{written}");
    }

    #[test]
    fn the_64_bit_choice_says_what_the_release_says_about_itself() {
        let mut release = crate::placeholder::fixture_patch64_catalog().releases()[0].clone();
        assert_eq!(about_the_patch(&Patch64Offer::Offered(release.clone())), None);
        release.package = Some(Arc::new(civ5vp_core::Patch64Package {
            about: Some("Made of tin.".to_owned()),
            ..civ5vp_core::Patch64Package::default()
        }));
        assert_eq!(
            about_the_patch(&Patch64Offer::Offered(release)).as_deref(),
            Some("Made of tin.")
        );
        assert_eq!(about_the_patch(&Patch64Offer::NotKnownYet), None);
    }

    #[test]
    fn a_range_begins_with_the_value_the_patch_offers() {
        let range = civ5vp_core::Patch64ValueChoice {
            low: 1,
            high: 20,
            caption: String::new(),
        };
        assert_eq!(first_of(&range, Some(3)), 3);
        assert_eq!(first_of(&range, Some(0)), 1, "for another line of the option");
        assert_eq!(first_of(&range, None), 1);
    }

    /// One label of the patch can be made for two Vox Populi versions, each with options of its
    /// own: those of the other are not shown for it.
    #[test]
    fn the_options_are_read_again_for_the_same_label_of_another_version() {
        let mut app = InstallerApp::preview(Screen::Patch64Options);
        let ctx = egui::Context::default();
        let mut release = crate::placeholder::fixture_patch64_catalog().releases()[0].clone();
        release.package = Some(package_with("[]"));
        app.load_patch64_options(&ctx, &release);
        assert!(matches!(app.patch64_options, Patch64Options::Ready { .. }), "read already");
        release.vp_release = "Release-1.0".to_owned();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.load_patch64_options(&ctx, &release);
            match &app.patch64_options {
                Patch64Options::Ready { vp_release, .. } => {
                    assert_eq!(*vp_release, "Release-1.0");
                    break;
                }
                Patch64Options::Loading { .. } if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => panic!("the options are not read"),
            }
        }
    }

    /// While the game runs the options are greyed, except those of a release that takes changes
    /// then, and only where it is the one in the running game (ADR-0050).
    #[test]
    fn a_running_game_takes_options_only_where_its_release_says_so() {
        let mut app = InstallerApp::preview(Screen::Patch64Options);
        let releases = crate::placeholder::fixture_patch64_catalog();
        let old = releases.releases()[0].clone();
        let mut live = old.clone();
        live.package = Some(Arc::new(civ5vp_core::Patch64Package {
            options_live: true,
            ..civ5vp_core::Patch64Package::default()
        }));
        let mut other = live.clone();
        other.label = "another".to_owned();
        app.patch64_installed = Some((
            Some(live.clone()),
            Instant::now() + Duration::from_secs(3600),
        ));
        for release in [&old, &live, &other] {
            assert!(app.patch64_options_editable(release), "no game running");
        }
        app.game_running = true;
        assert!(app.patch64_options_editable(&live));
        assert!(!app.patch64_options_editable(&old));
        assert!(!app.patch64_options_editable(&other));
    }
}
