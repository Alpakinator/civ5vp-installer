# A pack applies each mod after the mods it names

A pack applied the player's mods in folder-name order, after Vox Populi's own. A mod's
`<Dependencies>` only decided whether it could go in: a mod whose dependency was not ticked was
refused, but one whose dependency sorted after it by name ran first. Its changes to what that
dependency adds then found nothing to change and were lost, in silence. The game does not do
that (owner, 2026-12-09: "it's terrible that our launcher does not follow dependencies").

The game's order, measured (ADR-0034, and civ5-headless's `database-builder.md`): the mods start
in the order of their rows in `Civ5ModsDatabase.db` - by folder name after a cleared cache -
and a depth-first sort then moves each after the active mods it names under `<Dependencies>` or
`<References>`. Gedemon's MP Modpacks Maker, which writes its pack from what the game activated,
gets that order from the game.

## The decision

- **One rule, `modinfo::activation_order`, the game's:** the mods in their order, each placed
  after the ones it names - those first, in the order it names them, each after the ones it
  names in turn. `<References>` count as `<Dependencies>` do here; a name of a mod that is not
  active, or of itself, is passed over, and a loop is cut where the walk comes back to a mod it
  is placing.
- **It orders the database updates only, each `.modinfo` on its own**, as the game activates
  them: a folder of several mods is copied whole into the pack, and its mods are each placed by
  the rule. The starting order is the pack's own: Vox Populi's mods first, in their order (which
  the rule keeps: each names only those before it), then the player's by folder name - the
  game's order after a cleared cache, which every build makes. The values two mods both change
  name the mod whose value the game gets, from the merge in this order.
- **The files go by folder name, as the game takes them.** The game lists the activated mods
  with no order (`SELECT ModID, Version from Mods where Activated = 1`), so in the order of
  their rows in `Civ5ModsDatabase.db` - by folder name after a cleared cache - and the in-game
  Maker copies them in it ("Load order is not followed for non-database files, instead they are
  loaded in alphabetical folder order", its header says). So the pack stages them in that order:
  a UI entry file two mods carry is the later folder's, the addin hooks go mod by mod in it, map
  scripts too, and the notes on shared files name the later folder's copy.
- **A mod's addins in the game's order:** `modinfo::entry_points_in_game_order`, by `<Name>`,
  then `<Description>`, then file, byte by byte. The game reads them with no order either
  (`SELECT * FROM ModEntryPoints inner join Mods ... WHERE Mods.Activated = 1 AND
  ModEntryPoints.Type = ?`), and its SQLite 3.7.17, with no index to use, builds one on the
  join's columns and the rest in the table's order. The in-game Maker listed the Community
  Patch's ten addins and Vox Populi's seven that way (2026-12-09).
- **The data check of a Mods-menu install** merges the ticked mods in the activation order, as
  the game does - from folder-name order, where the game starts from its rows.

## Measured in the game (2026-12-09)

Three test mods, in a test copy of the owner's game with Release-5.5.1 (EUI, 43 Civs) and the
owner's five mods: "Zeta Base" adds two `Defines`, "Alpha Addon" needs it and sets one to 2,
"Beta Reader" names it under `<References>` and sets the other to 3; Alpha and Zeta both carry a
`MiniMapPanel.lua`, and the addins have names out of document order. The launcher before this
change built 1 and 1 - both changes lost, run before the rows they change existed; the launcher
after it, and the in-game Maker, built 2 and 3. The rest of the comparison with the Maker's pack
is in `docs/modpack-audit.md`.

## Consequences

- A pack with a mod that names another sorting after it is built differently from 1.2.0, so its
  code differs: players building it together need the same launcher.
- Which of two mods a mod names goes first, when neither names the other, has not been seen in
  the game: the order the mod names them is taken, as a depth-first walk takes it.
- After a cleared cache the game's rows follow folder names; a Mods-menu player who added mods
  one by one has other rows, and so another file order. A pack is built after a cleared cache,
  and Launch writes the ticked mods' rows in folder order too (ADR-0019, 2026-12-20).

## Vox Populi's folders in the same order (2026-12-21)

The pack still started from Vox Populi's folders first and the player's after them, sorted by
their bytes, where the game starts from every folder by name as Windows sorts them, in upper
case. The two differ for a player's folder that sorts before one of Vox Populi's - `!Mod`,
`(1b) Mod`, `(3) Mod` - and for names in mixed case (`alpha` before `Beta` in the game, after
it by bytes). In the game, Vox Populi's copy of a file such a mod shares wins, and its database
updates run before Vox Populi's unless it names Vox Populi; in the pack the mod's won and ran
after.

The owner's decision: the same order as the game everywhere, for one predictable behaviour that
players who know the game expect. The pack, its notes and the Mods-menu data check now start
from all the folders, Vox Populi's among them, by Windows' order, and move each mod after the
mods it names; the order the player ticked them in no longer counts. The notes of the Mods menu
name the winning copy too, as the pack's do, since Launch writes the rows in that order. A pack
with such a mod is built differently from 2.1.7.

