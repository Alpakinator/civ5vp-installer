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
wrote, which of the player's own mods and which of its own it ticked, and which database file
it wrote to, by the time the file system says the file was made. At start - so a game played
from Steam with the installer closed is followed too - and each time it sees the game close, it
takes the player's changes since that write:

- **A mod ticked in the game** that was not written ticked joins the picks.
- **A mod unticked in the game** that was written ticked leaves the picks only when both hold:
  the database is the same file the installer wrote, not one the game started afresh, and the
  mod's `.modinfo` is no newer than the write, so the game had no reason to scan it again.
- **A database with nothing of the write left ticked is one the game started over**, whatever
  the file's times say (owner, 2026-11-30: a wiped cache must never untick the list): not one
  pick ticked, and not one of the installer's own mods, which a player unticking their mods in
  the Mods menu leaves ticked. No untick is taken from it. The creation time alone can be
  wrong: Windows gives a file made within seconds of one deleted under the same name the old
  one's creation time, and nothing measured says the game never empties a database in place.
  The rule holds only where the write ticked one of the installer's own mods, so a player's
  only mod unticked, with nothing of the installer's in the Mods menu, is still theirs.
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
- A player who unticks everything in the Mods menu, Vox Populi included, keeps their picks
  here: that is what a wiped cache looks like, and the list is the safe copy.
- After a wiped cache the game's Mods menu shows nothing ticked while the list here still has
  the picks; the next Play ticks them in the game again. Until then an untick made in that new
  database is not taken, a tick is.

## Amended 2026-12-21: with a Modpack, the ticks outside it are the player's

With a Modpack deployed, Play ticked nothing and, writing that, unticked every mod: the writer
first sets `Enabled = 0` on every row (`crates/modpack/src/ticks.rs`), and the Core handed it no
ticks. Players on the forum advise keeping some mods outside a pack - Really Advanced Setup was
the example - ticked in the Mods menu beside it, and entering the game through Mods; every Play
undid that, and a player reported that the launcher "keeps overwriting" his change. Without the
launcher the game keeps a tick until the player takes it off.

- **Play unticks only what the pack holds**, every version of it, by ID: the mods baked into it,
  read from `VP_MODPACK/Mods`, and the installer's own mods (the Claimed Folders' mod IDs),
  which count as held even where the pack lacks them - beside a pack they are what a Modpack
  Deployment left of an earlier Mods Deployment, and the pack is how the installer's mods reach
  the game, or with Own Mods Only how they do not. Ticked as well, what the pack holds loads
  twice. Nothing else is unticked, a mod that needs one of them included: that is the
  player's tick, and what the game does with it is what it does without the launcher.
- **What to untick comes from the pack, not from a read of the database.** The database is
  opened once, to be written, and unticked in one transaction, as through the Mods menu. A game
  that crashed while writing it leaves a journal that only a connection able to write rolls
  back: a read-only read first failed on it and kept the game from starting (review, the same
  day, with the journal of a writer stopped half-way). The write says which of those mods it
  found ticked.
- **Every other row keeps the `Enabled` the game has**, and is not written whole where the game
  would scan it again (ADR-0019): what the game then does to it, it would do without the
  launcher too. Its row is only put in folder order with the rest (ADR-0019, amended the same
  day). No database, no write: the game makes its own.
- **Still nothing is taken from the Mods menu into the picks** while a Modpack is deployed. The
  picks are what the next pack holds; a mod ticked beside the pack is one the player loads
  outside it, and taken in it would go into the next pack unasked. Nor is it lost: Play leaves it
  ticked and records, as before, that it ticked nothing, so should the Mods menu become what is
  played with the same database - the pack taken out by hand - the tick is the player's there and
  joins the picks: a mod ticked in the game that was not written ticked. For the same reason a
  player with no picks yet starts, with a Modpack deployed, from the player's mods it holds, not
  from the Mods menu's ticks.
- **Through the Mods menu nothing changes**: Play ticks exactly the picks and the installer's
  own mods, and unticks the rest.
- **The page names them**, in modpack mode, under "In the game, press 'Single Player', not
  'Mods'": they are ticked outside the modpack and load only through 'Mods', then 'Next', and
  Play has unticked there what the pack holds, so nothing loads twice. The main button's caption
  while the game starts says 'Mods', then 'Next', with them ticked. The warning of what the pack
  holds ticked beside it names every such mod - Vox Populi, the Community Patch, and the
  player's mods baked into it - since a game started from Steam through 'Mods' loads each twice.
- **A Modpack Deployment ticks them again.** Every Deployment clears the cache, and these ticks
  with it; a pack is rebuilt at every update of Vox Populi. The Deployment reads them before it
  writes the game, and after the cache is cleared writes again, ticked, those the new pack does
  not hold, each mod whole as a Launch through the Mods menu writes it (ADR-0019). Nothing is
  kept past that one run, so the picks stay what the pack holds. A failure there does not fail
  the Deployment; it is said, with the step in the game.
- **"Clear the game cache" names them** with a modpack in the game: its tooltip says these
  ticks go, and the note after it names the mods, with the step to tick them again in the game.
  Play does not write them, as they are the player's.

Not covered:

- A Mods Deployment, or an Uninstall, after a pack does not carry them: through the Mods menu
  Play ticks exactly the picks, so a mod is played there by ticking it on the page.
- A mod outside the pack that names one inside it under `<Blocks>` is left ticked: the Mods menu
  allows it, as what the pack holds is not ticked there, and the game would run it beside the
  pack without the launcher too.
