//! How progress leaves the Core.
//!
//! This is a return channel, not a third injected boundary: the Core sends events
//! down a plain `mpsc` sender it was handed for the duration of one [`crate::Core::execute`]
//! call. Nothing is asked of the receiver and no behaviour is injected.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;

/// The stages of a Deployment, in order - Sync comes last so the game stays untouched
/// until everything that can fail has succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Fetch,
    /// Settling the DLL: taking the one a Release ships, keeping the one already deployed, or
    /// compiling it - and the Lua engine, when LuaJIT is asked for.
    Build,
    /// Assembling a Modpack. Its own stage, because a Modpack built on a Release compiles
    /// nothing, and its lines must not read as a DLL build.
    Modpack,
    /// The Database Validation of a Mods Deployment from a Local Repo: the merge a Modpack
    /// would run, kept only for what the game's own check would find (ticket 23).
    Check,
    Sync,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fetch => "Fetching sources",
            // "Preparing", not "Building": a Release's DLL is taken as shipped, and one
            // already deployed is kept. The messages say when it is actually compiled.
            Self::Build => "Preparing the DLL",
            Self::Modpack => "Building the modpack",
            Self::Check => "Checking the game data",
            Self::Sync => "Installing into the game",
        }
    }
}

/// One thing that happened, phrased for a player rather than a programmer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressEvent {
    pub stage: Stage,
    pub message: String,
    /// Worth keeping once the run has scrolled by: the shell writes it to the log file too.
    /// Set by [`ProgressReporter::heads_up`], for what a player may want to look up later.
    pub heads_up: bool,
}

/// The player's way to stop an install that is still preparing (owner, 2026-11-30: a Cancel
/// button under the bar that stops safely). It stands in one of three states, and leaves the
/// first only once: *running*; *cancelled*, asked for by the shell; or *committed*, taken by
/// the Core at the moment it begins to write the game. Whichever of the two is first wins, so a
/// click can never land between "nothing touched" and "half written": a cancelled install has
/// not touched the game, and one that touches the game runs to its end.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<CancelState>);

#[derive(Debug, Default)]
struct CancelState {
    /// [`RUNNING`], [`CANCELLED`] or [`COMMITTED`].
    state: AtomicU8,
    /// Set with [`CANCELLED`]: the flag a library that takes an interrupt flag is handed.
    interrupt: AtomicBool,
}

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const COMMITTED: u8 = 2;

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the run to stop. False when it is too late: the game is being written.
    pub fn cancel(&self) -> bool {
        let won = self
            .0
            .state
            .compare_exchange(RUNNING, CANCELLED, Ordering::SeqCst, Ordering::SeqCst);
        if won.is_ok() {
            self.0.interrupt.store(true, Ordering::SeqCst);
        }
        self.is_cancelled()
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.state.load(Ordering::SeqCst) == CANCELLED
    }

    /// The run is writing the game, or has: it can no longer be cancelled.
    pub fn is_committed(&self) -> bool {
        self.0.state.load(Ordering::SeqCst) == COMMITTED
    }

    /// Taken by the Core before the first write to the game. False when the player cancelled
    /// first: nothing is written.
    fn commit(&self) -> bool {
        self.0
            .state
            .compare_exchange(RUNNING, COMMITTED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

/// For a run nobody can cancel.
static NEVER_INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Where the Core sends [`ProgressEvent`]s. Silent unless given a channel.
///
/// Implementations of the two boundaries are handed this too, so a long download or compile
/// can report while it runs - and can see that the player cancelled, and stop.
pub struct ProgressReporter {
    sender: Option<Sender<ProgressEvent>>,
    cancel: Option<CancelToken>,
}

impl ProgressReporter {
    /// Discards every event. Used by tests that assert on the file tree instead.
    pub fn silent() -> Self {
        Self {
            sender: None,
            cancel: None,
        }
    }

    pub fn to_channel(sender: Sender<ProgressEvent>) -> Self {
        Self {
            sender: Some(sender),
            cancel: None,
        }
    }

    /// The same reporter for a run the holder of `token` can cancel.
    #[must_use]
    pub fn cancellable(mut self, token: CancelToken) -> Self {
        self.cancel = Some(token);
        self
    }

    /// The player cancelled: whatever is running stops at its next safe point and returns
    /// an error - any error; the Core reports the run as cancelled, not as failed.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(CancelToken::is_cancelled)
    }

    /// [`Self::is_cancelled`] as the flag a library takes to be interrupted by.
    pub fn interrupt_flag(&self) -> &AtomicBool {
        self.cancel
            .as_ref()
            .map_or(&NEVER_INTERRUPTED, |token| &token.0.interrupt)
    }

    /// The Core, before its first write to the game. False when the player cancelled first.
    pub(crate) fn commit(&self) -> bool {
        self.cancel.as_ref().is_none_or(CancelToken::commit)
    }

    /// Report one event. A hung-up receiver is not an error - the install carries on.
    pub fn report(&self, stage: Stage, message: impl Into<String>) {
        self.send(stage, message.into(), false);
    }

    /// Report something that is not a failure but should outlast the run.
    pub fn heads_up(&self, stage: Stage, message: impl Into<String>) {
        self.send(stage, message.into(), true);
    }

    fn send(&self, stage: Stage, message: String, heads_up: bool) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(ProgressEvent {
                stage,
                message,
                heads_up,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cancelled or committed, whichever is asked first, and never the other after it.
    #[test]
    fn a_token_is_cancelled_or_committed_never_both() {
        let cancelled = CancelToken::new();
        assert!(cancelled.cancel());
        assert!(cancelled.is_cancelled() && !cancelled.is_committed());
        assert!(!cancelled.commit(), "nothing is written after a cancel");
        assert!(cancelled.cancel(), "asked again, it is still cancelled");

        let committed = CancelToken::new();
        assert!(committed.commit());
        assert!(!committed.cancel(), "too late: the game is being written");
        assert!(committed.is_committed() && !committed.is_cancelled());
    }

    /// What a boundary reads: the reporter of a run nobody can cancel is never cancelled, and
    /// commits; one with a token follows it, and hands a library the token's flag.
    #[test]
    fn a_reporter_says_what_its_token_says() {
        let plain = ProgressReporter::silent();
        assert!(!plain.is_cancelled() && !plain.interrupt_flag().load(Ordering::SeqCst));
        assert!(plain.commit());

        let token = CancelToken::new();
        let reporter = ProgressReporter::silent().cancellable(token.clone());
        assert!(!reporter.is_cancelled());
        token.cancel();
        assert!(reporter.is_cancelled() && reporter.interrupt_flag().load(Ordering::SeqCst));
        assert!(!reporter.commit());
    }
}
