//! Proton Setup on the page (ADR-0024): on Linux, what the game needs from Proton, said in full
//! before the one button that sets it up and the one that takes it out. What it changes and
//! whether it may is the Core's; this draws it.

use std::sync::Arc;
use std::time::Instant;

use civ5vp_core::{GameProcess, ProtonRun, ProtonSetup, ProtonSetupError, ShimState};

use super::{GAME_POLL, InstallerApp};
use crate::deco::Tip as _;
use crate::{deco, theme};

pub const PROTON_CAPTION: &str = "Linux: set up Proton";
pub const SET_UP_PROTON: &str = "Set up Proton";
pub const UNDO_PROTON: &str = "Undo";
pub const CLOSE_STEAM: &str = "Close Steam";

/// The setup as last read, and when.
#[derive(Default)]
pub(super) struct ProtonState {
    pub setup: Option<Result<ProtonSetup, ProtonSetupError>>,
    /// When it was last read; `None` has the next reading made in place, at once.
    pub checked: Option<Instant>,
    /// The timer's reading, off the thread that draws: the setup, and whether Steam runs.
    pub reading: super::Background<(Option<Result<ProtonSetup, ProtonSetupError>>, bool)>,
    pub steam_running: bool,
    /// What the last button said, and whether it went wrong.
    pub note: Option<(String, bool)>,
    /// Folded or not; `None` until the player chooses: open while not set up.
    pub open: Option<bool>,
    /// The game's last run looked at: whether the setup took effect.
    pub last_run: Option<ProtonRun>,
    /// The look at this run of the game, off the thread that draws: it waits for the game to
    /// settle.
    pub run_reading: super::Background<Option<GameProcess>>,
    /// This run of the game has been looked at, or is being.
    pub run_looked: bool,
}

impl InstallerApp {
    /// The fold, on Linux with the game under Proton only. Returns whether it was drawn.
    pub(super) fn proton_section(&mut self, ui: &mut egui::Ui) -> bool {
        self.refresh_proton(ui.ctx());
        let setup = match self.proton.setup.clone() {
            Some(Ok(setup)) => setup,
            // On Linux the fold stays, folded, and says why there is nothing to set up. Hidden,
            // a player could not tell a setup that cannot be done here from one they had not
            // found (a player's report from CachyOS, 2026-12-02). Windows has no Proton.
            Some(Err(error)) if !cfg!(windows) => {
                let mut open = self.proton.open.unwrap_or(false);
                let before = open;
                deco::fold(ui, PROTON_CAPTION, &mut open, |ui| {
                    self.proton_unavailable(ui, &error);
                });
                if open != before {
                    self.proton.open = Some(open);
                }
                return true;
            }
            _ => return false,
        };
        let failed = self.applicable_run(&setup).is_some_and(|run| !run.works());
        let mut open = self
            .proton
            .open
            .unwrap_or(
                !setup.is_set_up()
                    || matches!(
                        setup.proton_choice(),
                        civ5vp_core::ProtonChoice::TooOld | civ5vp_core::ProtonChoice::LinuxVersion
                    )
                    || failed,
            );
        let before = open;
        deco::fold(ui, PROTON_CAPTION, &mut open, |ui| {
            crate::motion::morph(ui, "proton", |ui| self.proton_body(ui, &setup));
        });
        if open != before {
            self.proton.open = Some(open);
        }
        true
    }

    /// The first reading, and one asked for by a click, is made here; the timer's are made
    /// on a thread of their own - listing the machine's processes for Steam takes tens of
    /// milliseconds - and taken in when done.
    fn refresh_proton(&mut self, ctx: &egui::Context) {
        if let Some((setup, steam_running)) = self.proton.reading.take() {
            // A click meanwhile asked for a reading in place: that one is the newer.
            if self.proton.checked.is_some() {
                self.proton.setup = setup;
                self.proton.steam_running = steam_running;
                self.proton.checked = Some(Instant::now());
            }
        }
        match self.proton.checked {
            None => {
                self.proton.reading.forget();
                self.proton.checked = Some(Instant::now());
                if self.proton.last_run.is_none() {
                    self.proton.last_run = civ5vp_core::last_proton_run(&self.store);
                }
                self.proton.setup = match &self.resolved {
                    Ok(folders) => Some(civ5vp_core::proton_setup(folders, &self.locations)),
                    Err(_) => None,
                };
                self.proton.steam_running = (self.launcher.steam_running)();
            }
            Some(checked) if checked.elapsed() >= GAME_POLL && self.proton.reading.due(GAME_POLL) => {
                let folders = self.resolved.as_ref().ok().cloned();
                let locations = self.locations.clone();
                let steam_running = Arc::clone(&self.launcher.steam_running);
                self.proton.reading.start(ctx, move || {
                    (
                        folders.map(|folders| civ5vp_core::proton_setup(&folders, &locations)),
                        steam_running(),
                    )
                });
            }
            Some(_) => {}
        }
    }

