//! What the installer says of itself: the notice a player reads once before anything else,
//! the question asked once before build tools are downloaded, and "About and licences" at
//! the foot of the page.
//!
//! No page a player must agree to (owner, 2026-11-30). A must-accept licence page is how a
//! commercial program makes a contract; this is free software, whose licence asks nothing
//! of someone who only runs it, and neither Vox Populi's licence nor the 64-bit patch's
//! asks an installer to show theirs. What a player is owed is said plainly and shortly, once:
//! that this is a fan project, what it changes, that it comes without warranty. The one place
//! a click means something is the build tools: Microsoft's files come under Microsoft's
//! terms, and downloading them is accepting those on the player's behalf.

use std::sync::OnceLock;

use super::InstallerApp;
use crate::deco::{LinkEmblem, LinkMark, Tip as _};
use crate::{deco, theme};

pub const NOTICE_CAPTION: &str = "Before you start";
/// The owner's wording (2026-11-30): the notice is short and should not be solemn - in words
/// a player with little English knows ("shoo shoo" was the first idea).
pub const NOTICE_OK: &str = "OK, now go away";
/// The no to the notice's offer of a place in the app menu: the owner's word (2026-11-30).
pub const NOTICE_MENU_NO: &str = "Nah";
pub const ABOUT_CAPTION: &str = "About and licences";
/// The installer's own repository, first in About.
pub const INSTALLER_GITHUB_LABEL: &str = "Vox Populi Launcher on GitHub";
pub const LIBRARIES_CAPTION: &str = "Library licences";
pub const LUAJIT_LICENCE_CAPTION: &str = "Licences of LuaJIT and musl";
/// LuaJIT's licence, when this build carries its engine (`civ5vp_toolchain::luajit::released`).
const CARRIED_LUAJIT: &str = civ5vp_toolchain::luajit::released::NOTICE;
/// The licence of musl, whose maths functions are in the engine
/// (`civ5vp_toolchain::luajit::detmath`).
const MUSL_LICENCE: &str = civ5vp_toolchain::luajit::detmath::MUSL_COPYRIGHT;
const MUSL_INTRODUCTION: &str = "The maths functions in the engine come from musl, under this \
                                 licence:";
pub const BUILD_TOOLS_AGREE: &str = "Download the tools and install";
pub const BUILD_TOOLS_DECLINE: &str = "Not now";

/// The first-run notice, a paragraph a line.
const NOTICE: [&str; 3] = [
    "This installer is a fan project. It is not made or endorsed by Firaxis Games or 2K. Vox \
     Populi and the 64-bit patch belong to their authors.",
    "It changes files in the Civilization V game folder and Documents folder. On Linux, \
     setting up Proton also changes the launch options in Steam. Press 'Uninstall' under \
     'More options' to remove what it installed, and 'Undo' under 'Linux: set up Proton' to \
     remove the Proton setup.",
    "It is free software under the Apache-2.0 licence and comes without warranty. What it \
     installs comes under other licences: open 'About and licences' at the bottom of the page.",
];

/// The offer of a Menu Entry under the notice, where there is a menu to add to.
/// An offer, said as one: what the button is for, and nothing about what the player will or
/// should do (owner, 2026-11-30: the first wording pressed itself on the player).
const NOTICE_MENU: &str = "To find the installer again later:";

/// What is asked before the first download of build tools.
const BUILD_TOOLS_QUESTION: &str = "This install compiles code, so it first downloads build \
     tools: the LLVM compiler, and the Windows SDK and Visual C++ files from Microsoft. \
     Downloading them means accepting the licence terms of Microsoft. The tools stay with \
     the installer and are used only to compile.";

/// The libraries' licences (`scripts/third-party-licenses.py`): a first line recording the
/// Cargo.lock they were written for, then the text shown.
const LIBRARIES: &str = include_str!("../../../../assets/THIRD-PARTY-LICENSES.txt");

/// How tall the libraries' licences stand at the least; they scroll within their box.
const LIBRARIES_HEIGHT: f32 = 280.0;

