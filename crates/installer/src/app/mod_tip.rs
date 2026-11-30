//! What the pointer shows over one of the player's mods: what its `.modinfo` says of it, as
//! the game's Mods menu shows it beside the list (owner, 2026-11-30) - its line, its
//! description, who made it, and the mods it needs, works with and cannot run beside.

use civ5vp_core::LaunchMod;
use egui::Color32;
use egui::text::{LayoutJob, TextFormat};

use crate::theme;

/// The most of a description a tooltip holds, in characters: a tooltip cannot be scrolled, and
/// the game's own panel can.
const DESCRIPTION_MOST: usize = 700;

/// The game's blue for marked-up text, lightened to read on the tooltip's black.
const MARKUP_BLUE: Color32 = Color32::from_rgb(0x8F, 0xB8, 0xE8);

/// The tooltip of `listed`, in the fonts of `style`.
pub(super) fn job(listed: &LaunchMod, style: &egui::Style) -> LayoutJob {
    let body = egui::TextStyle::Body.resolve(style);
    let small = egui::TextStyle::Small.resolve(style);
    let mut job = LayoutJob::default();
    let mut say = |text: &str, font: &egui::FontId, colour: Color32| {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: colour,
                ..Default::default()
            },
        );
    };
    let details = &listed.details;

    say(&listed.name, &body, theme::GOLD_BRIGHT);
    say(
        &format!("  version {}", listed.version),
        &small,
        theme::PARCHMENT_DIM,
    );
    if !details.teaser.is_empty() {
        say("\n", &body, theme::PARCHMENT_BRIGHT);
        for (text, colour) in marked_up(&details.teaser) {
            say(&text, &body, colour.unwrap_or(theme::PARCHMENT_BRIGHT));
        }
    }
    if !details.description.is_empty() {
        say("\n\n", &small, theme::PARCHMENT);
        let mut left = DESCRIPTION_MOST;
        for (text, colour) in marked_up(&details.description) {
            let (shown, cut) = within(&text, left);
            say(shown, &small, colour.unwrap_or(theme::PARCHMENT));
            if cut {
                say("…", &small, theme::PARCHMENT);
                break;
            }
            left -= shown.chars().count();
        }
    }

    // Each a line: what it is, quietly, and what the mod says.
    let mut lines: Vec<(&str, String)> = Vec::new();
    if !details.authors.is_empty() {
        lines.push(("By", details.authors.clone()));
    }
    if !details.special_thanks.is_empty() {
        lines.push(("Thanks to", details.special_thanks.clone()));
    }
    for (what, mods) in [
        ("Needs", &details.needs),
        ("Works with", &details.works_with),
        ("Cannot run beside", &details.blocks),
    ] {
        if !mods.is_empty() {
            lines.push((what, mods.join(", ")));
        }
    }
    match details.affects_saved_games {
        Some(true) => lines.push(("Saved games", "need it once they are made with it".to_owned())),
        Some(false) => lines.push(("Saved games", "do not depend on it".to_owned())),
        None => {}
    }
    if details.supports_multiplayer == Some(false) {
        lines.push(("Multiplayer", "not supported".to_owned()));
    }
    lines.push(("Folder", listed.folder.clone()));
    say("\n", &small, theme::PARCHMENT_DIM);
    for (what, says) in lines {
        say(&format!("\n{what}: "), &small, theme::PARCHMENT_DIM);
        say(&says, &small, theme::PARCHMENT_BRIGHT);
    }
    job
}

/// `text` up to `most` characters, ended at a word where it is longer; and whether it was cut.
fn within(text: &str, most: usize) -> (&str, bool) {
    let Some((end, _)) = text.char_indices().nth(most) else {
        return (text, false);
    };
    let shown = &text[..end];
    let shown = shown
        .rfind(char::is_whitespace)
        .map_or(shown, |space| &shown[..space]);
    (shown.trim_end(), true)
}

