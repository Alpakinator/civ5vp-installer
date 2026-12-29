//! What is in the game now, listed under the main button whenever something is (owner,
//! 2026-12-06: so a player sees what they have before deciding to rebuild the modpack; and
//! 2026-12-07, while the game runs too): the Version, 32 or 64
//! bits, modpack or Mods menu, the player's mods in the pack, the replaced files, the 64-bit
//! options changed - and what the big button would change.

use std::time::Instant;

use civ5vp_core::{
    Eui, Flavor, FortyThreeCivs, InstallConfiguration, InstallMode, InstallationSource,
    LuaJitEngine, MenuTheme, Patch64Choice,
};

use super::patch64::Patch64Options;
use super::{GAME_POLL, InstallerApp};
use crate::deco::BlocksRays as _;
use crate::deco;
use crate::theme;

/// The Version, as the page names it.
fn version_words(source: &InstallationSource) -> String {
    match source {
        InstallationSource::LocalRepo { .. } => "your checkout".to_owned(),
        source => source.version_label(),
    }
}

/// What a Flavor puts in the game, in a few words.
fn flavor_words(flavor: &Flavor) -> &'static str {
    match flavor {
        Flavor::VoxPopuli { eui: Eui::Enabled } => "Vox Populi with EUI",
        Flavor::VoxPopuli { eui: Eui::Disabled } => "Vox Populi",
        Flavor::CommunityPatch => "the Community Patch",
        Flavor::OwnModsOnly => "only your own mods",
    }
}

fn bits_words(patch64: &Patch64Choice) -> String {
    match patch64 {
        Patch64Choice::ThirtyTwoBit => "32-bit".to_owned(),
        Patch64Choice::SixtyFourBit { release } if release.is_empty() => "64-bit".to_owned(),
        Patch64Choice::SixtyFourBit { release } => format!("64-bit patch {release}"),
    }
}

/// A part of the gold line, and whether it is a name, kept as it is written in the line's
/// capitals.
type MainPart = (String, bool);

fn mode_words(mode: InstallMode) -> &'static str {
    match mode {
        InstallMode::Modpack => "as a modpack",
        InstallMode::Mods => "through the Mods menu",
    }
}

/// What is installed: a heading saying how it reaches the game, then Vox Populi alone on the
/// first line, as the first of the mods it is (owner, 2026-12-07: "Vox Populi ..., as a
/// modpack" with "your mods in the modpack" under it read as a Vox Populi modpack holding
/// mods), then the player's mods in a pack as one paragraph, dot between them, that wraps -
/// a line each made the list as tall as the window with 13 mods (owner, the same day) - then
/// what else is replaced.
fn installed_lines(
    installed: &InstallConfiguration,
    changed_options: Option<&[String]>,
) -> (Option<&'static str>, Option<Vec<MainPart>>, Vec<String>) {
    // Through the Mods menu Vox Populi is all that is installed - the other mods are switched
    // on at Play - so a heading over a list of one read as a list that forgot the mods
    // (owner, 2026-12-07); the line after it says where they are instead.
    let heading = match installed.install_mode {
        InstallMode::Modpack => Some("Installed now, as a modpack:"),
        InstallMode::Mods => None,
    };
    let mut main = None;
    let mut lines = Vec::new();
    if installed.flavor != Flavor::OwnModsOnly {
        // In parts, each with whether it is a name, shown as it is written in the line's
        // capitals (owner, 2026-12-09: "so that the actual capital letters can stand out"):
        // "Release-5.5", an unofficial build's commit, the 64-bit patch's "0.1b7".
        let mut what = vec![(capitalised(flavor_words(&installed.flavor)) + " ", false)];
        what.push(match &installed.source {
            InstallationSource::LocalRepo { .. } => ("from your checkout".to_owned(), false),
            source => (source.version_label(), true),
        });
        if installed.forty_three_civs == FortyThreeCivs::Enabled {
            what.push((", with 43 civilizations".to_owned(), false));
        }
        match &installed.patch64 {
            Patch64Choice::SixtyFourBit { release } if !release.is_empty() => {
                what.push((", 64-bit patch ".to_owned(), false));
                what.push((release.clone(), true));
            }
            patch64 => what.push((format!(", {}", bits_words(patch64)), false)),
        }
        main = Some(what);
        if installed.install_mode == InstallMode::Mods {
            lines.push("Installed through the Mods menu.".to_owned());
        }
    }
    // Through the Mods menu the player's mods are ticked at Play, not installed.
    if installed.install_mode == InstallMode::Modpack {
        // A name kept whole: its spaces do not break, so a row breaks only between mods.
        let whole = |name: &String| name.replace(' ', "\u{a0}");
        if !installed.extra_mods.is_empty() {
            lines.push(installed.extra_mods.iter().map(whole).collect::<Vec<_>>().join(" · "));
        }
    }
    let mut also = Vec::new();
    if installed.luajit == LuaJitEngine::LuaJit {
        also.push("LuaJIT");
    }
    if installed.menu_theme == MenuTheme::Silent {
        also.push("a silent main menu");
    }
    if !also.is_empty() {
        lines.push(format!("Also in the game: {}.", also.join(", ")));
    }
    if let Some(changed) = changed_options {
        lines.push(if changed.is_empty() {
            "64-bit options: as the patch sets them.".to_owned()
        } else {
            format!("64-bit options changed: {}.", changed.join(", "))
        });
    }
    // Last, pointing down at the page's ticks (owner's words, 2026-12-07; no colon: the
    // ticks are a screen further down, not on the next line).
    if installed.install_mode == InstallMode::Mods {
        lines.push(
            if installed.flavor == Flavor::OwnModsOnly {
                "Your mods (the ticked ones below) are switched on when you press Play."
            } else {
                "Your other mods (the ticked ones below) are switched on when you press Play."
            }
            .to_owned(),
        );
    }
    (heading, main, lines)
}