/// What of the window's height is not the libraries' licences' when the page is scrolled to
/// its foot: the top bar above them, and below them the rims of the two folds they are in.
const AROUND_LIBRARIES: f32 = deco::TOP_BAR + deco::BELOW_TOP_BAR + 64.0;

/// What the player has been told and asked, and what of this part of the page is open.
#[derive(Default)]
pub(super) struct Notices {
    /// The first-run notice was read (`Settings::notice_read`).
    pub read: bool,
    /// The build tools' download was agreed to (`Settings::build_tools_agreed`).
    pub build_tools_agreed: bool,
    /// The notice's offer of a place in the app menu was turned down
    /// (`Settings::menu_offer_declined`).
    pub menu_offer_declined: bool,
    /// The question about the build tools is on the card, waiting for an answer.
    pub asking_about_build_tools: bool,
    about_open: bool,
    libraries_open: bool,
    luajit_licence_open: bool,
}

impl Notices {
    pub fn remembered(startup: &civ5vp_core::Startup) -> Self {
        Self {
            read: startup.notice_read,
            build_tools_agreed: startup.build_tools_agreed,
            menu_offer_declined: startup.menu_offer_declined,
            ..Self::default()
        }
    }

    /// Nothing left to say or ask: a preview's, and a test's that is about something else.
    pub fn settled() -> Self {
        Self {
            read: true,
            build_tools_agreed: true,
            ..Self::default()
        }
    }
}

impl InstallerApp {
    /// The first-run notice, until its OK is pressed. Returns whether it was drawn.
    pub(super) fn first_notice(&mut self, ui: &mut egui::Ui) -> bool {
        if self.notices.read {
            return false;
        }
        let ok = deco::panel(ui, Some(NOTICE_CAPTION), |ui| {
            for paragraph in NOTICE {
                ui.label(paragraph);
                ui.add_space(4.0);
            }
            let ok = deco::button(ui, true, egui::Button::new(NOTICE_OK)).clicked();
            // It is opened every time the player plays: offered a place in the menu here,
            // where a new player reads, as well as under More options.
            // "Nah" puts the offer away for good and adds nothing; the button under More
            // options stays for a change of mind.
            let mut declined = false;
            if self.menu_entry_is_on_offer() && !self.notices.menu_offer_declined {
                ui.add_space(6.0);
                ui.label(NOTICE_MENU);
                ui.add_space(2.0);
                declined = self.menu_entry_row(ui, true);
            }
            (ok, declined)
        });
        let (ok, declined) = ok;
        if ok || declined {
            self.notices.read |= ok;
            self.notices.menu_offer_declined |= declined;
            self.remember();
        }
        true
    }

    /// Whether an install now would download build tools nobody has agreed to yet: it
    /// compiles, the tools are not here, and the question was never answered yes.
    pub(super) fn build_tools_need_agreeing(&self) -> bool {
        !self.notices.build_tools_agreed
            && self.build_tools_note().is_some()
    }

    /// What an install now would download to compile with, when it compiles and the tools are
    /// not here: the 32-bit DLL's and LuaJIT's, or the 64-bit DLL's for mods that change it.
    pub(super) fn build_tools_note(&self) -> Option<&str> {
        let configuration = self.configuration();
        if self.first_run_note.is_some() && self.core.needs_the_toolchain(&configuration) {
            return self.first_run_note.as_deref();
        }
        self.patch64_first_run_note.as_deref().filter(|_| {
            self.extra_mods_scan
                .dll_mods()
                .iter()
                .any(|folder| configuration.extra_mods.iter().any(|ticked| ticked == folder))
        })
    }

