# A short list of mods the installer downloads into MODS, updates and takes back

The owner asked for a list of stable, well-made mods for Vox Populi that the installer itself
downloads and puts into the MODS folder - and from there into a Modpack, for whoever builds
one - with an Update button for each, a warning that an update may break saved games, a check
whether it does, and a way back if it does (2026-12-01).

## The decision

**The catalogue** is a text file built into the installer (`assets/mods-catalogue.txt`): for
each mod a key, its name, its authors as its `.modinfo` names them, its mod ID, and the
address its author keeps the newest version at. The owner chooses what is on it. It starts with
three: More Wonders, Enlightenment Era, Unit Scaling and Formation.

**Where the files come from.** The address is the author's own Dropbox folder, asked for as a
download (`dl=1`), which needs no account. Dropbox answers with a zip made on the way out: the
mod's files, or the one archive the author put in the folder - a .7z for More Wonders - with
the mod in it. The installer unpacks either, and the archive inside in turn, and takes the
folder with the one `.modinfo` nearest the top as the mod. CivFanatics, where most mods of the
Community Patch Project's forum are kept, is not downloaded from: its pages answer a program
with a check that the visitor is a browser, and its attachments want an account. Getting
round that is not something the installer does; a mod kept only there comes onto the list
when its author keeps a copy somewhere a program is let in.

**One rule for every mod.** Nothing in the installer knows one mod of the catalogue from
another: a block of the catalogue is a name, an ID and an address, and what a download must
be is the same for all of them and written at the top of that file - an address that needs no
account; in it one mod, as its files, one folder of them or one .zip or .7z of them, with
nothing beside it; one `.modinfo` with the ID the catalogue has, a higher version number for
every version, and `AffectsSavedGames` set truthfully. A mod that does not fit is not given
a rule of its own. The download is refused, with the reason in the log, and it is for its
author to put right (owner, 2026-12-01: "I'd rather tell mod makers to fix their mods"). The
tests take whichever mod the catalogue lists first, so the list changes without them.

**A download is checked before MODS is touched.** HTTPS only. The download is unpacked in the
App Data Store, never in MODS; a file whose name would land outside the folder it is unpacked
into stops the unpacking, and so do more files or bytes than any mod is. Then its `.modinfo`
must name the ID the catalogue has for that mod: a link that has come to hold something else
puts nothing into MODS. Nothing downloaded is ever run - a mod is data the game reads, as
every mod in MODS is. The link itself is trusted as far as its author is: there is no
checksum to pin, because the newest version is the point.

**Whose a mod is.** A mod the installer downloaded is in a record among the installer's
backups, which Clear stored data keeps. A mod of the catalogue that is in MODS and not in the
record is the player's: it is listed as every mod is, with no Update button, and a download
of it is refused with the folder named. The installer never replaces what it did not put
there.

**Update** downloads the newest version again and compares it, file by file, with the one in
MODS. The same: said, and nothing changes. Different: the one in MODS is moved out and kept -
one version back, no more - and the new one takes its place, in a folder named for the mod and
its version. The two are never in MODS together; the game would list both.

**What an update means for saved games** is read from the two versions, not guessed. A save
names every mod it was made with that sets `AffectsSavedGames`, by ID and version, and the
game loads it only with exactly those. So:

- neither version affects saved games: saves load as before;
- one does and the version number changed: saves made with the old one will not load;
- one does and the files changed under the same number: the game loads them, and what they
  do then is the mod's to say - "may not load as they did".

This is said on the card when the update is done, in the warning colour for the last two,
with the button that undoes it named. It cannot be said before the download: the new version's
number is in the download. So the tooltip on Update gives the general warning, and the answer
follows the click.

**Revert** swaps the version in MODS with the kept one. The one taken out is kept in its
stead, so Revert is undone by Revert, and Update brings the newest again.

**Not under a running game**, which has its mods open; and not while an install runs. A
download runs as an install does - the bar, the steps under Details, Cancel until MODS is
written.

## What was left out

- **A catalogue fetched from the network**, so that mods are added without a release of the
  installer. It would let whoever controls that file put any download into every player's
  MODS folder; the list is short and changes rarely. Built in for now.
- **"An update is there" before the click.** It would mean downloading every mod at every
  start - there is no cheap way to ask Dropbox whether a folder changed.
- **Pinned checksums.** They would turn every update of a mod by its author into a refusal
  until the installer is released again.
- **More than one version back.** A hundred megabytes and more a version.
- **Updating a Modpack built before.** It still holds the version it was built with; the card
  says so when a mod is updated in Modpack mode, and the next build takes the new one.

## Dependencies

`flate2` (already in the tree through others) reads the zip's deflated members; `sevenz-rust2`
with only its Deflate codec reads the .7z. Both are pure Rust.
