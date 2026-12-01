# The Vox Populi intro is taken out

From 0.1.8 to 1.0.0 the installer could put a short Vox Populi intro in place of Brave New
World's opening movie (ADR-0006's third Replaced File; ADR-0009, ADR-0015). The video had no
recorded origin or licence (ADR-0025), and the owner decided it should not be a risk at all,
ever (2026-12-01): not offered, not downloaded, not in the project.

## The decision

- **Not offered.** The checkbox is gone, and with it the configuration's choice. A settings
  file that still says `opening-movie-vp = on` is read past.
- **Not downloaded, not carried.** The download, its pinned commit and its cache are gone. An
  `intro-cache/` an earlier installer left in the App Data Store is deleted at start.
- **Not in the project.** `assets/intro/` is deleted, and the files are taken out of the
  repository's history on GitHub, with the release downloads that had them built in
  (0.1.8 to 0.1.11).
- **Undone where it was done.** A player whose game holds the intro gets the game's own movie
  back: every Deployment and Uninstall puts back the original an earlier installer saved, as it
  does for an unticked LuaJIT or menu theme. To know an intro when it meets one - so that it is
  never saved as "the original" - the installer keeps only the two files' lengths and FNV-1a
  hashes (`INSTALLER_INTROS`), no part of the video. A player who cleared the App Data Store
  while the intro was in has no saved original; there the installer says so, and Steam's
  "Verify integrity of game files" brings the movie back.

## Consequences

- Older tags no longer build: their code names files the rewritten history does not have.
- The released 1.0.0 downloaded the intro from a pinned commit of this repository; once that
  commit is gone from GitHub, its intro option fails with a download error and changes nothing.
