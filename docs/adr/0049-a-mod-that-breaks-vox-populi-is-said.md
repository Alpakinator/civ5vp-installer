# A mod that breaks Vox Populi is said before the game starts

A player's maps started with nobody on them and ended at once (2026-12-25, issue 4). The cause
was a ticked mod, Mapscript Compendium: it brings its own `MapGenerator.lua`, the game finds that
file by its name and uses the mod's in the place of Vox Populi's, and its `Shuffle` shuffles in
place and returns nothing. Vox Populi's own did too until 5.3.2; since 5.3.3 the
`GetShuffledCopyOfTable` of `MapmakerUtilities.lua` returns what `Shuffle` returns. Nothing in the
game says so, and the player looked for the fault in the maps, the launcher and Vox Populi.

The owner would not take it to Vox Populi (2026-12-29): the launcher is to find such mods itself.

## The decision

- **The Lua files are read, and two things are looked for** in a ticked mod's copy of a Vox
  Populi file: a function Vox Populi's copy has, that the mod's lacks and another of Vox Populi's
  files calls; and a function that returns a value in Vox Populi and nothing in the copy, whose
  result another of its files uses. Both only where some file includes the two together. No
  list of bad mods: the next one is found as well, and so is one an update of Vox Populi breaks.
- **When in doubt, nothing.** Many mods replace files on purpose, and a warning about one that
  works teaches players to pass over them all. A function another file still defines, one the
  caller tests for first, a local of the same name: nothing is said.
- **Said under the main button, in red, with the mod, the file, the function and a button that
  unticks it** - from the moment the launcher opens, through the Mods menu as in a pack. It is
  no refusal: Play stays, and the mod stays tickable (as ADR-0034).
- **Against the Version chosen**, as downloaded; with no download kept, against what is in MODS.
  Vox Populi's files are read only while a mod has a file of one of their names.

## Consequences

- What is not seen: a mod that breaks in another way - other arguments, another meaning of the
  same function, a UI file that no longer sends an event, a map script that calls what Vox
  Populi removed. No warning is no promise.
- The game's own files are not read, so a function that only the game defines is not known.
- A game started from Steam without opening the launcher is not warned.
