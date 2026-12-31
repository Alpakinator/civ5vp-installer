//! The patch's options as the page shows them: read from `VP64Options.ini` as the patch's own
//! parser reads it, written one line at a time the way the patch's helper writes them
//! (ADR-0022).
//!
//! The file is the truth, not a copy in the installer's settings: the patch reads it at every
//! game start, a player may edit it by hand, and the patch's own installer writes it too. So
//! the page reads it each time it is drawn and a click writes the one line it changes, never
//! while the game runs.

use std::path::Path;

use super::{OptionSetting, Patch64Option, Patch64OptionGroup, Patch64OptionKind, switch};
use crate::InstallError;

/// One option as it stands now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64OptionState {
    pub option: Patch64Option,
    /// The value the patch takes at its next start. For a text option, 1 when its text is
    /// not empty.
    pub value: i32,
    /// The text `VP64Options.ini` sets, for a text option it sets.
    pub text: Option<String>,
    /// Whether `VP64Options.ini` sets it; otherwise it is the patch's default.
    pub set_in_file: bool,
    /// Whether the option it needs is on, all the way up: a greyed option keeps its value.
    pub in_effect: bool,
}

impl Patch64OptionState {
    /// The value this release of the patch ships the option with: what its option set
    /// writes at an install, or the patch's default where the set leaves it alone.
    pub fn shipped_value(&self) -> i32 {
        self.option.installs_as.unwrap_or(self.option.default)
    }

    /// Whether it stands as the release ships it. An option of the switch always does: it
    /// is the switch's, not the player's.
    pub fn is_as_shipped(&self) -> bool {
        self.option.locked || self.value == self.shipped_value()
    }
}

/// One section's options as they stand now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64OptionSection {
    pub section: String,
    pub options: Vec<Patch64OptionState>,
}

/// The value the patch takes for `option` from `text`. Where `text` does not set it: its
/// default once the patch is `installed`, and before that what the install will write for it.
fn value_in(text: &str, option: &Patch64Option, installed: bool) -> (i32, bool) {
    let unset = match option.installs_as {
        Some(value) if !installed => value,
        _ => option.default,
    };
    match &option.kind {
        Patch64OptionKind::Text { .. } => match switch::text_option_value(text, &option.key) {
            Some(value) => (i32::from(!value.is_empty()), true),
            None => (unset, false),
        },
        _ => switch::option_value(text, &option.key, option.min, option.max, unset),
    }
}

/// Every option of `groups` as `file` sets it now. A missing or unreadable file is the
/// patch's defaults.
///
/// `switch_on`: the patch's switch is on, or will be with the next install. Its options - the
/// locked ones, which only the switch sets - then count as on whatever the file says yet, so
/// what needs them can be set before the install that turns them on.
///
/// `installed`: the patch is in the game. Until it is, an option the file does not set shows
/// as the install will write it - the release's option set - not as the patch's bare default:
/// the page says what the player gets, as the patch's own installer's page does.
pub(crate) fn read(
    groups: &[Patch64OptionGroup],
    file: &Path,
    switch_on: bool,
    installed: bool,
) -> Vec<Patch64OptionSection> {
    let text = std::fs::read(file)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let every: Vec<&Patch64Option> = groups.iter().flat_map(|group| &group.options).collect();
    let value = |option: &Patch64Option| {
        let (value, set) = value_in(&text, option, installed);
        if option.locked && switch_on {
            (option.max.max(1), set)
        } else {
            (value, set)
        }
    };
    let value_of = |key: &str| {
        every
            .iter()
            .find(|option| option.key == key)
            .map(|option| value(option).0)
    };
    // In effect while every option above it is on. Walked at most as deep as there are
    // options, so a loop in the patch's tree cannot hang the page.
    let in_effect = |option: &Patch64Option| {
        let mut needs = option.needs.clone();
        let mut steps = every.len();
        while let Some(key) = needs {
            if value_of(&key) == Some(0) || steps == 0 {
                return false;
            }
            steps -= 1;
            needs = every
                .iter()
                .find(|candidate| candidate.key == key)
                .and_then(|parent| parent.needs.clone());
        }
        true
    };
    groups
        .iter()
        .map(|group| Patch64OptionSection {
            section: group.section.clone(),
            options: group
                .options
                .iter()
                .map(|option| {
                    let (value, set_in_file) = value(option);
                    Patch64OptionState {
                        option: option.clone(),
                        value,
                        text: match &option.kind {
                            Patch64OptionKind::Text { .. } => {
                                switch::text_option_value(&text, &option.key)
                            }
                            _ => None,
                        },
                        set_in_file,
                        in_effect: in_effect(option),
                    }
                })
                .collect(),
        })
        .collect()
}

/// The refusal while the Documents Folder is not known; `asked` is what was asked, for the log.
pub(super) fn no_documents_folder(asked: &str) -> InstallError {
    InstallError::UnsupportedConfiguration {
        message: "The Civilization 5 Documents folder is not chosen yet.".to_owned(),
        detail: format!("{asked}: no documents root"),
    }
}

/// The text a line of `option` holds for `value`: the number, or a text option's text in
/// quotes.
pub(crate) fn line_value(option: &Patch64Option, value: i32) -> String {
    match &option.kind {
        Patch64OptionKind::Text { on_text } if value != 0 => format!("\"{on_text}\""),
        Patch64OptionKind::Text { .. } => "\"\"".to_owned(),
        _ => value.to_string(),
    }
}

/// Write the release's option set into `file`, for every key the file does not set already:
/// a value there is the player's, or an earlier release's that the player kept, and the
/// patch's own installer keeps it over the new release's on an update too. `label` names the
/// release in the first line of a new file, and `head` is the rest of the comment it begins with,
/// where the release has its own.
pub(crate) fn write_release_set(
    file: &Path,
    label: &str,
    head: &[String],
    set: &[OptionSetting],
) -> Result<Vec<String>, switch::SwitchError> {
    let text = std::fs::read(file)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let mut lines = Vec::new();
    for setting in set {
        let (_, set_already) = switch::option_value(&text, &setting.key, i32::MIN, i32::MAX, 0);
        if set_already {
            continue;
        }
        lines.push((
            setting.section.as_str(),
            setting.key.as_str(),
            setting.value.to_string(),
        ));
    }
    switch::set_release_lines(file, label, head, &lines)?;
    Ok(lines
        .iter()
        .map(|(section, key, value)| format!("[{section}] {key} = {value}"))
        .collect())
}
