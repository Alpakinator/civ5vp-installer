//! Checks a mods list the way the launcher reads it: `check_catalogue <list> [<list before>]`.
//! The mods list's repository runs it on every change (ADR-0036), so its rules are the
//! launcher's own, written once (owner, 2026-12-07). Prints each problem and fails, or says the
//! list is good.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: check_catalogue <mods-catalogue.txt> [<the list before the change>]");
        return ExitCode::from(2);
    };
    let read = |path: &str| {
        std::fs::read_to_string(path).unwrap_or_else(|error| {
            eprintln!("{path}: {error}");
            std::process::exit(2);
        })
    };
    let text = read(path);
    let previous = args.get(1).map(|before| read(before));
    let problems = civ5vp_core::check_catalogue(&text, previous.as_deref());
    // On GitHub each problem is an error annotation, shown beside the change.
    let on_github = std::env::var("GITHUB_ACTIONS").is_ok_and(|value| value == "true");
    for problem in &problems {
        if on_github {
            println!("::error file={path}::{problem}");
        } else {
            println!("{problem}");
        }
    }
    if problems.is_empty() {
        println!("{path}: good - every mod as the launcher needs it.");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
