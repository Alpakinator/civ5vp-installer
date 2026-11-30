//! The Menu Entry on the page (ADR-0026): one button that puts the installer in the player's
//! app menu - the Start menu on Windows - and one that takes it out. What is written, and
//! whether it may be, is the Core's; this draws it.

use std::path::PathBuf;

use civ5vp_core::{MenuEntryState, MenuPlaces};

use super::InstallerApp;
use crate::deco::Tip as _;
use crate::{deco, theme};

/// Where the Menu Entry goes on this machine and which file the installer is running from,
/// with what the last button said.
pub struct MenuEntry {
    places: MenuPlaces,
    running: PathBuf,
    /// What the last button said, and whether it went wrong.
    note: Option<(String, bool)>,
}

impl MenuEntry {
    pub fn new(places: MenuPlaces, running: PathBuf) -> Self {
        Self {
            places,
            running,
            note: None,
        }
    }
}

/// The button that adds the entry: "Add to the app menu", "Add to the Start menu".
pub fn add_caption(menu: &str) -> String {
    format!("Add to the {menu}")
}

/// The button that takes it out.
pub fn remove_caption(menu: &str) -> String {
    format!("Remove from the {menu}")
}

impl InstallerApp {
    /// Whether the installer could be put in the menu and is not there yet: when the
    /// first-run notice offers it.
    pub(super) fn menu_entry_is_on_offer(&self) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|menu| menu.places.state() == MenuEntryState::Absent)
    }

    /// The Menu Entry's line: the button for how it stands, and what the last one said.
    /// Nothing where there is no menu to add to. With `with_no`, the first-run notice's, a
    /// "Nah" stands beside the button that adds it; returns whether that was pressed.
    pub(super) fn menu_entry_row(&mut self, ui: &mut egui::Ui, with_no: bool) -> bool {
        let Some(menu) = &self.menu else {
            return false;
        };
        let name = menu.places.menu_name();
        let state = menu.places.state();
        let mut pressed = false;
        let mut declined = false;
        ui.horizontal_wrapped(|ui| match state {
            MenuEntryState::Absent => {
                pressed = deco::button(ui, true, egui::Button::new(add_caption(name)))
                    .tip(format!(
                        "Keeps a copy of the installer in the data folder of the installer and puts it in your \
                         {name}, with its icon. After that you can delete the file you \
                         downloaded - but first open the installer from the {name} once, to \
                         check that it works."
                    ))
                    .clicked();
                if with_no {
                    declined =
                        deco::button(ui, true, egui::Button::new(super::about::NOTICE_MENU_NO))
                            .tip(format!(
                                "Adds nothing and stops asking. If you change your mind, \
                                 \"{}\" is under More options.",
                                add_caption(name)
                            ))
                            .clicked();
                }
            }
            MenuEntryState::Present => {
                ui.label(
                    egui::RichText::new(format!("The installer is in your {name}."))
                        .small()
                        .color(theme::PARCHMENT_DIM),
                );
                pressed = deco::button(ui, true, egui::Button::new(remove_caption(name)))
                    .tip(format!(
                        "Takes the installer out of your {name} and deletes the kept copy. \
                         To open it after that you need the file you downloaded, or to \
                         download it again."
                    ))
                    .clicked();
            }
            MenuEntryState::Foreign => {
                deco::button(ui, false, egui::Button::new(add_caption(name))).tip(format!(
                    "Your {name} already has an entry for the installer that was made \
                     another way. It is left as it is."
                ));
            }
        });
        if pressed {
            self.menu_entry_pressed(state);
        }
        if let Some((note, failed)) = self.menu.as_ref().and_then(|menu| menu.note.as_ref()) {
            ui.label(egui::RichText::new(note).small().color(if *failed {
                theme::EMBER
            } else {
                theme::LAUREL
            }));
        }
        declined
    }

    fn menu_entry_pressed(&mut self, state: MenuEntryState) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        let name = menu.places.menu_name();
        let result = match state {
            MenuEntryState::Absent => civ5vp_core::add_menu_entry(
                &menu.places,
                &menu.running,
                crate::update::CURRENT_VERSION,
            )
            .map(|()| {
                format!(
                    "Added. Open the installer from your {name} once to check that it works; \
                     after that the file you downloaded can go."
                )
            }),
            MenuEntryState::Present => {
                civ5vp_core::remove_menu_entry(&menu.places).map(|copy_gone| {
                    if copy_gone {
                        format!("Removed from your {name}.")
                    } else {
                        format!(
                            "Removed from your {name}. The kept copy is the one running now \
                             and stays until you delete it: {}",
                            menu.places.kept_copy().display()
                        )
                    }
                })
            }
            MenuEntryState::Foreign => return,
        };
        menu.note = Some(match result {
            Ok(said) => {
                self.activity.push(format!("Menu: {said}"));
                (said, false)
            }
            Err(error) => {
                let message = error.user_message();
                crate::log_detail(&format!("menu entry: {message}"));
                (message, true)
            }
        });
    }
}
