#!/usr/bin/env bash
# Puts the mods list online into assets/mods-catalogue.txt, for a build to carry the latest one
# (owner, 2026-12-09: the copy in the launcher kept in step with the list, ADR-0036). A launcher
# uses the copy it carries only until it has downloaded the list, so a stale copy is no fault,
# and the build goes on with the repository's copy, with a warning, when the list cannot be
# had: unreachable, read wrong by this launcher's rules (`check_catalogue`, the rules the list's
# repository checks every change with), or of a lower revision than the copy - which launchers
# would never take over it. The tests keep to the repository's copy: its mods are in the
# pictures they compare.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

url=https://raw.githubusercontent.com/Alpakinator/civ5vp-mods-catalogue/main/mods-catalogue.txt
copy=assets/mods-catalogue.txt
online=$(mktemp)
trap 'rm -f "$online"' EXIT
revision() { sed -n 's/^revision *= *\([0-9][0-9]*\) *$/\1/p' "$1" | head -n 1; }
keep() {
  echo "::warning::$1: the build carries the repository's mods list, revision $(revision "$copy")."
  exit 0
}

curl -fsSL --retry 3 --retry-all-errors -o "$online" "$url" || keep "The mods list could not be downloaded"
cargo run --quiet --locked -p civ5vp-core --example check_catalogue -- "$online" \
  || keep "The mods list online breaks the launcher's rules"
new=$(revision "$online")
old=$(revision "$copy")
[ "${new:-0}" -ge "${old:-0}" ] || keep "The mods list online is of revision ${new:-none}, below the repository's"
cp "$online" "$copy"
echo "The build carries the mods list online, revision $new."
