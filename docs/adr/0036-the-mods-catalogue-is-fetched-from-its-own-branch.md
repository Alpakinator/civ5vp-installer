# The mods catalogue is fetched from a branch of its own

The catalogue (ADR-0028) was built into the installer: adding one mod to it was a release, and
every player downloaded the whole program - some 30 MB - for a few lines of text. The owner
expects many such changes.

## The decision

- **Every installer fetches the catalogue** from the repository's `catalogue` branch -
  `https://raw.githubusercontent.com/Alpakinator/civ5vp-installer/catalogue/mods-catalogue.txt`
  - at start and every half hour, off the thread that draws, and keeps the last good copy in
  the App Data Store (`mods-catalogue.txt`). A mod added on that branch is offered by every
  installer, those already out there included, at its next start. No release, no build.
- **A branch of its own**, holding that one file: editing the list never touches the code's
  branches, and works from GitHub's own editor.
- **What is offered:** the fetched list while its `revision` is not behind the built-in one's,
  else the built-in list - so an installer updated since its last fetch is never held back by
  an older copy. The owner raises `revision` with every change.
- **What is refused:** a list of a later `format` than the installer reads - an older
  installer keeps the list it has rather than misread a new one - and a text with no whole mod
  in it (an error page). Refused or unreachable, the list there is stays; the log says why.
- **The same trust as before.** Only the repository's owner can change the branch, as only they
  can publish a release, and every download is still held against the mod ID the list gives
  for it: a list that sends a mod's link somewhere else gets it refused.
- **Tests never reach the network:** the fetch is attached only by the real binary.

## Consequences

- A change to how the installer handles mods - a new kind of download - still needs a release;
  only the list's contents are fetched.
- Releasing the installer means copying the branch's list into `assets/mods-catalogue.txt`, so
  a fresh install that cannot reach GitHub offers the same mods.
