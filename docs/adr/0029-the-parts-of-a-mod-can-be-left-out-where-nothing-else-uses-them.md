# The parts of a mod can be left out, where nothing else in the mod uses them

Some mods bring their changes as many database files that have nothing to do with each
other - Misc Tweaks for VP is eighteen of them - and players who want only some delete or
move away the files they do not want. The owner asked for the installer to offer that as
ticks under the mod, for any mod, "if it's a fully independent part", and without anything
made for one mod (2026-12-01).

## The decision

**A part** is one file the mod's `.modinfo` has the game run into its database when the mod
is switched on: an `UpdateDatabase` under `OnModActivated`, SQL or XML. That is read from
the `.modinfo`, so every mod has parts or does not by the same rule, and nothing in the
installer knows a mod by name. A mod of fewer than two has nothing to choose.

**Which parts can be left out** is worked out from the mod's files, not declared by anyone
and not guessed from names.

- A part *adds* names: every row it inserts, under the value of its `Type`, `Tag` or `Name`
  column; every table it creates and does not drop again; every column it adds. Changes and
  deletions add nothing. A table the file creates and drops itself is its scratch paper,
  and so are the rows in it.
- Another file of the mod *uses* a part when one of those names stands anywhere in it, as a
  whole word, in any case.
- A part goes out together with every part that uses it, and comes back together with every
  part it uses - the rule the game's Mods menu has for mods, and the list says what went
  with what.
- A part that something other than a part uses - the mod's Lua, its interface XML, SQL the
  game is not told to run - stays. So does a part that a staying part uses.
- A part whose additions cannot be read off its text stays: one that works its names out as
  it runs (`'UNIT_' || x`, rows copied from a query), that inserts from a query without
  naming its columns, that sets a trigger or alters a table other than by adding a column.

Every doubt is settled towards "stays". A part is offered only when leaving it out leaves
nothing in the mod pointing at something that is no longer there. On the owner's mods that
gives all eighteen files of Misc Tweaks, three of four of a mod with one text file its Lua
reads, and none of a mod of eight language files that its Lua reads.

**What this cannot see is meaning.** Two parts that only change numbers of the same unit are
independent by this rule, whatever their author balanced them for; so is a part whose
changes another part's arithmetic builds on. That is the mod author's to arrange - one
subject a file, as Misc Tweaks does - and not something a reading of the text can decide.
The list says so in a sentence, and that a saved game expects the parts it was made with.

**How a part is left out.** Its `UpdateDatabase` line is taken out of the `.modinfo` - the
whole line, with its line break, and no other byte. The file itself stays where it is, still
listed under `<Files>`, as many mods list files they do not run. The `.modinfo` as the mod
came is kept beside it as `<name>.modinfo.all-parts`, which the game does not read, since
it reads only what the `.modinfo` lists. The state is therefore in the mod's folder and
nowhere else: nothing to lose with Clear stored data, and a mod copied elsewhere takes its
choice along. Every part back in puts the kept file back and removes the copy, and the mod
is byte for byte what it was.

A comment around the line would have kept the state in one file, but whether the game's
reader of `.modinfo` files takes comments is not something the installer has seen proof of;
a line that is not there needs no proof.

A kept copy counts only while it is the present `.modinfo` with lines taken out. A mod the
player has since replaced or edited by hand is read as it is now.

**The rest follows the `.modinfo`.** The game runs what it lists; a Modpack is built from
it; the Launch registers the mod from it, and the changed file's time has the game scan it
again. A mod of the catalogue (ADR-0028) is compared with a new download as it came, so a
part left out is not an update, and an update leaves the same parts out of the new version
where they are still there to leave out.

**On the page.** "Parts: 18" beside the mod's name, or "Parts: 16 of 18", unfolds the ticks,
in the order the game runs them; a part that stays is greyed with the reason under the
pointer. Shown only for a mod with something to choose. Not under a running game, and not
while an install runs. The reading of the mod's files and the writing of its `.modinfo` are
done off the thread that draws.

## What was left out

- **A declaration by the mod's author** of what is optional. It would be exact, and would
  carry the author's own names for the parts - but nothing would work until authors wrote
  one. It can be added on top: where a mod declares, the declaration wins.
- **Running the mod against the game's database** with and without a part, to see what
  breaks. It needs the game's data and Vox Populi's in a known state, takes minutes, and
  still says nothing about meaning.
- **Nicer names** than the files'. `NationalWonderChanges` could be spaced out, but a rule
  that splits one author's file names well splits another's badly.
- **Lua and interface parts.** Only database files are parts.
