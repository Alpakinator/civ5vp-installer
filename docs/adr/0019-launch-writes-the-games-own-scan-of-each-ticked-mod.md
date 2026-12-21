# Launch writes the game's own scan of each ticked mod

Ticket 25 makes the installer a launcher: the player ticks mods in its Play panel, presses
Launch, and the game starts with them ticked in its Mods menu. (Since ADR-0020 the panel is the
page's card: the player's own mods are ticked there and the one button reads Play.) The ticks live in one place,
`Mods.Enabled` in the game's `cache/Civ5ModsDatabase.db`, which the installer did not write
until now. Every Deployment clears that folder, and with it the ticks.

## What the game does (ticket 19)

Measured on the test copy of the game under Proton:

- The game keeps a tick only on a mod it does not scan again. It scans a mod again exactly when
  the mod's `.modinfo` has no `ScannedFiles` row with the same path and file time, and every
  scan writes the mod's row unticked.
- So a row planted with only the tick (ID, version, `Enabled = 1`) is scanned and unticked.
  Keeping the mods database across a Deployment does not help either, because a Deployment
  rewrites the `.modinfo` files.
- With a matching `ScannedFiles` row the game trusts the mod's rows without reading the
  `.modinfo` at all. That is what makes a tick written by anyone else stick, and also the risk:
  a wrong row would be trusted the same way.

## The decision

Launch writes, for each ticked mod:

- **only the tick**, when the game's scan of it is current - a row for its ID and version, and
  a `ScannedFiles` row naming its `.modinfo` at its current time;
- **otherwise the whole registration**, as the game's scan writes it: `Mods`, `ModProperties`,
  `ModFiles` (the `.modinfo` itself included), `ModActions`, `ModEntryPoints`, the three
  relationship tables, and `ScannedFiles`, the time as Windows reports it (100-ns ticks since
  1601, the low half stored signed).

Every other mod is unticked. Mods that are not ticked are never registered: the game's own scan
writes those.

Paths are spelled as the game spells them: the native path on Windows, `C:\…` from the
prefix's `drive_c` under Proton. Where the database already holds the game's spelling of the
MODS folder, that wins, because the game compares paths exactly and Windows paths can differ
in case.

A Mods Deployment adds the mods it installed to the Launch Picks and writes the ticks at once,
so a game started from Steam rather than from the installer shows them ticked too. That is what
ticket 20 asked for.

## The evidence that the rows are the game's

`crates/modpack/tests/real_mods_registration.rs` reads the test copy's MODS folder the way
Launch does, writes every mod, and compares the result with
`tests/fixtures/mods-database/Civ5ModsDatabase.db`. That fixture is the game's own scan of the
same folder, made from no database. All 15 mods match row for row in all nine tables, the file
times included: 15 `Mods`, 211 `ModProperties`, 2,432 `ModFiles`, 471 `ModActions`, 52
`ModEntryPoints`, 56 `ModRelationships`, 11 `DlcRelationships`, 1 `GameVersionRelationships`
and 15 `ScannedFiles` rows.

