# Mod Groups tick several mods at once

A player, Jarcast, asked for groups of mods: "instead of enabling mods one by one, you enable the
mod groups you want" (2026-12-11, through the owner, who wants it built). His own pseudo-DLC,
Custom Mod Screen, replaces the game's Mods menu and adds a drop-down of groups written by hand
in a Lua file (`ModBrowser_SortFilters.lua`): a list of mod IDs, or words a mod's name contains
("JFD's"). Choosing one filters the list; the mods are still ticked one by one.

## The decision

A **Mod Group** is a name and a list of the player's own mods, by ID, with each mod's name as it
was when the group was saved. It is made in the launcher - tick mods, type a name, "Save the
ticked mods as a group" - not in a file, and kept in the settings file, a `mod-group` line each.

- **A group is a tick above the list.** Ticking it ticks each of its mods by the rules a tick of
  that mod follows - the Mods menu's, or a Modpack's - with what each needs. A mod that cannot be
  ticked (it cannot run beside one ticked) is named under the group, with why, and the rest are
  ticked.
- **A group holds no state of its own.** It shows ticked exactly when every one of its mods in the
  MODS folder is, whatever ticked them. The Launch Picks stay the one truth that Play, the game's
  Mods menu (ADR-0021) and a pack follow.
- **Unticking a group** unticks its mods, and what needs them, except the mods of another group
  that is ticked and what those need: one group off leaves the others whole.
- **Combined freely**, and single mods tick beside them as before.
- **A mod of the group not in the MODS folder** stays in it, named under the group, and counts
  again when it is back - downloaded again, say.
- **Replace with the ticked mods** makes a group the mods ticked now; saving under a name that is
  taken does the same. **Delete group** asks first; the mods stay ticked or unticked as they are.
- **Clear stored data** writes the settings back at once, the groups with them: it clears
  downloads, build tools and caches, as it says, and the settings came back only at the next
  change, which may never have come.

## Not taken

- **A drop-down that filters the list**, as Custom Mod Screen has: the list is short beside the
  game's, and it would not tick anything.
- **Groups by words in a mod's name**: they take in a new mod nobody chose. A group is what the
  player ticked.
- **Reading Custom Mod Screen's file**: groups there are Lua edited by hand, not data, and few
  players have one.
