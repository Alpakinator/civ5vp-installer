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

## Amended 2026-12-07: a repository of its own

The owner means to hand the list to other Vox Populi developers, without access to the
installer's code - and GitHub gives access per repository, so whoever may push to the
`catalogue` branch may push to the code too, and push a `v*` tag, which publishes a release.

- **The list moves to `github.com/Alpakinator/civ5vp-mods-catalogue`**, its `main` branch, one
  file as before. Launchers from 1.2 fetch
  `https://raw.githubusercontent.com/Alpakinator/civ5vp-mods-catalogue/main/mods-catalogue.txt`.
- **Launchers 1.0 and 1.1 keep reading the `catalogue` branch here**, and a workflow of this
  repository (`catalogue-copy.yml`) copies the list into it every hour - only a whole list, and
  only one of a higher revision. It runs here, with this repository's token: a token kept in the
  list's repository to push here could be read by anyone able to change that repository's
  workflows. The branch is no longer edited by hand.
- **Every change there is checked** - on every push and pull request, by the launcher's own
  code: the list repository's workflow fetches this public repository and runs
  `cargo run -p civ5vp-core --example check_catalogue`, which is `check_catalogue`, the same
  rules the launcher's tests hold its built-in copy to, and the headings one constant,
  `MOD_HEADINGS` (owner, 2026-12-07: the rules written once, not again in a script there) - the
  way the launcher reads the file: a block it would drop, a heading it does not know, a page of
  changes missing for a mod not on GitHub, a revision not raised. The check reports; it gates
  only where the repository's settings require it before a merge.
- **A release still copies the list** - now from that repository - into
  `assets/mods-catalogue.txt`, for a first start offline.
- The first revision there is 6: the branch's revision 5 (Accurate Earth, under a new heading,
  Map) and `main`'s (the forum pages of the Dropbox mods) were two different lists of the same
  revision, merged.
