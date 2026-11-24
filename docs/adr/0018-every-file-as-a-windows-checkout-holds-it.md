# Every file as a Windows checkout holds it

Upstream builds every Release on Windows. Git for Windows installs with `core.autocrlf = true`,
so its checkout holds every text file with `\r\n` line ends; the repository's `.gitattributes`
adds `eol=crlf` for `.lua`, `.xml`, `.sql`, `.cpp` and a few more, and says nothing about the
rest. ModBuddy and `generate_modinfo.py` hash those Windows bytes into each `.modinfo`, and the
official installer ships them.

Anywhere else the bytes differ. A Linux checkout of `Release-5.5` holds about 230 of `(2)`'s
files (`.fxsxml`, `.ftsxml`, `.civ5proj`, `.modinfo`, which no attribute names) with `\n`, so
229 of `(2)`'s md5s looked stale on a Release that was built correctly. The installer's own
Upstream Cache wrote blobs exactly as stored, mostly `\n`, so a GitHub install differed from
the official installer in about 1,700 files - and the game keeps a text value's line ends, so
a Modpack built here held slightly different text than one built on Windows. The developer
has been chasing this for months.

## The decision

The bytes of a Windows checkout are the one form of a file, everywhere the installer meets one:

- **The Upstream Cache unpacks a Version as git on Windows would**, on every machine: the
  commit's own `.gitattributes`, and `core.autocrlf = true` for every other text file; binary
  files as stored. Read from the cache repository alone, never this machine's git
  configuration, with no filter drivers, so nothing in a repository can run a program
  (`crates/sources/src/upstream.rs`, `windows_checkout_options`). A tree unpacked before this
  is unpacked again, once.
- **Every md5 the installer writes or compares** - Modinfo Completion, a generated modinfo,
  Check, Prepare Release - is of the file as a Windows checkout holds it (`md5::modinfo_md5`):
  a text file with every bare `\n` made `\r\n`, a binary one (a NUL in its first 8000 bytes,
  git's test) as it is. A Local Repo is never written (rule 6), so its files are hashed in
  that form rather than converted.

## Evidence

- `Release-5.5` unpacked by the Upstream Cache: all 2,207 md5s in its modinfos match their
  files. Unpacked as stored, 229 of `(2)`'s 1,372 do not.
  (`crates/sources/tests/real_upstream.rs`, `a_release_unpacks_to_the_bytes_its_modinfos_hash`.)
- On the developer's Linux checkout of `unit-cycling-5.5`, Check went from 231 stale md5s to
  the one file the branch changed.
- The fast suite holds each rule: `upstream_cache.rs` (an attribute's `eol=crlf` and `eol=lf`,
  `-text`, an unnamed text file, a binary one, one already in Windows line ends) and
  `md5.rs`.

## Consequences

- One rebuild of a compiled DLL from the Upstream Cache, whose sources now have other bytes.
- The other half is upstream's: `* text=auto eol=crlf` in `.gitattributes` would make every
  checkout hold these bytes, on any OS. Not this repository's to change; proposed separately.