    /// The game's last run, when it was made under the setup as it is now.
    fn applicable_run(&self, setup: &ProtonSetup) -> Option<&ProtonRun> {
        self.proton.last_run.as_ref().filter(|run| run.applies_to(setup))
    }

    /// Each run of the game, on Linux with the game under Proton, is looked at once it has
    /// settled, and what it shows is kept: whether the setup took effect (ADR-0024).
    pub(super) fn look_at_proton_run(&mut self, ctx: &egui::Context) {
        if let Some(Some(process)) = self.proton.run_reading.take()
            && let (Some(Ok(setup)), Ok(folders)) = (&self.proton.setup, &self.resolved)
        {
            let run = civ5vp_core::proton_run(&process, setup, &folders.game_root);
            crate::log_detail(&format!(
                "proton: the game's run: Wine outside the 4 GB {}, top kept free {}, shim \
                 loaded {}, PROTON_USE_WOW64 {}, msimg32 override {}",
                run.wine_outside,
                run.top_kept_free,
                run.shim_loaded,
                run.wow64_asked,
                run.override_asked
            ));
            if let Err(error) = civ5vp_core::note_proton_run(&run, &self.store) {
                let why = error.user_message();
                crate::log_detail(&format!("proton: the run is not kept: {why}"));
            }
            self.proton.last_run = Some(run);
        }
        if !self.game_running {
            self.proton.run_looked = false;
            return;
        }
        if self.proton.run_looked || !matches!(self.proton.setup, Some(Ok(_))) {
            return;
        }
        self.proton.run_looked = true;
        let read = Arc::clone(&self.launcher.read_process);
        let folders = self.resolved.clone().ok();
        self.proton.run_reading.start(ctx, move || read(folders.as_ref()));
    }

    /// Why the setup cannot be made here, and - when the game looks run without Proton - which
    /// Documents folder the page uses, since a folder chosen by hand outside Steam's prefix
    /// is the usual reason.
    fn proton_unavailable(&self, ui: &mut egui::Ui, error: &civ5vp_core::ProtonSetupError) {
        let mut text = error.user_message();
        if matches!(error, civ5vp_core::ProtonSetupError::NotProton)
            && let Ok(folders) = &self.resolved
            && let Some(documents) = folders.mods.parent()
        {
            text.push_str(&format!(
                " The Documents folder in use is {}. Under Proton it is inside \
                 steamapps/compatdata/8930/pfx.",
                documents.display()
            ));
        }
        ui.label(egui::RichText::new(text).color(theme::PARCHMENT_DIM));
    }