    /// The question about the build tools, under the main button, once an install was asked
    /// for that needs them. Yes is remembered and starts the install; no puts it away.
    pub(super) fn build_tools_question(&mut self, ui: &mut egui::Ui) {
        if !self.notices.asking_about_build_tools {
            return;
        }
        if !self.build_tools_need_agreeing() || self.busy() {
            // The choices changed under it, or the tools arrived another way.
            self.notices.asking_about_build_tools = false;
            return;
        }
        ui.add_space(4.0);
        deco::centered_note(
            ui,
            egui::RichText::new(BUILD_TOOLS_QUESTION).color(theme::GOLD_BRIGHT),
        );
        ui.add_space(4.0);
        let mut answer = None;
        deco::centered_row(ui, "build-tools-question", |ui| {
            if deco::button(ui, true, egui::Button::new(BUILD_TOOLS_AGREE)).clicked() {
                answer = Some(true);
            }
            if deco::button(ui, true, egui::Button::new(BUILD_TOOLS_DECLINE)).clicked() {
                answer = Some(false);
            }
        });
        match answer {
            Some(true) => {
                self.notices.build_tools_agreed = true;
                self.notices.asking_about_build_tools = false;
                self.remember();
                self.start_install();
            }
            Some(false) => self.notices.asking_about_build_tools = false,
            None => {}
        }
    }

    /// "About and licences", the last fold of the page.
    pub(super) fn about_section(&mut self, ui: &mut egui::Ui) {
        let mut open = self.notices.about_open;
        let mut libraries_open = self.notices.libraries_open;
        let mut luajit_licence_open = self.notices.luajit_licence_open;
        deco::fold(ui, ABOUT_CAPTION, &mut open, |ui| {
            let small = |text: &str| egui::RichText::new(text).small();
            // First, as the community's places are in the top bar: the installer's own.
            let card = deco::link_card(
                ui,
                INSTALLER_GITHUB_LABEL,
                LinkEmblem {
                    mark: LinkMark::GitHub,
                    letters: None,
                },
            )
            .tip(crate::update::REPOSITORY_URL);
            if card.clicked() {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(crate::update::REPOSITORY_URL));
            }
            ui.add_space(4.0);
            ui.label(format!(
                "Vox Populi Launcher v{}",
                crate::update::CURRENT_VERSION
            ));
            // Whether this is the newest, as far as it could be asked: said either way, and
            // "could not ask" never as "the newest" (ADR-0030).
            if self.self_update.is_some() {
                use crate::update::Latest;
                let said = match &self.installer_latest {
                    _ if self.installer_updated.is_some() => None,
                    Some(Latest::Newest) => Some("This is the newest version.".to_owned()),
                    Some(Latest::Newer { tag }) => Some(format!("{tag} is newer.")),
                    Some(Latest::NotReady { tag }) => Some(format!(
                        "{tag} is on its way: the download for this system is not ready yet."
                    )),
                    Some(Latest::Unknown { .. }) => Some(
                        "Could not check for a newer version: GitHub was not reached."
                            .to_owned(),
                    ),
                    None => Some("Checking for a newer version…".to_owned()),
                };
                if let Some(said) = said {
                    ui.horizontal(|ui| {
                        ui.label(small(&said));
                        if matches!(self.installer_latest, Some(Latest::Unknown { .. }))
                            && deco::button(
                                ui,
                                true,
                                egui::Button::new(small(crate::app::ASK_AGAIN)),
                            )
                            .clicked()
                        {
                            self.installer_latest = None;
                            self.installer_asking = super::Background::default();
                        }
                    });
                }
            }
            ui.label(small(
                "This is free software under the Apache-2.0 licence, with no warranty of any \
                 kind. It is a fan project, not made or endorsed by Firaxis Games or 2K, the \
                 makers of Sid Meier's Civilization V. The game art on this page is read from \
                 your copy of the game; none of it comes with the installer.",
            ));
            ui.add_space(6.0);
            ui.label(egui::RichText::new("What it installs").color(theme::GOLD_BRIGHT));
            for line in [
                "Vox Populi and the Community Patch are GPL-3.0, by the Vox Populi team. They \
                 are downloaded from their repository when you install.",
                "The 64-bit patch (VP64) is GPL-3.0-or-later, by its author. It is downloaded \
                 from its repository when you install it.",
                "Build tools are downloaded only for an install that compiles, and you are \
                 asked first. LLVM comes under Apache-2.0 with LLVM exceptions, and the SDK \
                 files from Microsoft under the Microsoft terms.",
            ] {
                ui.label(small(line));
            }
            if CARRIED_LUAJIT.is_empty() {
                ui.label(small(
                    "LuaJIT is MIT, by Mike Pall. Its source is downloaded and built into the Lua \
                     engine of the game when you install with LuaJIT ticked, with maths \
                     functions from musl, which is MIT too.",
                ));
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("What comes with it").color(theme::GOLD_BRIGHT));
            if !CARRIED_LUAJIT.is_empty() {
                ui.label(small(
                    "The LuaJIT engine is part of the installer: LuaJIT is MIT, by Mike Pall, and \
                     each release of the installer builds it from LuaJIT's source, with maths \
                     functions from musl, which is MIT too. It goes into the game only when you \
                     install with LuaJIT ticked. Both licences are in the last fold below.",
                ));
            }
            for line in [
                "The typeface, Populi, is based on Jost and comes under the SIL Open Font \
                 License 1.1.",
                "msimg32.dll for Proton is part of the installer and comes with its source, \
                 under Apache-2.0.",
                "The installer is built from Rust libraries. Their licences are below:",

            ] {
                ui.label(small(line));
            }
            ui.add_space(6.0);
            deco::fold(ui, LIBRARIES_CAPTION, &mut libraries_open, libraries);
            if !CARRIED_LUAJIT.is_empty() {
                ui.add_space(6.0);
                deco::fold(ui, LUAJIT_LICENCE_CAPTION, &mut luajit_licence_open, |ui| {
                    ui.label(small(CARRIED_LUAJIT.trim()));
                    ui.add_space(6.0);
                    ui.label(small(MUSL_INTRODUCTION));
                    ui.label(small(MUSL_LICENCE.trim()));
                });
            }
        });
        self.notices.about_open = open;
        self.notices.libraries_open = libraries_open;
        self.notices.luajit_licence_open = luajit_licence_open;
    }
}

