#!/usr/bin/env python3
"""Write assets/THIRD-PARTY-LICENSES.txt: the licences of every Rust library a released
installer is built from, for the page's "About and licences".

Run from the repository root after any change to Cargo.lock:

    python3 scripts/third-party-licenses.py

The libraries are the ones the installer's binary links on the platforms a release is built
for (Linux and Windows, x86-64), by `cargo metadata`; a library used only by tests is left
out. Each library's licence files are read from its own package, as cargo unpacked it.

A text is printed once for all the libraries that carry it. Most libraries carry the same
few licences, each with its own copyright line and its own line ends: 44 copies of the
Apache licence and 176 of the MIT one would be half the file. So texts that are the same
but for their copyright lines and their white space are one text, printed once, with each
library's copyright lines above it (`same_licence` has the two other things that may differ).
A text only one library carries, or that differs in any other word, is printed whole as its
library ships it.

The first line records a checksum of Cargo.lock, which a test compares (`about.rs`), so a
stale file fails the tests.
"""
import json
import re
import subprocess
import sys
import textwrap
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
BINARY = "civ5vp-installer"
LICENCE_FILE = re.compile(r"^(licen[sc]e|copying|notice|unlicense|copyright)", re.IGNORECASE)
# A copyright line: "Copyright (c) 2014 Someone", "Copyright 2019 The Authors", "(c) 2014 Someone".
# Capital C only, and a bare "(c)" only before a year: "COPYRIGHT HOLDERS", "copyright license
# to reproduce" and the Apache licence's clause "(c) You must retain" begin lines of the
# licences' own sentences.
COPYRIGHT_LINE = re.compile(
    r"^\s*(Copyright\b.*(\d{4}|\([cC]\)|©|[\[{<]y(ear|yyy)[\]}>])|(\([cC]\)|©)\s*\d{4})"
)
# The line a licence's own text leaves for a name to be filled in: nobody's notice.
BLANK_COPYRIGHT_LINE = re.compile(r"[\[{<]y(ear|yyy)[\]}>]")


def checksum(data: bytes) -> str:
    """FNV-1a, 64 bits: the test computes the same."""
    value = 0xCBF29CE484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{value:016x}"


def linked(target: str) -> dict:
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    meta = json.loads(out)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = next(p["id"] for p in meta["packages"] if p["name"] == BINARY)
    seen, queue = set(), [start]
    while queue:
        at = queue.pop()
        if at in seen:
            continue
        seen.add(at)
        for dep in nodes[at]["deps"]:
            # A library only tests use is not in the binary.
            if any(kind["kind"] != "dev" for kind in dep["dep_kinds"]):
                queue.append(dep["pkg"])
    members = set(meta["workspace_members"])
    return {i: packages[i] for i in seen if i not in members}


def without_copyright_lines(text: str) -> tuple[str, list[str]]:
    """A licence text without its copyright lines, and the lines that name somebody."""
    kept, notices = [], []
    for line in text.split("\n"):
        if COPYRIGHT_LINE.match(line):
            if not BLANK_COPYRIGHT_LINE.search(line):
                notices.append(line.strip())
        else:
            kept.append(line)
    return re.sub(r"\n{3,}", "\n\n", "\n".join(kept)).strip(), notices


APACHE_START = "Apache License Version 2.0, January 2004"
APACHE_END = "END OF TERMS AND CONDITIONS"
APACHE_APPENDIX = ("APPENDIX: How to apply the Apache License to your work.", "limitations under the License.")


def same_licence(text: str) -> str:
    """What two copies of one licence have alike: texts with the same value are one text."""
    body, _ = without_copyright_lines(text)
    words = " ".join(body.split())
    # The licence's address as http or https, and the blank for a name as [yyyy] or {yyyy}.
    words = words.replace("https://", "http://")
    words = re.sub(r"[\[{]([^\]}]*)[\]}]", r"[\1]", words)
    # The Apache licence ends at its terms' end. The appendix after it tells an author how
    # to put the licence on a work, and half the libraries leave it out.
    if words.startswith(APACHE_START) and APACHE_END in words:
        terms, after = words.split(APACHE_END, 1)
        after = after.strip()
        appendix_only = after.startswith(APACHE_APPENDIX[0]) and after.endswith(APACHE_APPENDIX[1])
        if (not after or appendix_only) and APACHE_START not in after:
            words = terms + APACHE_END
    return words


def licence_texts(carried: list[tuple[str, str]]) -> list[str]:
    """The lines for every licence text, each once: `carried` is (library, text) pairs."""
    groups: dict[str, list[tuple[str, str]]] = {}
    for name, text in carried:
        groups.setdefault(same_licence(text), []).append((name, text))

    lines = []
    ordered = sorted(groups.values(), key=lambda group: (-len(group), group[0][0].lower()))
    for group in ordered:
        names = sorted({name for name, _ in group}, key=str.lower)
        lines += ["", "=" * 80, *textwrap.wrap("For: " + ", ".join(names), 96), "=" * 80, ""]
        texts = {text for _, text in group}
        if len(texts) == 1:
            lines.append(texts.pop())
            continue
        # The same licence under several copyright lines: whose is whose, then the text once.
        unfilled = []
        named = False
        for name, text in sorted(group, key=lambda pair: pair[0].lower()):
            _, notices = without_copyright_lines(text)
            if not notices:
                unfilled.append(text)
            for notice in dict.fromkeys(notices):
                lines.append(f"{name}: {notice}")
                named = True
        if named:
            lines.append("")
        # A copy nobody filled a name into is the licence's own text, whole - the longest,
        # which has the appendix; failing that, the first copy with its copyright lines
        # taken out, as they stand above.
        lines.append(max(unfilled, key=len) if unfilled else without_copyright_lines(group[0][1])[0])
    return lines


def main() -> int:
    found = {}
    for target in TARGETS:
        found.update(linked(target))
    libraries = sorted(found.values(), key=lambda p: (p["name"].lower(), p["version"]))

    carried: list[tuple[str, str]] = []
    without = []
    for package in libraries:
        name = f'{package["name"]} {package["version"]}'
        folder = Path(package["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and LICENCE_FILE.match(f.name))
        if not files:
            without.append(name)
        for file in files:
            text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            carried.append((name, text))

    lock = (ROOT / "Cargo.lock").read_bytes().replace(b"\r\n", b"\n")
    lines = [
        f"Cargo.lock {checksum(lock)}",
        "",
        "THE LIBRARIES THE INSTALLER IS BUILT FROM",
        "",
        "The Civilization 5 VP Installer is built from these Rust libraries. Each is its authors'",
        "work, under the licence named beside it; the licences' texts follow the list.",
        "",
    ]
    for package in libraries:
        licence = package.get("license") or "see its licence file"
        lines.append(f'{package["name"]} {package["version"]} - {licence}')
    if without:
        lines += ["", "These name their licence in the list above and ship no licence file of their own;",
                  "the standard texts of those licences are among the texts below:"]
        lines += textwrap.wrap(", ".join(without), 96)
    texts = licence_texts(carried)
    lines += texts
    out = ROOT / "assets" / "THIRD-PARTY-LICENSES.txt"
    out.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{out.relative_to(ROOT)}: {len(libraries)} libraries, {texts.count('=' * 80) // 2} "
          f"licence texts, {sum(line.count(chr(10)) + 1 for line in lines)} lines, "
          f"{out.stat().st_size // 1024} KB; "
          f"{len(without)} without a licence file")
    return 0


if __name__ == "__main__":
    sys.exit(main())