    fn proton_body(&mut self, ui: &mut egui::Ui, setup: &ProtonSetup) {
        // What the game's last run under this setup showed outweighs what is written: a setup
        // in place is not one that works (the owner, 2026-12-03).
        let run = self.applicable_run(setup).cloned();
        let tried = setup.is_partly_set_up() || run.as_ref().is_some_and(|run| run.wow64_asked);
        let (state, colour) = if run.as_ref().is_some_and(ProtonRun::works) {
            if setup.is_set_up() {
                ("Proton is set up, and it worked the last time the game ran.", theme::LAUREL)
            } else {
                ("Proton was set up another way, and it worked the last time the game ran.",
                 theme::LAUREL)
            }
        } else if run.is_some() && tried {
            ("Proton is set up, but it did not work the last time the game ran.", theme::EMBER)
        } else if let Some(crash) = setup.crash_at_startup() {
            // Said before the game is started, not only after it crashed: its launch options
            // ask for WoW64 without what keeps it alive there (a player's, 2026-12-05).
            (
                match crash {
                    civ5vp_core::StartupCrash::NoOverride => {
                        "The game will crash at startup: its launch options have \
                         PROTON_USE_WOW64=1 but not WINEDLLOVERRIDES=\"msimg32=n,b\". \
                         Press 'Set up Proton' to add it, or remove PROTON_USE_WOW64=1."
                    }
                    civ5vp_core::StartupCrash::NoShim => {
                        "The game will crash at startup: its launch options have \
                         PROTON_USE_WOW64=1, but msimg32.dll is missing from the game folder. \
                         Press 'Set up Proton' to put it back."
                    }
                },
                theme::EMBER,
            )
        } else if setup.is_set_up() && setup.proton_too_old() {
            ("Proton is set up, but the version the game uses is too old for it.",
             theme::GOLD_BRIGHT)
        } else if setup.is_set_up() {
            ("Proton is set up, but not checked yet. Start the game with the installer open, \
              and it will check.", theme::GOLD_BRIGHT)
        } else if setup.is_partly_set_up() {
            ("Proton is only half set up. Press 'Set up Proton' to finish, or 'Undo'.",
             theme::GOLD_BRIGHT)
        } else {
            (
                "Proton is not set up, so a long Vox Populi game can run out of memory and \
                 crash.",
                theme::GOLD_BRIGHT,
            )
        };
        ui.label(egui::RichText::new(state).color(colour));
        if let Some(run) = run.as_ref().filter(|run| tried && !run.works()) {
            ui.label(egui::RichText::new(why_not(run, setup)).color(theme::EMBER));
        }
        if let Some((note, colour)) = proton_choice_note(setup).filter(|_| run.is_none()) {
            // A note, not a stop: the setup is as right for the Proton the player picks next.
            ui.label(egui::RichText::new(note).color(colour));
        }
        ui.add_space(4.0);
        // The same squeeze either way; what it costs differs (ADR-0024, the measurements).
        let squeeze = if self.patch64.is_sixty_four_bit() {
            "Civilization V is a 32-bit game: it has 4 GB of memory for everything. By \
             default, Proton puts Wine and the graphics driver in those 4 GB too, and they \
             take about 1 GB from the game. The 64-bit patch moves the game data out, but the \
             window and graphics stay inside, short of memory and slower. Setting up Proton \
             changes two things:"
        } else {
            "Civilization V is a 32-bit game: it has 4 GB of memory for everything. By \
             default, Proton puts Wine and the graphics driver in those 4 GB too, and they \
             take about 1 GB from the game. A long Vox Populi game runs out of that memory. \
             Setting up Proton changes two things:"
        };
        ui.label(egui::RichText::new(squeeze).small());
        ui.add_space(4.0);
        ui.label(egui::RichText::new("1. The launch options in Steam").color(theme::GOLD_BRIGHT));
        let why_wow64 = if self.patch64.is_sixty_four_bit() {
            "PROTON_USE_WOW64=1 moves Wine out of the 4 GB. At turn 100 on a standard map, \
             2.4 GB stay free instead of 1.4 GB, and an NVIDIA card draws 126 frames a second \
             instead of 73. WINEDLLOVERRIDES makes Wine load the file below."
        } else {
            "PROTON_USE_WOW64=1 moves Wine out of the 4 GB and leaves them to the game. At \
             turn 100 on a standard map, 2.2 GB stay free instead of 1.1 GB; late in a big \
             game, 1.7 GB instead of 0.4 GB. WINEDLLOVERRIDES makes Wine load the file below."
        };
        ui.label(egui::RichText::new(why_wow64).small());
        options_line(ui, "Now", &setup.launch_options);
        match &setup.launch_options_after {
            Ok(after) if *after != setup.launch_options => options_line(ui, "After", after),
            Ok(_) => {}
            Err(why) => {
                ui.label(
                    egui::RichText::new(
                        ProtonSetupError::LaunchOptions(why.clone()).user_message(),
                    )
                    .color(theme::EMBER),
                );
            }
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!(
                "2. {} next to CivilizationV_DX11.exe",
                civ5vp_core::SHIM_FILE_NAME
            ))
            .color(theme::GOLD_BRIGHT),
        );
        ui.label(
            egui::RichText::new(
                "Without this file, the change above makes the game crash at startup: its \
                 memory reaches the very top of the 4 GB, where a pointer wraps around. This \
                 2.5 KB file keeps that top 64 KB free and passes one drawing function on to \
                 Wine. Its source is in the installer repository.",
            )
            .small(),
        );
        if setup.shim == ShimState::Other {
            ui.label(
                egui::RichText::new(format!(
                    "The game folder already has a different {}. It will be replaced.",
                    civ5vp_core::SHIM_FILE_NAME
                ))
                .color(theme::EMBER),
            );
        }
        ui.add_space(6.0);
        let busy = self.busy() || self.game_running;
        let steam_blocks = self.proton.steam_running
            && setup
                .launch_options_after
                .as_ref()
                .is_ok_and(|after| *after != setup.launch_options);
        ui.horizontal(|ui| {
            let can_set_up = !busy && !setup.is_set_up() && setup.launch_options_after.is_ok();
            let set_up_why = if setup.is_set_up() {
                "It is already set up.".to_owned()
            } else if busy {
                "Wait for the install to finish, and close the game.".to_owned()
            } else if steam_blocks {
                ProtonSetupError::SteamRunning.user_message()
            } else {
                "Makes the two changes above.".to_owned()
            };
            if deco::button(ui, can_set_up && !steam_blocks, egui::Button::new(SET_UP_PROTON))
                .tip(set_up_why)
                .clicked()
            {
                let result = self.resolved.as_ref().map_err(Clone::clone).and_then(|folders| {
                    civ5vp_core::set_up_proton(
                        setup,
                        folders,
                        &self.store,
                        (self.launcher.steam_running)(),
                    )
                    .map_err(|error| error.user_message())
                });
                let done = if setup.proton_too_old() {
                    "Both changes are made. They work once the game runs under a newer Proton."
                } else {
                    "Proton is set up. Start the game with the installer open, and it will \
                     check that the setup works."
                };
                self.proton_done(result, done);
            }
            if deco::button(ui, !busy && setup.is_partly_set_up(), egui::Button::new(UNDO_PROTON))
                .tip(
                    "Puts the launch options back as they were and removes the msimg32.dll \
                     that the installer added.",
                )
                .clicked()
            {
                let result = self.resolved.as_ref().map_err(Clone::clone).and_then(|folders| {
                    civ5vp_core::undo_proton_setup(
                        setup,
                        folders,
                        &self.store,
                        (self.launcher.steam_running)(),
                    )
                    .map_err(|error| error.user_message())
                });
                self.proton_done(result, "Proton is back as it was.");
            }
            if self.proton.steam_running
                && deco::button(ui, true, egui::Button::new(CLOSE_STEAM))
                    .tip(
                        "Asks Steam to close, like choosing Exit in Steam. Start it again \
                         afterwards.",
                    )
                    .clicked()
            {
                (self.launcher.close_steam)();
                self.proton.checked = None;
            }
        });
        if steam_blocks {
            ui.label(
                egui::RichText::new(ProtonSetupError::SteamRunning.user_message())
                    .small()
                    .color(theme::PARCHMENT_DIM),
            );
        }
        if self.game_running {
            ui.label(
                egui::RichText::new("Close the game first.")
                    .small()
                    .color(theme::PARCHMENT_DIM),
            );
        }
        if let Some((note, failed)) = &self.proton.note {
            ui.label(egui::RichText::new(note).color(if *failed {
                theme::EMBER
            } else {
                theme::LAUREL
            }));
        }
    }

    fn proton_done(&mut self, result: Result<(), String>, success: &str) {
        // What the button did stays in view, though the fold's default follows the setup.
        self.proton.open = Some(true);
        self.proton.note = Some(match result {
            Ok(()) => (success.to_string(), false),
            Err(message) => {
                crate::log_detail(&format!("proton setup: {message}"));
                (message, true)
            }
        });
        self.proton.checked = None;
    }
}

