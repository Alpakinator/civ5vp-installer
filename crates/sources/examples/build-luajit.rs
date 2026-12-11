//! Builds the LuaJIT engine a release of the launcher carries, and writes it where asked:
//! `build-luajit <output file> <work folder>`, with LuaJIT's copyright notice beside it as
//! `LuaJIT-COPYRIGHT.txt` - its MIT licence goes with every copy. Run by the release workflow, which attaches the
//! engine to the release and builds the launcher with its SHA-256
//! (`crates/toolchain/src/luajit/released.rs`). The pinned source and patches, the pinned
//! compiler: the engine a player's launcher would build, built once.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::channel;

use civ5vp_core::ProgressReporter;
use civ5vp_sources::LuaJitCache;
use civ5vp_toolchain::BootstrappedToolchain;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(output), Some(work)) = (args.next(), args.next()) else {
        eprintln!("usage: build-luajit <output file> <work folder>");
        return ExitCode::from(2);
    };
    let (sender, events) = channel::<civ5vp_core::ProgressEvent>();
    let printer = std::thread::spawn(move || {
        for event in events {
            eprintln!("{}", event.message);
        }
    });
    let progress = ProgressReporter::to_channel(sender);
    let mut notice = None;
    let built = LuaJitCache::new(work.join("luajit-cache"))
        .materialize(&progress)
        .and_then(|source| {
            notice = Some(source.join("COPYRIGHT"));
            // On Windows the build's own tools run directly; elsewhere under a Proton's wine,
            // found where the launcher looks for one.
            BootstrappedToolchain::new(work.join("toolchain-cache"))
                .build_luajit_engine(&source, &progress)
        });
    drop(progress);
    let _ = printer.join();
    let engine = match built {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!("{}\n{}", error.message(), error.detail());
            return ExitCode::FAILURE;
        }
    };
    if let Some(parent) = output.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let notice_to = output.with_file_name("LuaJIT-COPYRIGHT.txt");
    let copied = std::fs::copy(&engine, &output).and_then(|_| match &notice {
        Some(notice) => std::fs::copy(notice, &notice_to).map(|_| ()),
        None => Err(std::io::Error::other("no LuaJIT source")),
    });
    match copied {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("could not write {} and its notice: {error}", output.display());
            ExitCode::FAILURE
        }
    }
}
