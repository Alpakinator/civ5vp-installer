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
- **Each `.modinfo` on its own, as the game sees it:** a folder of several mods is copied whole
  into the pack, and its mods are each placed by the rule. That order is the staged one, so
  everything that goes by it follows: the database updates, the UI files of the same name, map
  scripts, sounds.
- **The starting order is the pack's own:** Vox Populi's mods first, in their order (which the
  rule keeps: each names only those before it), then the player's by folder name - the game's
  order after a cleared cache, which every build makes.
- **What the page says follows it:** the settled selection is in this order, so a note that two
  mods share a file names the copy that really wins, and the values two mods both change name
  the mod whose value the game gets.
- **The data check of a Mods-menu install** merges the ticked mods in the same order, as the
  game activates them - from folder-name order, where the game starts from its rows.

## Consequences

- A pack with a mod that names another sorting after it is built differently from 1.2.0, so its
  code differs: players building it together need the same launcher.
- Which of two mods a mod names goes first, when neither names the other, has not been seen in
  the game: the order the mod names them is taken, as a depth-first walk takes it.
