//! Rule 1, read off the dependency graph `cargo metadata` reports for this machine's platform.

#![allow(
    clippy::disallowed_methods,
    reason = "rule 5 is about the shipped installer; this test asks cargo for the graph"
)]

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// The crates that mean a window. Whatever reaches one of them is not headless.
const UI_CRATES: [&str; 4] = ["egui", "eframe", "winit", "wgpu"];

/// The one crate allowed to reach them: the egui shell.
const SHELL: &str = "civ5vp-installer";

fn cargo(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .output()
        .expect("cargo runs");
    assert!(
        output.status.success(),
        "cargo {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("cargo prints UTF-8")
}

/// The workspace's graph, filtered to the platform the tests run on: both CI platforms run
/// this, and a filtered graph needs nothing downloaded beyond what the build already fetched.
fn metadata() -> Value {
    let version = cargo(&["-vV"]);
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .expect("cargo -vV names the host");
    let json = cargo(&[
        "metadata",
        "--format-version",
        "1",
        "--locked",
        "--filter-platform",
        host,
    ]);
    serde_json::from_str(&json).expect("cargo metadata is JSON")
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

#[test]
fn the_core_has_no_dependencies() {
    let metadata = metadata();
    let core = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|package| package["name"] == "civ5vp-core")
        .expect("the workspace has civ5vp-core");
    let shipped: Vec<String> = core["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|dependency| dependency["kind"] != "dev")
        .map(|dependency| {
            let kind = dependency["kind"].as_str().unwrap_or("normal");
            format!("{} ({kind})", text(&dependency["name"]))
        })
        .collect();
    assert!(
        shipped.is_empty(),
        "CODING_STANDARDS.md rule 1: crates/core is plain std with no dependencies at all; that \
         is what keeps it headless by construction. It now depends on {shipped:?}. Put the code \
         that needs it in a boundary crate (sources, toolchain, modpack) behind one of the Core's \
         three traits. A [dev-dependencies] entry for tests is fine."
    );
}

#[test]
fn only_the_shell_reaches_a_ui_crate() {
    let metadata = metadata();
    let names: BTreeMap<&str, &str> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|package| (text(&package["id"]), text(&package["name"])))
        .collect();
    // What each package needs to build and run: normal and build edges, never dev ones.
    let edges: BTreeMap<&str, Vec<&str>> = metadata["resolve"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|node| {
            let shipped = node["deps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|dep| {
                    dep["dep_kinds"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|kind| kind["kind"] != "dev")
                })
                .map(|dep| text(&dep["pkg"]))
                .collect();
            (text(&node["id"]), shipped)
        })
        .collect();

    let mut offences = Vec::new();
    for member in metadata["workspace_members"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let member = text(member);
        if names.get(member) == Some(&SHELL) {
            continue;
        }
        // Breadth first, remembering how each package was reached, so the message can name
        // the chain rather than only its end.
        let mut reached_from: BTreeMap<&str, &str> = BTreeMap::new();
        let mut queue = VecDeque::from([member]);
        while let Some(id) = queue.pop_front() {
            let name = names.get(id).copied().unwrap_or(id);
            if UI_CRATES.contains(&name) {
                let mut chain = vec![name];
                let mut at = id;
                while let Some(parent) = reached_from.get(at) {
                    chain.push(names.get(parent).copied().unwrap_or(parent));
                    at = parent;
                }
                chain.reverse();
                offences.push(chain.join(" -> "));
                break;
            }
            for next in edges.get(id).into_iter().flatten() {
                if *next != member && !reached_from.contains_key(next) {
                    reached_from.insert(next, id);
                    queue.push_back(next);
                }
            }
        }
    }
    assert!(
        offences.is_empty(),
        "CODING_STANDARDS.md rules 1 and 3: only crates/installer, the egui shell, may depend on \
         a UI crate; the Core and the boundary crates stay headless. Found: {offences:?}. Move \
         the part that needs the UI into crates/installer, which calls the headless crate and \
         draws what it returns."
    );
}
