# What the player's mods change together is said, in a pack and through the Mods menu

A player asked whether the installer could tell when two mods conflict. It could, partly:
a Modpack noted files of the same name and ran the game's database check. Same-named database
updates were flagged though both run; two mods changing the same value - the conflict players
meet, since nothing reports it - went unsaid; and through the Mods menu none of it ran.

## The decision

- **Values two mods both change.** The merge watches the gameplay database while the player's
  mods' updates run (temporary triggers, never in the dump) and returns every value one of
  them changed and a later one changed again. The Core says it once for each two mods, with
  how many and a few of them. The installed mods are not watched: a mod for Vox Populi exists
  to change its values. Rows added or removed are not followed; two mods adding one row is the
  game's own error, which the database check already reports.
- **Whose value is used is said only where it is known.** In a pack the installer sets the
  order (the installed mods, then the player's by folder name, each after the mods it names:
  ADR-0042). Through the Mods menu the game
  does, by an order it does not show, so there the line says only that one is used.
- **Same-named files leave out database updates.** A `.sql`, or an `.xml` of `<GameData>`, is
  run for each mod whatever it is called. What remains - Lua and UI XML - the game's VFS finds
  by name, and one copy is used.
- **Through the Mods menu too.** The ticked mods get the same-file note under them, and an
  install with any ticked checks its data with them merged after what it puts in, as the game
  loads them. That makes such an install a few seconds longer; one without the player's mods
  ticked, from a published Version, is still not checked. The ticks reach the Core as
  `extra_mods`, which a Mods install only reads: never written, never remembered, never a
  reason to call an install out of date.
- **Never a refusal.** A mod may mean to change what another did. The notes are gold, not red,
  beside the result.

## Consequences

- What a Mods-menu install checked is the ticks at Install. Ticks changed afterwards - on the
  page or in the game's Mods menu - are not checked until the next install.

## The Mods menu's order, measured (2026-12-06)

The order the game activates ticked mods in is known now: **the `Mods` table's RowID order in
`cache/Civ5ModsDatabase.db`**, then each mod moved after what its `<Dependencies>` and
`<References>` name (civ5-headless's `database-builder.md`). Three probe mods, each adding one
row to a table on activation - folder order A, C, B, name order A, B, C, ID order B, C, A -
were ticked and activated as the Mods menu's Next does (`Modding.ActivateEnabledMods`) on two
test copies of the game:

- all three new at once: registered as rows A, C, B (the game's scan of MODS, by folder name),
  run A, C, B - neither name nor ID order;
- B registered by a start before A and C were put in: rows B, A, C, run B, A, C - row order,
  not folder order.

A new mod gets the next row when a start first finds it, and keeps it; a cleared cache loses
the table, and the next start numbers every mod again by folder name. So the same mods can load
in a different order on two machines - one with a history of adding them one by one, one with a
fresh cache - and differ in whose value is used. Only in single player: the game offers no
multiplayer through its Mods menu (`Assets/UI/FrontEnd/Modding/ModsMenu.lua` ends by hiding
its Multiplayer button, and no DLC or mod here shows it again), so a multiplayer game with mods
is a modpack, whose order the installer sets. Not acted on yet: the installer writes these rows for Play's ticks (`crates/modpack/src/ticks.rs`), so it
could read the order to name the winner here too, or set it.
