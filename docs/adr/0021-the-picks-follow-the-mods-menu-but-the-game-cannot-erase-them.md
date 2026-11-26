# The picks follow the game's Mods menu, but the game cannot erase them

The Launch Picks went one way (ADR-0019): Play wrote them into the game's mods database, and
the installer read the game's ticks only once, on a first start with no picks. A player who
ticked or unticked a mod in the game's own Mods menu had it silently undone at the next Play.
The owner wants both ways (2026-11-26), with one condition: whatever the game does by itself
must not reach the installer's list, which is the player's safe copy of their selection.

## What the game does by itself

- **A cleared cache** - by an install, or by hand - deletes the mods database. The game makes
  a new one at its next start, every mod in it unticked.
- **A mod whose files changed** - an update dropped into MODS - is scanned again, and every
  scan writes the mod unticked (ADR-0019).
- **It never ticks a mod.** Only the player does that.

So a tick in the game is always the player's, and an untick may not be.

## The decision

After every write the installer notes in its work directory (`ticks-written.txt`) when it
wrote, which of the player's own mods it ticked, and which database file it wrote to, by the
time the file system says the file was made. At start, and each time it sees the game close,
it takes the player's changes since that write:

- **A mod ticked in the game** that was not written ticked joins the picks.
- **A mod unticked in the game** that was written ticked leaves the picks only when both hold:
  the database is the same file the installer wrote, not one the game started afresh, and the
  mod's `.modinfo` is no newer than the write, so the game had no reason to scan it again.
- **Only the player's own mods.** The installer's own folders are ticked whatever the menu
  says, and a pick the write itself left unticked - one that cannot run beside Vox Populi - was
  never the player's untick.
- **Nothing with a Modpack deployed.** The Mods menu is not what is played then.
- **Without a record of a write** - a first start, or picks from a build before this one -
  only ticks are taken.

The window says so when it happens: "Your mods follow what you ticked in the game's Mods menu."

## Alternatives not taken

- **Take the game's ticks whole.** A cleared cache would untick everything, the exact loss the
  owner ruled out.
- **Ignore unticks altogether.** Safe, but a mod unticked in the game would come back ticked at
  every Play: one-way again, for half the changes.
- **Tell a fresh database by its rows** (row IDs, `ScannedFiles`). That depends on how the game
  writes its tables, which is unmeasured; a file's creation time does not.

## Consequences

- A file system that keeps no creation time makes every database look new, so unticks in the
  game are never taken there - the safe side. Linux's ext4, btrfs and tmpfs keep one, as does
  Windows' NTFS.
- A player who updates a mod and then unticks it in the game keeps it picked here until they
  untick it here or untick it in the game again after the next Play.