The game keeps what was written (ticket 19's runs G1-G3, on the test copy):

- **After a cleared cache**, the four Vox Populi mods written whole show ticked, activate on
  Next, and the Community Patch loads. The game changed nothing written but `Activated`. The
  first try failed: without `ModSystemSettings ('Version', '14')` the game takes the file for a
  new database and unticks every mod, so the writer adds that row whenever it is missing.
- **After a Deployment**, with the `.modinfo` files rewritten and one mod's file changed, the
  changed mods are written whole and the rest only ticked. All four hold, and nothing is
  scanned again.
- **Unticking** leaves exactly the remaining picks active.
- A bare `Mods` row is unticked again even beside that settings row: the whole registration
  is required.

## The order of the rows (2026-12-20)

The comparison above held the rows, not their order, and the order matters. The game reads the
activated mods' files in the order of their `Mods` rows, and of two files of one name it uses
the later mod's. Its own scan writes the rows in the order Windows lists the MODS folders, so
`(2) Vox Populi` comes after `(1) Community Patch` and its `CultureOverview`, `WorldView` and
`AssignStartingPlots` are the ones used; `(3a)` comes after both; a player's mod named after
them replaces their files, as More Wonders replaces Vox Populi's natural wonder placement.

Launch wrote the registrations in the order of the mods' IDs, which puts the Community Patch
(`d1b6…`) after Vox Populi (`8411…`) and `(3a)` (`2492…`). A player on 2.1.7 reported what
followed: no Optimize buttons in the Culture Overview, a squad moving one unit at a time,
Communitas crashing, and no city-states with More Wonders. Measured on the test copy with a
marker in each copy, and the same rows renumbered in each order:

- In the scan's order, Vox Populi's `CultureOverview` and `WorldView` loaded; with More Wonders
  a small Continents map had its 12 city-states; Communitu_79a made its map.
- In the order of the IDs, the Community Patch's loaded; More Wonders' map hook failed
  (`ImpactLayers` nil, from the Community Patch's `AssignStartingPlots`) and no city-state was
  placed; Communitu_79a failed in `StartPlotSystem` (`RegionDivision` nil).
- With the writer below, the rows came out in the scan's order and the game was as in the first.

So after writing, Launch gives the ticked mods' rows their `RowID`s in the order the scan
gives: the folders by name, compared in upper case as NTFS compares them (the order the modpack
takes too, `leave_out_replaced_copies`). It takes the numbers the ticked rows already have and
deals them out in that order: a mod written whole again lands at the end of the table, as in
the game's own scan, and would otherwise go after the mods listed after it. The other tables
name a mod by ID and version, so nothing else changes; rows not ticked keep their numbers.

## Alternatives not taken

- **Start the game with `-Automation` and tick in Lua** (`Modding.EnableMod`), the way the
  autotest harness does. That needs `EnableLuaDebugLibrary = 1` in the player's `config.ini`
  and a script in the game folder, both outside what the installer owns. Starting through Steam
  with arguments also shows a warning dialog.
- **Ask the player to tick once after each Deployment.** That is today's behaviour, and the
  reason for ticket 20.

## Consequences

- Writing `Civ5ModsDatabase.db` is a second write outside the Claimed Folders, beside clearing
  `cache` (`CODING_STANDARDS.md` rule 6, `CONTEXT.md`).
- It is never written while the game runs: the running game holds the file and writes it back.
  The shell looks for the game's process first, and greys Play out while it runs.
- The mods database is then newer than the gameplay database, which ADR-0011 rule 3 reads as a
  modded cache. That is true until the game next starts and rewrites the gameplay database,
  which it does before anyone can take a Modpack snapshot from it.
- A wrong spelling of a path is the safe failure: the game scans that mod again, which unticks
  it, as if Launch had not run. Windows' spelling is unverified, because there is no Windows
  machine; the game's own spelling, once in the database, is used from then on.

## Amended 2026-12-21: the MODS folders are made in the order of their names

The order above is the one Windows gives on NTFS, by name. On FAT32 and exFAT it lists the
entries of a folder in the order they were made (the notes of 2.1.5: there the copies in the
Community Patch of the 25 files it shares with Vox Populi could be the ones used), and the scan
the game runs after a cleared cache - a start from Steam rather than from Play - registers the
mods in that order. Play puts the ticked rows in name order whatever the drive; a start from
Steam after a cleared cache goes by the drive.

A Mods Deployment copied the Claimed Folders side by side, each copy making its own folder,
so the folders it added to MODS were made in whichever order the threads got there. On tmpfs,
which also lists folders by when they were made, a first install of Vox Populi with EUI and 43
civs from the test fixture made its five MODS folders in name order in none of 20 runs.

Now the MODS folders a Deployment adds are made one after another in the order of their names,
compared in upper case as above, before the copies into them run side by side; the copies are
still parallel. They are made before anything is removed from MODS - the Claimed Folders this
install drops, such as `(3a) VP - EUI Compatibility Files` on a switch to No-EUI, and the old
names of the ones it keeps - so that no room left by a deleted entry is there yet for them to
take. A folder already in MODS keeps its place: only a new entry can be put in order. Where
Windows puts a new entry on such a drive when a deleted one left room before the end is
unmeasured, so this is the order the folders are made in, not a promise of where Windows lists
them; an entry deleted by an earlier install, or by the player, can still have left such room.

## Amended 2026-12-21: the order is kept outside Play too

Play has written the ticked rows in the order above since 2.1.8. A database last written by
2.1.7 or older keeps them in the order of the mod IDs until the next Play - the Community Patch
after Vox Populi: no Optimize buttons, a squad moving one unit at a time, Communitas failing -
so a player who updates the launcher and then starts the game from Steam keeps all of it.

So when the launcher reads the ticks of the game, at its start and each time it sees the game
close (ADR-0021), and the game is not running - looked for again just before - it puts the
ticked rows in that order if they are not in it, and changes nothing else: no tick, no untick,
no row of another table, no number of a row not ticked. A database already in that order is not
opened for writing. Nothing with a Modpack deployed, as in ADR-0021: the Mods menu is not what
is played then.

The order is read from the database alone. The `.modinfo` of each ticked mod is the file of the
mod that `ScannedFiles` names, the link the trigger `OnDeleteScannedFile` of the game takes, and
its path below MODS gives the place Play gives the mod. A ticked row without one keeps its
number, and so does one outside MODS: the scenarios that come with the game, which the database
the game built (`fixtures/mods-database`) lists after the mods in MODS.

Unlike a Play, which the game start follows at once, this write can come just before a Modpack
snapshot: a player refused one is told to start the game without mods, wait for the main menu
and quit, and the order is written as that game closes. Left newer than the gameplay database,
the mods database would read as a modded cache by ADR-0011 rule 3, and the player would be
refused once more. The write changes no tick and no `Activated`, only the numbers of rows, so
the time the file was last written is put back after it, and rule 3 stays true of it. Where
that time cannot be put back, the rows stay in order and the next snapshot waits for one more
start of the game, as after a Play.

A write that fails is said under Play, in red, until a later write puts the rows in order:
Play puts them in order again before it starts the game, which a start from Steam does not.

## Amended 2026-12-21: with a Modpack, only what it holds is unticked

"Every other mod is unticked" holds through the Mods menu only. With a Modpack deployed, Play
ticks nothing and writes no registration: it unticks every version of what the pack holds, and
leaves every other row's `Enabled` as the game has it - the player's ticks for mods outside the
pack, which load through 'Mods' (ADR-0021, amended the same day). A separate call of the modpack
assembler does it, `untick_mods`, so the write above is unchanged. Like the write, it is the one
access to the file, opened to be written, in one transaction: a read-only connection cannot roll
back the journal a game that crashed mid-write leaves, and fails on it.

The ticks left are given their `RowID`s in folder order, as the ticks Play writes are, though
Play did not tick them. That is the order the game's own scan writes, and a cleared cache -
every Deployment clears it - gives it again; a row leaves it when the game scans a mod added or
changed since the cache was made, and appends it, which then loads after the mods listed after
it.
That is when the game scanned it, not anything the player chose, and folder order is the order
the pack and the Mods menu's notes on shared files assume (2.1.8). Only the numbers of rows
still ticked move, among themselves; a row not in the MODS folder keeps its number.