/// `label` and the launch options, the way Steam's Properties box shows them.
fn options_line(ui: &mut egui::Ui, label: &str, options: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(format!("{label}:")).small().color(theme::PARCHMENT_DIM));
        let shown = if options.is_empty() { "(none)" } else { options };
        ui.label(egui::RichText::new(shown).small().monospace());
    });
}

/// Which half of the setup the game's last run went without, and what reached it: the reason,
/// and what the player can do about it.
/// What the page says of the Proton the game runs under, with the steps to another (owner,
/// 2026-12-09: "I would like to encourage people to use 11 or experimental"): nothing for
/// Proton 11, Experimental and tools it does not know.
pub fn proton_choice_note(setup: &ProtonSetup) -> Option<(String, egui::Color32)> {
    use civ5vp_core::{PICK_PROTON_IN_STEAM, ProtonChoice};
    // What Steam has picked counts from the next start; without it, the last run's version.
    let runs = |name: String| match setup.steam_tool {
        civ5vp_core::SteamTool::Unread => format!("The game last ran under {name}"),
        _ => format!("Steam runs the game under {name}"),
    };
    let name = setup.proton_name().unwrap_or_else(|| "Proton".to_owned());
    match setup.proton_choice() {
        ProtonChoice::Recommended | ProtonChoice::Unknown => None,
        ProtonChoice::Older => Some((
            format!(
                "{}. Proton {} or Proton Experimental is recommended: they are the ones this \
                 installer is tested with. {PICK_PROTON_IN_STEAM}",
                runs(name),
                civ5vp_core::RECOMMENDED_PROTON
            ),
            theme::GOLD_BRIGHT,
        )),
        ProtonChoice::TooOld => Some((
            format!(
                "{}, which ignores this setup: it needs Proton {} or newer. \
                 {PICK_PROTON_IN_STEAM} Then start the game once.",
                runs(name),
                civ5vp_core::WOW64_SINCE_PROTON
            ),
            theme::EMBER,
        )),
        ProtonChoice::LinuxVersion => Some((
            format!(
                "Steam runs the game's version for Linux, which cannot run Vox Populi: its DLL \
                 is made for Windows, and only Proton runs it. {PICK_PROTON_IN_STEAM}"
            ),
            theme::EMBER,
        )),
    }
}