/// The libraries' licences, line by line, without the generator's first line.
fn library_lines() -> &'static [&'static str] {
    static LINES: OnceLock<Vec<&'static str>> = OnceLock::new();
    LINES.get_or_init(|| LIBRARIES.lines().skip(2).collect())
}

/// The libraries' licences in a box that scrolls: thousands of lines, of which only those in
/// view are laid out. The box is as tall as the window lets it be (owner, 2026-11-30): the
/// longer its scroll bar, the finer it moves through so long a text, and the more is read at
/// once.
fn libraries(ui: &mut egui::Ui) {
    let lines = library_lines();
    let font = egui::TextStyle::Small.resolve(ui.style());
    let row = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let window = ui.ctx().content_rect().height();
    deco::gold_bars(ui, |ui, bars| {
        egui::ScrollArea::both()
            .max_height((window - AROUND_LIBRARIES).max(LIBRARIES_HEIGHT))
            .auto_shrink([false, false])
            .show_rows(ui, row, lines.len(), |ui, range| {
                bars.inside(ui);
                ui.spacing_mut().item_spacing.y = 0.0;
                for line in &lines[range] {
                    let text = if line.is_empty() { " " } else { line };
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).small())
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The checksum `scripts/third-party-licenses.py` records: FNV-1a, 64 bits.
    fn checksum(data: &[u8]) -> String {
        let mut value: u64 = 0xCBF2_9CE4_8422_2325;
        for byte in data {
            value = (value ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
        }
        format!("{value:016x}")
    }

    /// The libraries' licences were written for this Cargo.lock: a library added, dropped or
    /// updated since means the file must be written again.
    #[test]
    fn the_libraries_licences_are_for_this_cargo_lock() {
        let lock = include_str!("../../../../Cargo.lock").replace("\r\n", "\n");
        assert_eq!(
            LIBRARIES.lines().next(),
            Some(format!("Cargo.lock {}", checksum(lock.as_bytes())).as_str()),
            "run python3 scripts/third-party-licenses.py"
        );
    }

    /// Every library the page names has its licence said.
    #[test]
    fn the_libraries_are_listed_with_their_licences() {
        let lines = library_lines();
        assert!(lines.iter().any(|line| line.starts_with("egui ") && line.contains("MIT")));
        assert!(lines.len() > 1000);
    }
}
