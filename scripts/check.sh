#!/usr/bin/env bash
# The checks every commit (.githooks/pre-commit) and every CI run go through, from this one
# script: clippy, which holds CODING_STANDARDS.md rules 5, 8, 9 and 18 through clippy.toml and
# the crate roots, and crates/standards, which holds rules 1, 2, 4, 6 and 14.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --locked -p civ5vp-standards
