# The Vox Populi intro is downloaded when it is wanted, not carried in the binary

**Superseded by ADR-0032: the intro is gone from the installer and its files from the project.**

ADR-0009 had each build carry the intro its game can play: the WMV in the Windows exe, the WebM
in the Linux binary. That was 10.3 MB of a 38.7 MB Windows exe and 2.2 MB of the Linux binary,
for an option most players leave unticked, and the largest single thing in either.

## Decision

The binaries carry neither encoding. When a configuration plays the intro, the Core asks the
Installation Sources boundary for it (`SourceProvider::fetch_vox_populi_intro`), which downloads
this build's encoding from the project's own repository at a pinned commit, checks it by length
and SHA-256 (`docs/pinned-artifacts.md` section 8), and keeps it in the App Data Store. The Core
reads the file and refuses it unless it is one of the intros it knows (`INSTALLER_INTROS`), since
an intro it could not recognise would later be banked as the game's own movie.

The download happens first in an install, before the Installation Source is fetched or a DLL
built: it is small, and a failure should cost the player seconds, not a compile.

## Why not a smaller WMV

WMV2 needs four to five times VP9's bitrate for the same picture, and the game plays the movie
through DirectShow, which on Windows decodes the WMV family but not WebM, and has no MP4 reader.
VC-1 (WMV3) would halve the file, but no encoder for it runs outside Windows. A lower WMV2
bitrate is visible. So the Windows encoding stays as it is, and moves out of the exe instead.

## Consequences

- Swapping the intro in needs the internet once per machine, as a Release install already does.
  Putting the original back never does: the Backup Store holds it.
- A cached copy that no longer verifies is downloaded again; one that does is used offline.
- The intro joins the other pinned downloads, so a re-edit means new files in `assets/intro/`,
  a new commit pin and hashes here, and its length and FNV-1a in `INSTALLER_INTROS` beside the
  old ones (ADR-0009).
- The preview build's placeholder provider refuses the intro, as it refuses the Upstream Cache:
  both need the network.
