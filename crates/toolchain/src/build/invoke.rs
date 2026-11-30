//! Running the bootstrapped tools - the one place the build touches `std::process`.
//!
//! External processes are forbidden throughout the installer, with exactly one permitted
//! exception: the clang/lld the installer bootstrapped itself, driven through the
//! toolchain-runner boundary. This module is that exception's narrow waist. It is a seam
//! rather than a bare `Command::new` so the fast suite can drive the whole orchestration -
//! staleness, parallelism, logging, failure surfacing - against a fake that never starts a
//! process.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// One tool invocation: which binary, its arguments, and where to run it.
///
/// The working directory is always the source root, and sources are passed relative to it -
/// clang-cl mistakes bare absolute Unix paths for MSVC-style options, which is why the
/// reference script also compiles from the project directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub current_dir: PathBuf,
    /// Environment set for this invocation only, on top of what the process already has.
    ///
    /// Empty for the DLL build, which needs nothing. It exists for the LuaJIT build's host
    /// tools: those run under wine on Linux, and wine with no `WINEPREFIX` creates one in the
    /// user's home and opens a Mono installer dialog at them. Containing that is not optional.
    pub env: Vec<(String, String)>,
    /// Variables taken out of the inherited environment for this invocation.
    ///
    /// Empty but for the 64-bit build, whose recipe runs its compiler without the caller's
    /// `INCLUDE`, `LIB`, `CL` and `LINK` - each of which clang-cl or lld-link would otherwise
    /// read on a Windows machine with Visual Studio set up, and build against something else.
    pub env_remove: Vec<String>,
}

impl ToolCommand {
    /// An invocation that inherits the environment unchanged - every command but the LuaJIT
    /// host tools.
    pub fn new(program: PathBuf, args: Vec<String>, current_dir: PathBuf) -> Self {
        Self {
            program,
            args,
            current_dir,
            env: Vec::new(),
            env_remove: Vec::new(),
        }
    }
}

/// What running a tool produced: whether it succeeded, and everything it printed.
#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub success: bool,
    /// stdout then stderr, lossily decoded - this goes into the build log verbatim.
    pub output: String,
}

/// The seam: the orchestrator asks for invocations, something answers.
///
/// `Sync` because stale sources compile on parallel worker threads sharing one invoker.
pub trait ToolInvoker: Sync {
    /// Run to completion. `Err` is "could not run at all" (missing binary, spawn failure);
    /// a tool that ran and failed is `Ok` with `success: false` and its output.
    fn run(&self, command: &ToolCommand) -> Result<ToolOutput, String>;

    /// [`Self::run`], given up once `cancel` is set: the player cancelled the install
    /// (`ProgressReporter::interrupt_flag`). `Err` then, as for a tool that never ran.
    fn run_until(&self, command: &ToolCommand, cancel: &AtomicBool) -> Result<ToolOutput, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_owned());
        }
        self.run(command)
    }
}

/// What a tool cut short by a cancel "printed".
const CANCELLED: &str = "cancelled by the player";

/// How often a running tool is looked at: for its end, and for a cancel.
const POLL: Duration = Duration::from_millis(10);

static NEVER_CANCELLED: AtomicBool = AtomicBool::new(false);

/// The real one: spawns the process and captures everything.
pub struct ProcessInvoker;

impl ToolInvoker for ProcessInvoker {
    fn run(&self, command: &ToolCommand) -> Result<ToolOutput, String> {
        self.run_until(command, &NEVER_CANCELLED)
    }

    /// The process is watched rather than waited for, so a cancel ends a compile of a minute
    /// or a link of several at once: killed, its half-written output left for the next build
    /// to write over (an object file is only trusted with its recorded hash).
    #[expect(
        clippy::disallowed_methods,
        reason = "rule 5's first exception: the bootstrapped clang/lld from the Toolchain Cache"
    )]
    fn run_until(&self, command: &ToolCommand, cancel: &AtomicBool) -> Result<ToolOutput, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_owned());
        }
        let could_not_run = |error: std::io::Error| {
            format!(
                "failed to run {} in {}: {error}",
                command.program.display(),
                command.current_dir.display()
            )
        };
        let mut process = Command::new(&command.program);
        process.args(&command.args).current_dir(&command.current_dir);
        for key in &command.env_remove {
            process.env_remove(key);
        }
        let mut child = process
            .envs(command.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(could_not_run)?;
        // Read while it runs: a tool that fills a pipe nobody empties never ends.
        let reader = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let stdout = reader(child.stdout.take().map(|pipe| Box::new(pipe) as _));
        let stderr = reader(child.stderr.take().map(|pipe| Box::new(pipe) as _));
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => return Err(could_not_run(error)),
            }
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CANCELLED.to_owned());
            }
            std::thread::sleep(POLL);
        };
        let mut output = String::from_utf8_lossy(&stdout.join().unwrap_or_default()).into_owned();
        output.push_str(&String::from_utf8_lossy(&stderr.join().unwrap_or_default()));
        Ok(ToolOutput {
            success: status.success(),
            output,
        })
    }
}

// With `/bin/sleep` and `/bin/sh` for the tools: what is tested is the watching, which is the
// same code on Windows.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A tool that would run for a minute is ended by a cancel, at once; and one asked for
    /// after the cancel is never started.
    #[test]
    fn a_cancel_ends_a_running_tool() {
        let command = ToolCommand::new(
            PathBuf::from("/bin/sleep"),
            vec!["60".to_owned()],
            std::env::temp_dir(),
        );
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                cancel.store(true, Ordering::Relaxed);
            });
            ProcessInvoker.run_until(&command, &cancel)
        });
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());

        let started = Instant::now();
        assert_eq!(ProcessInvoker.run_until(&command, &cancel).unwrap_err(), CANCELLED);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// Watched rather than waited for, a tool still hands back everything it printed.
    #[test]
    fn a_tool_that_ends_by_itself_gives_its_output() {
        let command = ToolCommand::new(
            PathBuf::from("/bin/sh"),
            vec!["-c".to_owned(), "echo out; echo err >&2; exit 3".to_owned()],
            std::env::temp_dir(),
        );
        let output = ProcessInvoker.run(&command).unwrap();
        assert!(!output.success);
        assert_eq!(output.output, "out\nerr\n");
    }
}
