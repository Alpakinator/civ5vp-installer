# A DLC a mod blocks is left out of the pack, owned or not

Vox Populi's modinfo blocks the Explorer's Map Pack (`<Blocks><Dlc id="3F49DF54-…"/>`,
`DLC_SP_Maps`) because it brings versions of its own: `Mapscripts/EMP/` holds reworked Continents
Plus, Donut, Pangaea Plus and Sandstorm, and `EMP_Maps.xml` adds the five ready-made maps back
(upstream a6ccf2cd4). As mods, the game switches the DLC off before it loads them: its data
rows and its map scripts go, and Amazon, which VP does not bring, is no longer offered.

A pack activates no mod, so nothing switched the DLC off:

- the base the pack starts from, the game's data after a start without mods, holds the DLC's
  rows where the player owns it. VP's `EMP_Maps.xml` then failed on every row (skipped as
  duplicates), and the rows sat where the base had them;
- the pack's `Override` empties every data file of the game by name, so an owner's pack had
  an empty `Civ5Maps_DLC_SP_Maps.xml` and a non-owner's did not.

So two players who differed only in that DLC built packs with different codes (seen with two
players' shared packs, 2026-12-02), though VP had made their data the same.

## The decision

- **The DLC a selected mod blocks is left out of the merge, as the game leaves it out.** Its
  package is found in `Assets/DLC` by the GUID in its `.Civ5Pkg`; each `<Row>` its `<GameData>`
  files insert is deleted from the working copies before the first update, where every column
  the file gives matches. Its map scripts need nothing: the dump never carries `MapScripts`.
  The headless kit's database builder does the same for blocked DLC, checked against the game.
- **Its data files are emptied in `Override`, owned or not**, by the names in its package, or for
  a player without it by the names Firaxis shipped (`KNOWN_DATA_FILES`; only the Explorer's
  Map Pack). An owned DLC is still loaded beside a pack and would add its rows over the dump.
- **A Mods Deployment's data check leaves it out too**: the game does the same there.
- **A shared Vox Populi pack does not count the Explorer's Map Pack** among the DLC that make
  two games' codes differ.

Checked on real data: VP 5.5's merge on a base with the map pack, with it left out, dumps the
same bytes as on that base with the map pack's rows deleted by hand; before, it did not.

## Consequences

- **Amazon stays in game setup** in a pack, for a player who owns the map pack: a pack cannot
  switch a DLC off, and the game lists a registered DLC's map scripts.
- ~~The other two map packs are not blocked by anyone and still count.~~ Since ADR-0045 no map
  pack counts: their rows are left out of every pack, and their files stay loaded beside it.
- A blocked DLC whose data does more than insert rows is said in the log and left as it is.
