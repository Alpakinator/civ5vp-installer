#!/usr/bin/env python3
"""Write assets/THIRD-PARTY-LICENSES.txt: the licences of every Rust library a released
installer is built from, for the page's "About and licences".

Run from the repository root after any change to Cargo.lock:

    python3 scripts/third-party-licenses.py

The libraries are the ones the installer's binary links on the platforms a release is built
for (Linux and Windows, x86-64), by `cargo metadata`; a library used only by tests is left
out. Each library's licence files are read from its own package, as cargo unpacked it, and
identical texts are printed once under the libraries they belong to. The first line records
a checksum of Cargo.lock, which a test compares (`third_party.rs`), so a stale file fails
the tests.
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


def main() -> int:
    found = {}
    for target in TARGETS:
        found.update(linked(target))
    libraries = sorted(found.values(), key=lambda p: (p["name"].lower(), p["version"]))

    texts: dict[str, list[str]] = {}
    without = []
    for package in libraries:
        name = f'{package["name"]} {package["version"]}'
        folder = Path(package["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and LICENCE_FILE.match(f.name))
        if not files:
            without.append(name)
        for file in files:
            text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            texts.setdefault(text, []).append(name)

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
    for text, names in sorted(texts.items(), key=lambda item: (-len(item[1]), item[1][0].lower())):
        named = textwrap.wrap("For: " + ", ".join(sorted(set(names), key=str.lower)), 96)
        lines += ["", "=" * 80, *named, "=" * 80, "", text]
    out = ROOT / "assets" / "THIRD-PARTY-LICENSES.txt"
    out.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{out.relative_to(ROOT)}: {len(libraries)} libraries, {len(texts)} licence texts, "
          f"{out.stat().st_size // 1024} KB; {len(without)} without a licence file")
    return 0


if __name__ == "__main__":
    sys.exit(main())