/// What installing what is selected on the page would change in what is installed, in a few
/// words each.
///
/// `dll_mods`: the MODS folders whose mod changes the game's DLL. Those are installed with it
/// however the mods reach the game (ADR-0048).
fn changes(
    installed: &InstallConfiguration,
    chosen: &InstallConfiguration,
    dll_mods: &[&str],
) -> Vec<String> {
    let mut changes = Vec::new();
    let version_unknown = matches!(
        &chosen.source,
        InstallationSource::UpstreamCache {
            version: civ5vp_core::Version::Release(tag),
        } if tag.is_empty()
    );
    if !version_unknown
        && chosen.flavor.includes_community_patch()
        && version_words(&installed.source) != version_words(&chosen.source)
    {
        changes.push(format!(
            "the version, from {} to {}",
            version_words(&installed.source),
            version_words(&chosen.source)
        ));
    }
    if installed.flavor != chosen.flavor {
        changes.push(format!(
            "{} to {}",
            flavor_words(&installed.flavor),
            flavor_words(&chosen.flavor)
        ));
    }
    if installed.forty_three_civs != chosen.forty_three_civs {
        changes.push(match chosen.forty_three_civs {
            FortyThreeCivs::Enabled => "43 civilizations on".to_owned(),
            FortyThreeCivs::Disabled => "43 civilizations off".to_owned(),
        });
    }
    match (&installed.patch64, &chosen.patch64) {
        (Patch64Choice::ThirtyTwoBit, Patch64Choice::SixtyFourBit { .. }) => {
            changes.push("32-bit to 64-bit".to_owned());
        }
        (Patch64Choice::SixtyFourBit { .. }, Patch64Choice::ThirtyTwoBit) => {
            changes.push("64-bit to 32-bit".to_owned());
        }
        (Patch64Choice::SixtyFourBit { release: a }, Patch64Choice::SixtyFourBit { release: b })
            if !b.is_empty() && a != b =>
        {
            changes.push(format!("the 64-bit patch, from {a} to {b}"));
        }
        _ => {}
    }
    if installed.install_mode != chosen.install_mode {
        changes.push(format!(
            "{} instead of {}",
            mode_words(chosen.install_mode),
            mode_words(installed.install_mode)
        ));
    } else {
        // A Mods install ticks the player's mods at Play: only a pack has them built in, and
        // the DLL those that change it.
        let modpack = chosen.install_mode == InstallMode::Modpack;
        let counts = |folder: &&String| modpack || dll_mods.contains(&folder.as_str());
        let added: Vec<&str> = chosen
            .extra_mods
            .iter()
            .filter(|folder| counts(folder) && !installed.extra_mods.contains(folder))
            .map(String::as_str)
            .collect();
        let removed: Vec<&str> = installed
            .extra_mods
            .iter()
            .filter(|folder| counts(folder) && !chosen.extra_mods.contains(folder))
            .map(String::as_str)
            .collect();
        if !added.is_empty() {
            changes.push(format!("adds {}", added.join(", ")));
        }
        if !removed.is_empty() {
            changes.push(format!("leaves out {}", removed.join(", ")));
        }
        if modpack
            && added.is_empty()
            && removed.is_empty()
            && installed.extra_mods != chosen.extra_mods
        {
            changes.push("the order of your mods".to_owned());
        }
    }
    if installed.luajit != chosen.luajit {
        changes.push(match chosen.luajit {
            LuaJitEngine::LuaJit => "LuaJIT on".to_owned(),
            LuaJitEngine::Stock => "LuaJIT off".to_owned(),
        });
    }
    if installed.menu_theme != chosen.menu_theme {
        changes.push(match chosen.menu_theme {
            MenuTheme::Silent => "a silent main menu".to_owned(),
            MenuTheme::Stock => "the main menu music back".to_owned(),
        });
    }
    changes
}

