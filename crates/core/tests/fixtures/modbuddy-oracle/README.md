What upstream's `scripts/generate_modinfo.py` writes for `release-1.0/Community Patch`, made once
with the POSIX wrapper in `.scratch/civ5vp-installer/tools/modinfo/gen_posix.py`, with one line
taken out: the `<File>` for `Core Files/Core Tables/SampleEvents.xml`, a standard exclusion the
installer never deploys and so never lists (ADR-0016).

Its md5s were then retaken as a Windows checkout holds each file (`\n` made `\r\n` in text
files), the one md5 rule of ADR-0018: the generator on Linux hashes the Linux checkout's bytes.