fn why_not(run: &ProtonRun, setup: &ProtonSetup) -> String {
    // A game gone in its first seconds under WoW64 without the shim is that crash, seen: Proton
    // Experimental 11 on a player's machine ended it half a second in (2026-12-05).
    let crash = match run.closed_after {
        Some(0) => "nothing kept the top of the 4 GB free, so the game crashed at startup, less \
                    than a second in."
            .to_owned(),
        Some(seconds) => format!(
            "nothing kept the top of the 4 GB free, so the game crashed at startup, {seconds} \
             {} in.",
            if seconds == 1 { "second" } else { "seconds" }
        ),
        None => "nothing kept the top of the 4 GB free, so the game can crash at startup."
            .to_owned(),
    };
    if !run.wine_outside && !run.wow64_asked {
        return "PROTON_USE_WOW64=1 did not reach the game. Steam adds launch options only \
                when it starts the game itself, on the account they are set for. Start the game \
                from Steam, or press 'Play' here."
            .into();
    }
    if !run.wine_outside {
        let ran_under = setup
            .proton_version
            .as_deref()
            .map_or_else(String::new, |version| format!(" It ran under Proton {version}."));
        return format!(
            "PROTON_USE_WOW64=1 reached the game, but that Proton version ignored it, so Wine \
             stayed inside the 4 GB.{ran_under} {} Then start the game once.",
            civ5vp_core::PICK_PROTON_IN_STEAM
        );
    }
    if !run.override_asked {
        return format!(
            "Wine was out of the 4 GB, but WINEDLLOVERRIDES=\"msimg32=n,b\" did not reach \
             the game, so msimg32.dll was not loaded: {crash}"
        );
    }
    if !run.shim_loaded {
        return format!(
            "Wine was out of the 4 GB, but it did not load the msimg32.dll next to \
             CivilizationV_DX11.exe: {crash}"
        );
    }
    format!("Wine was out of the 4 GB and loaded msimg32.dll, but {crash}")

}