fn capitalised(words: &str) -> String {
    let mut letters = words.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

impl InstallerApp {
    /// What is installed now, asked of the Core every few seconds: files can change by hand.
    fn installed_now(&mut self) -> Option<InstallConfiguration> {
        if self.deployment_stated.is_some() {
            return None;
        }
        if let Some((installed, when)) = &self.installed_now
            && when.elapsed() < GAME_POLL
        {
            return installed.clone();
        }
        let installed = match &self.resolved {
            Ok(folders) => self.core.installed_configuration(folders),
            Err(_) => None,
        };
        self.installed_now = Some((installed.clone(), Instant::now()));
        installed
    }

    /// The titles of the 64-bit options set otherwise than the installed patch sets them;
    /// `None` while they are not read, or are read for another release than the one in the game.
    fn changed_patch64_options(
        &mut self,
        ctx: &egui::Context,
        release: &str,
    ) -> Option<Vec<String>> {
        if matches!(self.patch64_options, Patch64Options::NotAsked)
            && let Some(installed) = self.installed_patch64()
        {
            self.load_patch64_options(ctx, &installed);
        }
        match &self.patch64_options {
            Patch64Options::Ready { label, values, .. }
                if label == release && !values.is_empty() =>
            {
                Some(
                    values
                        .iter()
                        .flat_map(|section| &section.options)
                        .filter(|state| !state.is_as_shipped())
                        .map(|state| {
                            let value = match state.value {
                                0 => "off".to_owned(),
                                1 => "on".to_owned(),
                                value => value.to_string(),
                            };
                            format!("{} {value}", state.option.title)
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }

    /// Whether the list of what is installed is drawn under the main button.
    pub(super) fn lists_installed(&mut self) -> bool {
        self.resolved.is_ok() && !self.busy() && self.installed_now().is_some()
    }

    /// Under the main button: what is in the game, and what the button labelled
    /// `button`, would change (owner, 2026-12-07: the button a player would press, by name).
    /// `running`: the game is running or starting, so nothing is installed until it is closed.
    pub(super) fn installed_list(&mut self, ui: &mut egui::Ui, button: &str, running: bool) {
        let Some(installed) = self.installed_now() else {
            return;
        };
        let changed_options = match &installed.patch64 {
            Patch64Choice::SixtyFourBit { release } if !release.is_empty() => {
                self.changed_patch64_options(ui.ctx(), release)
            }
            _ => None,
        };
        let changes = changes(
            &installed,
            &self.configuration(),
            &self.extra_mods_scan.dll_mods(),
        );
        ui.add_space(4.0);
        let (heading, main, lines) = installed_lines(&installed, changed_options.as_deref());
        if let Some(heading) = heading {
            let _ = ui
                .label(egui::RichText::new(heading).small().color(theme::PARCHMENT))
                .blocks_rays(ui);
        }
        // One block, each row centred and spaced as the rows of one text: the mods' paragraph
        // runs to several. Vox Populi first, as the main thing in the game (owner,
        // 2026-12-07: "more distinct ... to signify that this is the main mode"): in the
        // spaced capitals of the main button and the wordmark, in the headings' gold, a size
        // up from the rest.
        let small = egui::TextFormat {
            font_id: egui::TextStyle::Small.resolve(ui.style()),
            color: theme::PARCHMENT_DIM,
            ..Default::default()
        };
        let mut job = egui::text::LayoutJob {
            halign: egui::Align::Center,
            ..Default::default()
        };
        if let Some(main) = main {
            let format = egui::TextFormat {
                font_id: egui::TextStyle::Body.resolve(ui.style()),
                color: theme::HEADING,
                extra_letter_spacing: 1.2,
                ..Default::default()
            };
            for (part, name) in main {
                let part = if name { part } else { part.to_uppercase() };
                job.append(&part, 0.0, format.clone());
            }
            if !lines.is_empty() {
                job.append("\n", 0.0, small.clone());
            }
        }
        job.append(&lines.join("\n"), 0.0, small);
        deco::centered_note(ui, job);
        if !changes.is_empty() {
            let _ = ui
                .label(
                    egui::RichText::new(format!(
                        "{}'{button}' would change: {}.",
                        if running { "When the game is closed, " } else { "" },
                        changes.join("; ")
                    ))
                    .small()
                    .color(theme::PARCHMENT_DIM),
                )
                .blocks_rays(ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(mods: &[&str]) -> InstallConfiguration {
        InstallConfiguration {
            source: InstallationSource::UpstreamCache {
                version: civ5vp_core::Version::Release("Release-5.5".to_owned()),
            },
            flavor: Flavor::VoxPopuli { eui: Eui::Enabled },
            forty_three_civs: FortyThreeCivs::Disabled,
            build_configuration: civ5vp_core::BuildConfiguration::Release,
            install_mode: InstallMode::Modpack,
            extra_mods: mods.iter().map(|folder| (*folder).to_owned()).collect(),
            luajit: LuaJitEngine::LuaJit,
            menu_theme: MenuTheme::Stock,
            dll_source: civ5vp_core::DllSource::ShippedWhenCurrent,
            patch64: Patch64Choice::SixtyFourBit {
                release: "0.1b7".to_owned(),
            },
        }
    }

    #[test]
    fn what_is_installed_is_said_line_by_line() {
        let options = ["Visual additions on".to_owned()];
        let (heading, main, lines) =
            installed_lines(&pack(&["Quest Log (v 2.9)", "IGE"]), Some(&options));
        assert_eq!(heading, Some("Installed now, as a modpack:"));
        let main = main.unwrap_or_default();
        let text: String = main.iter().map(|(part, _)| part.as_str()).collect();
        assert_eq!(text, "Vox Populi with EUI Release-5.5, 64-bit patch 0.1b7");
        let names: Vec<&str> =
            main.iter().filter(|(_, name)| *name).map(|(part, _)| part.as_str()).collect();
        assert_eq!(names, ["Release-5.5", "0.1b7"], "the names are kept as written");
        assert_eq!(
            lines,
            [
                "Quest\u{a0}Log\u{a0}(v\u{a0}2.9) · IGE",
                "Also in the game: LuaJIT.",
                "64-bit options changed: Visual additions on.",
            ]
        );
    }

    #[test]
    fn what_the_choices_change_is_said() {
        let installed = pack(&["Quest Log (v 2.9)", "IGE"]);
        let mut chosen = pack(&["IGE", "Elephant"]);
        chosen.patch64 = Patch64Choice::ThirtyTwoBit;
        assert_eq!(
            changes(&installed, &chosen, &[]),
            ["64-bit to 32-bit", "adds Elephant", "leaves out Quest Log (v 2.9)"]
        );
        assert!(changes(&installed, &installed, &[]).is_empty());
    }

    /// Through the Mods menu a mod is ticked at Play and changes nothing installed, unless it
    /// changes the DLL, which is.
    #[test]
    fn as_mods_only_a_dll_mod_changes_what_is_installed() {
        let mut installed = pack(&["Quest Log (v 2.9)"]);
        installed.install_mode = InstallMode::Mods;
        let mut chosen = pack(&["Elephant", "Forts"]);
        chosen.install_mode = InstallMode::Mods;
        assert_eq!(changes(&installed, &chosen, &["Forts"]), ["adds Forts"]);
        assert_eq!(changes(&chosen, &installed, &["Forts"]), ["leaves out Forts"]);
    }
}