/// `text` in the game's text markup, as runs of plain text each in the colour the markup
/// gives it: `[NEWLINE]` a line break, `[COLOR_...]` to `[ENDCOLOR]` a colour, `[ICON_BULLET]`
/// a bullet, any other tag in capitals - an icon this page has no picture for - left out.
/// Blank lines beyond one are dropped.
fn marked_up(text: &str) -> Vec<(String, Option<Color32>)> {
    let mut runs: Vec<(String, Option<Color32>)> = Vec::new();
    let mut colour = None;
    let mut put = |piece: &str, colour: Option<Color32>| {
        if piece.is_empty() {
            return;
        }
        match runs.last_mut() {
            Some((run, last)) if *last == colour => run.push_str(piece),
            _ => runs.push((piece.to_owned(), colour)),
        }
    };
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']') else {
            break;
        };
        let tag = &rest[open + 1..open + close];
        let before_ends_in_space = rest[..open].ends_with(' ');
        put(&rest[..open], colour);
        // The game's tags are words in capitals: `[1]` and `[x]` are the mod's own brackets.
        let is_tag = tag.starts_with(|c: char| c.is_ascii_uppercase())
            && tag.len() > 1
            && tag
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !is_tag {
            // Not markup: the mod's own square brackets.
            put(&rest[open..=open + close], colour);
        } else if tag == "NEWLINE" {
            put("\n", colour);
        } else if tag == "TAB" {
            put("  ", colour);
        } else if tag == "ICON_BULLET" {
            put("• ", colour);
        } else if tag == "ENDCOLOR" {
            colour = None;
        } else if let Some(name) = tag.strip_prefix("COLOR_") {
            colour = match name {
                "GREEN" | "POSITIVE_TEXT" => Some(theme::LAUREL),
                "YELLOW" => Some(theme::GOLD_BRIGHT),
                "BLUE" | "CYAN" | "PLAYER_LIGHT_BLUE_TEXT" => Some(MARKUP_BLUE),
                "RED" | "NEGATIVE_TEXT" | "WARNING_TEXT" => Some(theme::EMBER),
                _ => None,
            };
        }
        rest = &rest[open + close + 1..];
        // An icon left out leaves the space either side of it: one is enough.
        let left_out = is_tag
            && !matches!(tag, "NEWLINE" | "TAB" | "ICON_BULLET" | "ENDCOLOR")
            && !tag.starts_with("COLOR_");
        if left_out && before_ends_in_space && rest.starts_with(' ') {
            rest = &rest[1..];
        }
    }
    put(rest, colour);
    tidy(runs)
}

/// The runs with the spaces round line breaks taken out and no more than one blank line
/// together, and none at either end.
fn tidy(runs: Vec<(String, Option<Color32>)>) -> Vec<(String, Option<Color32>)> {
    let mut breaks = 2;
    let mut tidied: Vec<(String, Option<Color32>)> = Vec::new();
    for (run, colour) in runs {
        let mut kept = String::new();
        for c in run.chars() {
            match c {
                '\r' => {}
                '\n' => {
                    while kept.ends_with(' ') {
                        kept.pop();
                    }
                    if breaks < 2 {
                        kept.push('\n');
                    }
                    breaks += 1;
                }
                c if c.is_whitespace() && breaks > 0 => {}
                c => {
                    kept.push(c);
                    breaks = 0;
                }
            }
        }
        if !kept.is_empty() {
            tidied.push((kept, colour));
        }
    }
    while let Some((last, _)) = tidied.last_mut() {
        let trimmed = last.trim_end().len();
        last.truncate(trimmed);
        if last.is_empty() {
            tidied.pop();
        } else {
            break;
        }
    }
    tidied
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn plain(text: &str) -> String {
        marked_up(text).into_iter().map(|(run, _)| run).collect()
    }

    #[test]
    fn the_games_markup_is_laid_out_not_shown() {
        assert_eq!(
            plain("Moves groups.[NEWLINE][NEWLINE][NEWLINE]\n  In [COLOR_GREEN]Management Mode[ENDCOLOR], [ICON_BULLET]click [ICON_GOLD] [1] to add."),
            "Moves groups.\n\nIn Management Mode, • click [1] to add."
        );
        let runs = marked_up("In [COLOR_GREEN]Management[ENDCOLOR] mode");
        assert_eq!(
            runs,
            vec![
                ("In ".to_owned(), None),
                ("Management".to_owned(), Some(theme::LAUREL)),
                (" mode".to_owned(), None),
            ]
        );
    }

    #[test]
    fn a_long_description_ends_at_a_word() {
        assert_eq!(within("one two three", 9), ("one two", true));
        assert_eq!(within("one two", 9), ("one two", false));
    }
}
