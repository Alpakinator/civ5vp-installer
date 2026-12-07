#!/usr/bin/env bash
# The notes of a release page: the downloads first, then what a player reads.
#
#   scripts/release-notes.sh <tag> <owner/repository> < CHANGELOG.md > notes.md
#
# Run by the release job (.github/workflows/release.yml) and runnable here, to see a page
# before it is published. The launcher's "What is new" opens this page, and a player came
# for the download: with the whole changelog above them, the links were a long scroll down
# (owner, 2026-12-07). So the page opens with a link for each system, then the version's
# Highlights, and folds every other change under "All changes". A section with no
# Highlights is short enough to show whole.
#
# CHANGELOG.md is wrapped at 100 columns and GitHub shows every line break in release
# notes, so each entry's lines are joined into one.
set -euo pipefail
tag="$1"
repository="$2"
download="https://github.com/${repository}/releases/download/${tag}"

section=$(awk -v version="${tag#v}" '
  /^## / { if (item != "") print item; item = ""; inside = ($2 == version); next }
  !inside { next }
  /^  [^ ]/ && item != "" { line = $0; sub(/^ +/, "", line); item = item " " line; next }
  { if (item != "") print item; item = "" }
  /^- / { item = $0; next }
  { print }
  END { if (item != "") print item }
')
if ! grep -q '[^[:space:]]' <<<"${section}"; then
  echo "::warning::CHANGELOG.md has no section for ${tag#v}" >&2
fi

cat <<NOTES
> [!IMPORTANT]
> **Download:** [Windows](${download}/civ5vp-installer-windows-x86_64.exe) · [Linux](${download}/civ5vp-installer-linux-x86_64.tar.gz)
>
> **Linux:** extract the \`.tar.gz\` and open the file inside. The plain \`civ5vp-installer-linux-x86_64\` below won't start on a click, because a browser saves it without permission to run; to use it anyway, run \`chmod +x\` on it once, then start it from a terminal.

NOTES

if grep -q '^### Highlights' <<<"${section}"; then
  # Highlights, up to the next heading, then the rest folded. A blank line after <summary>
  # is what makes GitHub read the folded part as Markdown.
  awk '/^### / { n++ } n <= 1 { print }' <<<"${section}" | sed '/^### Highlights/,$!d'
  echo
  echo "<details><summary><b>All changes</b></summary>"
  echo
  awk '/^### / { n++ } n >= 2 { print }' <<<"${section}"
  echo
  echo "</details>"
else
  printf '%s\n' "${section}"
fi
