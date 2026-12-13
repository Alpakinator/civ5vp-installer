# Map packs make no difference to a pack

A group building a shared pack (2026-12-13) had one player whose Civilization V was bought DLC
by DLC, without the Explorer's Map Pack's two successors (`DLC_SP_Maps_2`, `DLC_SP_Maps_3`).
Their launcher said the codes could never match. They could not: the pack's `Override` empties
every data file of the game by name, so an owner's map pack rows lived only in the pack's
database dump, and the dump differs between a game with them and a game without.

A map pack's one data file (`Civ5Maps_DLC_SP_Maps_2.xml`, `…_3.xml`) only inserts rows into
`Maps` and `Map_Folders`: the ready-made maps and their folder in the game setup's lists.
Nothing a running game computes reads those tables, and no mod here touches the rows (Vox
Populi's repository has none of their 19 types). The rest of a map pack is map scripts and
`.Civ5Map` files, which the dump never carries.

## The decision

- **A map pack's rows are left out of the pack's database**, owned or not, the same way a
  blocked DLC's are (ADR-0039): its `<GameData>` files go to the merge as withdrawn.
- **Its data files are not emptied in `Override`; its text files are.** The game loads a
  pack's database as a core file (`CIV5Units.xml`) and every DLC package after the core, so an
  owner's game adds the map pack's rows, which the pack no longer has, and still offers its
  maps. Its text (the maps' names) is in the pack's text already, from the owner's game, so a
  text file loaded again would only add every key twice. Checked in a game (2026-12-13): with
  the 78 rows of both map packs taken out of the pack, all 17 maps, their 59 sizes and both
  folders are offered once each, named, and the database log has no errors. A map pack a mod
  blocks (the Explorer's Map Pack, under Vox Populi) is still emptied by name, as ADR-0039
  says.
- **A shared pack does not count map packs among the DLC that differ.** It says them apart,
  in a quiet line: the code does not depend on them, but a map only some players have is not
  one to play together.

## Consequences

- Two players differing only in map packs build the same pack and see the same code.
- A map pack's maps stay in game setup for its owner, Vox Populi pack or not; the Explorer's
  Map Pack's under Vox Populi stay as ADR-0039 left them (its Amazon still listed).
- Supersedes ADR-0039's consequence that the other two map packs still count.
