//! How long an install took, remembered by what was installed - every choice on the page - so
//! that while the same install runs again the main button's frames can turn by the share of
//! it gone (owner, 2026-12-02: they turn into line in proportion to the install's progress).
//!
//! An install reports its steps and nothing it can count to the end of: the download of the
//! build tools, the link of a DLL, have no total. Last time's length is the measure that moves
//! smoothly through all of them.

use std::time::Duration;

use crate::{Core, InstallConfiguration};

/// The remembered lengths: a line for each install, `<key> <seconds>`, the newest last.
const FILE: &str = "install-times.txt";
/// How many different installs are remembered; the oldest go first.
const KEPT: usize = 24;
/// The share the frames ease toward while the install runs past its expected length: in sight
/// of the end, never at it before it is.
const WAITING_SHARE: f32 = 0.97;
/// Up to this share the frames turn at the expected pace; past it they ease off toward
/// [`WAITING_SHARE`], at first as fast, so the turn has no kink.
const EASING_FROM: f32 = 0.8;
/// The length expected of an install when none was ever timed here.
const NO_TIME_YET: Duration = Duration::from_secs(30);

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

    /// How long the install of `configuration` is expected to take: its own last length, or,
    /// for choices never timed, the middle of the lengths remembered for the others - an
    /// install is an install, and that is a closer guess than none - or, with none at all, half
    /// a minute. Only ever a measure for the frames' turn.
    pub fn expected_install_time(&self, configuration: &InstallConfiguration) -> Duration {
        if let Some(last) = self.last_install_time(configuration) {
            return last;
        }
        let text = std::fs::read_to_string(self.work_dir.join(FILE)).unwrap_or_default();
        let mut lengths: Vec<f64> = text
            .lines()
            .filter_map(|line| line.split_once(' ')?.1.trim().parse::<f64>().ok())
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .collect();
        lengths.sort_by(f64::total_cmp);
        lengths
            .get(lengths.len() / 2)
            .map_or(NO_TIME_YET, |seconds| Duration::from_secs_f64(*seconds))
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

/// How far an install has come, from 0 to under 1, by time alone: the share of `expected` that
/// `elapsed` is, up to [`EASING_FROM`]; past it, easing toward [`WAITING_SHARE`] and never
/// reaching it. It never goes back and never jumps. It went by the step the install reported
/// where no length was remembered, and the steps come back round - the 64-bit patch is fetched
/// after the DLL is built, and mod files are completed late - so the frames turned forward, back
/// and forward again (found 2026-12-05).
pub fn install_share(expected: Duration, elapsed: Duration) -> f32 {
    let expected = expected.as_secs_f32().max(1.0);
    let through = elapsed.as_secs_f32() / expected;
    if through <= EASING_FROM {
        return through;
    }
    let room = WAITING_SHARE - EASING_FROM;
    EASING_FROM + room * (1.0 - (-(through - EASING_FROM) / room).exp())
}

/// An install's choices as a short key: two installs with the same choices have the same one.
fn key_of(configuration: &InstallConfiguration) -> String {
    let text = crate::settings::configuration_text(configuration);
    crate::sha256::sha256_hex(text.as_bytes())[..16].to_owned()
}
