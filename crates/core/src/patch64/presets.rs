//! The patch's presets: a named value for many of its options at once, brought by the release in
//! its `vp64-package.json` (ADR-0048). How many there are, their names, their order and their
//! values are the release's; nothing about any of them is known here.
//!
//! Setting one is setting each of its options that stands otherwise, in one write of
//! `VP64Options.ini`. The file stays the truth: no preset is remembered, and an option changed
//! afterwards simply has its new value.

use super::install::{switch_failure, switch_files};
use super::{Patch64OptionGroup, Patch64OptionKind, Patch64OptionSection, Patch64OptionState};
use super::{options, switch};
use crate::claimed::GameFolders;
use crate::{Core, InstallError};

/// One preset of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch64Preset {
    /// Its name in the log; never shown.
    pub id: String,
    /// What its button says.
    pub title: String,
    /// What it does, in the patch's words.
    pub help: String,
    /// The value of each option it sets, by the option's key. An option it leaves to the player
    /// is not here.
    pub values: Vec<(String, Patch64PresetValue)>,
}

/// The value a preset gives an option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Patch64PresetValue {
    Number(i32),
    Text(String),
}

impl Patch64PresetValue {
    /// As a line of `VP64Options.ini` holds it.
    fn line_value(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) => format!("\"{text}\""),
        }
    }

    /// Whether `state` has this value and keeps it at an install, which writes the release's
    /// own value for an option the file does not set.
    fn holds(&self, state: &Patch64OptionState) -> bool {
        match (self, &state.option.kind) {
            (Self::Text(text), Patch64OptionKind::Text { on_text }) => match &state.text {
                Some(set) => set == text,
                None => state.option.installs_as.is_none() && on_text == text,
            },
            (Self::Text(_), _) => false,
            (Self::Number(number), _) => {
                state.value == *number
                    && (state.set_in_file
                        || state
                            .option
                            .installs_as
                            .is_none_or(|value| value == *number))
            }
        }
    }
}

impl Patch64Preset {
    /// The options it would change, with the value for each: those of `sections` that stand
    /// otherwise. The switch's own options are never among them.
    pub fn changes<'a>(
        &'a self,
        sections: &'a [Patch64OptionSection],
    ) -> Vec<(&'a Patch64OptionState, &'a Patch64PresetValue)> {
        sections
            .iter()
            .flat_map(|section| &section.options)
            .filter(|state| !state.option.locked)
            .filter_map(|state| {
                let (_, value) = self
                    .values
                    .iter()
                    .find(|(key, _)| *key == state.option.key)?;
                (!value.holds(state)).then_some((state, value))
            })
            .collect()
    }
}

impl Core {
    /// Set every option of `tree` that `preset` names and that stands otherwise, in one write: a
    /// running game that takes changes sees all of them or none. What was written, one line each.
    /// While the game runs only as for one option ([`Core::set_patch64_option`]).
    pub fn set_patch64_preset(
        &self,
        folders: &GameFolders,
        tree: &[Patch64OptionGroup],
        preset: &Patch64Preset,
    ) -> Result<Vec<String>, InstallError> {
        let Some(files) = switch_files(folders) else {
            return Err(options::no_documents_folder("set_patch64_preset"));
        };
        let sections = self.patch64_option_values(folders, tree);
        let lines: Vec<(&str, &str, String)> = preset
            .changes(&sections)
            .into_iter()
            .map(|(state, value)| {
                (
                    state.option.section.as_str(),
                    state.option.key.as_str(),
                    value.line_value(),
                )
            })
            .collect();
        switch::set_option_lines(&files.options_ini, &lines).map_err(switch_failure)?;
        Ok(lines
            .iter()
            .map(|(section, key, value)| {
                format!(
                    "64-bit patch preset {}: [{section}] {key} = {value} in {}",
                    preset.id,
                    files.options_ini.display()
                )
            })
            .collect())
    }
}
