//! The direct launch plan for this machine's real game, printed and not run (ADR-0043):
//! compare it with the command Steam logs for a Play (`logs/console_log.txt`, "Game process
//! added"). Ignored: it needs a real Steam and game.
//!
//! ```text
//! CIV5VP_REAL_GAME="/…/steamapps/common/Sid Meier's Civilization V" \
//! CIV5VP_REAL_DOCUMENTS="/…/My Games/Sid Meier's Civilization 5" \
//! cargo test -p civ5vp-core --test real_direct_launch -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::print_stdout)]

use std::path::PathBuf;

use civ5vp_core::{GameFolders, SearchLocations, direct_launch};

#[test]
#[ignore = "needs this machine's real Steam and game"]
fn real_direct_launch_plan() {
    let locations = SearchLocations::for_this_platform();
    let game = PathBuf::from(std::env::var_os("CIV5VP_REAL_GAME").expect("CIV5VP_REAL_GAME"));
    let documents =
        PathBuf::from(std::env::var_os("CIV5VP_REAL_DOCUMENTS").expect("CIV5VP_REAL_DOCUMENTS"));
    let folders = GameFolders {
        mods: documents.join("MODS"),
        dlc: game.join("Assets/DLC"),
        text: documents.join("Text"),
        game_root: game,
    };
    let plan = direct_launch(&folders, &locations, true).unwrap();
    println!("program {}", plan.program.display());
    for argument in &plan.arguments {
        println!("argument {}", argument.to_string_lossy());
    }
    for (name, value) in &plan.environment {
        println!("env {}={}", name.to_string_lossy(), value.to_string_lossy());
    }
    println!("directory {}", plan.directory.display());
}
