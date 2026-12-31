//! Whether Steam refused a start it was asked for.
//!
//! The link that asks Steam (ADR-0043) brings no answer back: with a copy of the game still
//! open Steam says so in a window of its own, starts nothing, and the page went on saying
//! "Starting…" (owner, 2026-12-31). Steam writes what becomes of a start to
//! `logs/console_log.txt` in its own folder, so what it adds there after Play is read:
//!
//! ```text
//! [2026-12-31 01:03:17] GameAction [AppID 8930, ActionID 2] : LaunchApp failed with AppError_16 with ""
//! ```
//!
//! The log is a help only: where it is missing or says nothing, the wait for the game ends by
//! itself and says so in general words.

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use crate::reveal::CIVILIZATION_V_APP_ID;

/// Why Steam started nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A copy of the game is still open, or closing (Steam's error 16).
    AlreadyRunning,
    /// Another error, which Steam shows in its own window.
    Other,
}

/// Steam's logs as they were when the game was asked for: what comes after is about this start.
pub struct SteamLog {
    logs: Vec<(PathBuf, u64)>,
}

impl SteamLog {
    /// The logs of the Steam installations of this machine.
    pub fn from_now() -> Self {
        Self::of(&civ5vp_core::SearchLocations::for_this_platform().steam_roots)
    }

    fn of(steam_roots: &[PathBuf]) -> Self {
        let logs = steam_roots
            .iter()
            .map(|root| root.join("logs").join("console_log.txt"))
            .map(|log| {
                let length = std::fs::metadata(&log).map_or(0, |data| data.len());
                (log, length)
            })
            .collect();
        Self { logs }
    }

    /// Whether Steam has refused the start since.
    pub fn refusal(&self) -> Option<Refusal> {
        self.logs
            .iter()
            .filter_map(|(log, from)| added(log, *from))
            .find_map(|text| refusal_in(&text))
    }
}

/// What was added to `log` after its first `from` bytes; all of it when it is shorter now, a
/// new one begun.
fn added(log: &Path, from: u64) -> Option<String> {
    let mut file = std::fs::File::open(log).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(if length < from { 0 } else { from })).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn refusal_in(text: &str) -> Option<Refusal> {
    let of_the_game = format!("GameAction [AppID {CIVILIZATION_V_APP_ID},");
    text.lines()
        .filter(|line| line.contains(&of_the_game))
        .find_map(|line| line.split_once("LaunchApp failed with "))
        .map(|(_, error)| match error.split_whitespace().next() {
            Some("AppError_16") => Refusal::AlreadyRunning,
            _ => Refusal::Other,
        })
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test stops at what it did not expect")]
mod tests {
    use super::*;

    const REFUSED: &str = "[2026-12-31 01:03:12] GameAction [AppID 8930, ActionID 2] : LaunchApp changed task to WaitingPrevProcess with \"\"\n\
        [2026-12-31 01:03:17] GameAction [AppID 8930, ActionID 2] : LaunchApp failed with AppError_16 with \"\"\n";

    #[test]
    fn only_a_refusal_after_play_counts() {
        let steam = tempfile::tempdir().unwrap();
        let log = steam.path().join("logs/console_log.txt");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, REFUSED).unwrap();
        let roots = [steam.path().join("none"), steam.path().to_owned()];

        let since = SteamLog::of(&roots);
        assert_eq!(since.refusal(), None, "that was an earlier start");
        std::fs::write(&log, format!("{REFUSED}{REFUSED}")).unwrap();
        assert_eq!(since.refusal(), Some(Refusal::AlreadyRunning));
        // Steam began a new log: shorter than it was.
        std::fs::write(&log, REFUSED.lines().last().unwrap()).unwrap();
        assert_eq!(since.refusal(), Some(Refusal::AlreadyRunning));
    }

    #[test]
    fn another_games_refusal_is_not_this_ones() {
        assert_eq!(refusal_in(&REFUSED.replace("8930", "89300")), None);
        assert_eq!(refusal_in(&REFUSED.replace("Error_16", "Error_53")), Some(Refusal::Other));
    }
}
