# One page, one button, decided by the Deployment State

After ticket 25 the window had a Play panel at the top with every mod in MODS, Vox Populi's own
folders included, and a second mod list for the Modpack at the bottom, beside Install. The
owner found it chaotic (2026-11-25): two lists of the same mods, the installer's own folders
offered for ticking, Play at the top and Install at the bottom. The installer is used by Vox
Populi veterans, by new players, by young players who know a phone better than a PC, and by
modpack makers such as Agivan, who build packs to upload to CFC.

## The decision

One page, one column, in this order:

- **The card.** The Flavor dropdown, Vox Populi with EUI by default. Under it, how the
  selection reaches the game: **Through the Mods menu** or **As a modpack**, two choice
  buttons side by side, the chosen one said in a line under them rather than in a hover box a
  phone does not have. Then a line on what is installed, and **one button**, whose words the
  Core decides:

  | Deployment State | Button |
  | --- | --- |
  | Not installed | Install Vox Populi (Build the modpack) |
  | Another Version installed | Update to Release-x (Install Release-x when one is picked) |
  | Same Version, other choices | Apply changes (Rebuild the modpack) |
  | Current | Play |

  While something other than the choice is installed, a quieter "Play what is installed" sits
  under it. Once a Modpack is built, "Open the modpack folder" does too: a pack maker's next
  step is the pack.
- **The player's own mods,** one list in the card, whatever reaches the game. The installer's
  own folders are not in it: whatever of them is installed is ticked at Play. As a modpack the
  same ticks are what the pack bakes in, and a mod the pack cannot carry is shown unticked with
  the reason under it; the tick is kept for the Mods menu.
- **More options**, folded: Version, the four game options, the game folders, Install again,
  Uninstall, Storage.
- **For mod developers**, folded: the Local Repo, Debug, Install from the checkout, Check and
  its report.
- The run's steps ("Details") are the card's, under the bar, folded until asked for (owner,
  2026-12-01). Until then they were a section of their own, Activity, at the foot of the page.

The game folders come out of the fold only while the installer cannot find the game.

## The Deployment State

`Core::deployment_state(chosen, folders)` answers the button. A finished Deployment records its
Install Configuration and the MODS folder it went to as `deployed.txt` in the work directory;
Uninstall removes it. The state compares the record with the choice: present in the game, same
source, same choices (a Mods Deployment's own mods are ticked at Play, not installed, so they
do not count). An install older than the record is read from the deployed DLL's Build
Fingerprint sidecar, which names the Version but not the choices, so those are taken to be the
ones made.

## Alternatives not taken

- **Two tabs, Play and Install.** The app-store pattern a phone user knows, but a tab hides
  the other half's state, and the one-button card already says which half is needed.
- **The Modpack as a separate page** with its own list. Two lists of the same mods was the
  complaint.
- **A checkbox "Start without the Mods menu" at the foot of the list** (the first one-page
  build). Right in a player's words, but a modpack maker looks for the word "modpack", and
  under the list it read as an afterthought (owner, 2026-11-26, for Agivan's sake).

## Consequences

- The shell no longer decides what is installed; it asks the Core, every few seconds and
  whenever the choice changes, because a player can remove files by hand.
- An install from before the record can show Play while its choices (EUI, 43 Civs) differ
  from the screen's, until the next install writes the record.
