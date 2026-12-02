//! How long an install took, remembered by what was installed - every choice on the page - so
//! that while the same install runs again the main button's frames can turn by the share of
//! it gone (owner, 2026-12-02: they turn into line in proportion to the install's progress).
//!
//! An install reports its steps and nothing it can count to the end of: the download of the
//! build tools, the link of a DLL, have no total. Last time's length is the measure that moves
//! smoothly through all of them.

use std::time::Duration;

use crate::{Core, InstallConfiguration, Stage};

/// The remembered lengths: a line for each install, `<key> <seconds>`, the newest last.
const FILE: &str = "install-times.txt";
/// How many different installs are remembered; the oldest go first.
const KEPT: usize = 24;
/// The share the frames wait at while the install runs past last time's length: in sight of
/// the end, never at it before it is.
const WAITING_SHARE: f32 = 0.95;

impl Core {
    /// How long the install of `configuration` took the last time it finished.
    pub fn last_install_time(&self, configuration: &InstallConfiguration) -> Option<Duration> {
        let key = key_of(configuration);
        let text = std::fs::read_to_string(self.work_dir.join(FILE)).ok()?;
        text.lines().rev().find_map(|line| {
            let (found, seconds) = line.split_once(' ')?;
            if found != key {
                return None;
            }
            let seconds = seconds.trim().parse::<f64>().ok()?;
            (seconds.is_finite() && seconds > 0.0).then(|| Duration::from_secs_f64(seconds))
        })
    }

    /// The install of `configuration` finished, in `took`.
    pub fn record_install_time(&self, configuration: &InstallConfiguration, took: Duration) {
        let key = key_of(configuration);
        let path = self.work_dir.join(FILE);
        let mut lines: Vec<String> = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.split_once(' ').is_some_and(|(found, _)| found != key))
            .map(str::to_owned)
            .collect();
        lines.push(format!("{key} {:.1}", took.as_secs_f64()));
        let from = lines.len().saturating_sub(KEPT);
        let _ = std::fs::create_dir_all(&self.work_dir);
        let _ = std::fs::write(&path, lines[from..].join("\n") + "\n");
    }
}

/// How far an install has come, from 0 to under 1: the share of `last` - its length last time -
/// that `elapsed` is, waiting short of the end past it. With no length to go by, by the step it
/// is at (`stage`), each step a fixed share on.
pub fn install_share(last: Option<Duration>, elapsed: Duration, stage: Option<Stage>) -> f32 {
    if let Some(last) = last.filter(|last| !last.is_zero()) {
        return (elapsed.as_secs_f32() / last.as_secs_f32()).min(WAITING_SHARE);
    }
    match stage {
        None => 0.0,
        Some(Stage::Fetch) => 0.05,
        Some(Stage::Build) => 0.35,
        Some(Stage::Modpack | Stage::Check) => 0.65,
        Some(Stage::Sync) => 0.9,
    }
}

/// An install's choices as a short key: two installs with the same choices have the same one.
fn key_of(configuration: &InstallConfiguration) -> String {
    let text = crate::settings::configuration_text(configuration);
    crate::sha256::sha256_hex(text.as_bytes())[..16].to_owned()
}
