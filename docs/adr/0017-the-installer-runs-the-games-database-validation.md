# The installer runs the game's database validation

Preparing 5.5 from upstream `master` (`d88c1c80f`), upstream's developer got this from the
game:

```text
Invalid Reference on Buildings.Description - "TXT_KEY_BUILDING_MASTER_SHIPWRIGHT" does not exist in Language_en_US
Failed Validation.
```

The text file tagged the row `TXT_KEY_BUILDING_MASTER_SHIPWRIGHTE`. The typo came in on
2026-10-09 (`fbda72475`) and sat on master for six weeks until `e325e3b5f` fixed it. Nothing
the installer did would have noticed: a Mods Deployment builds no database, and the Modpack
merge runs with foreign keys off, as the game does.

## What the game checks

With `ValidateGameDatabase = 1` in `config.ini` (0 by default), the Community Patch DLL's
`CvDllDatabaseUtility::ValidateGameDatabase` runs three checks after the mods load. It's
upstream's own source:

- **Foreign keys**, through `Database::Connection::ValidateFKConstraints` in the game's
  `CvGameDatabaseWin32Final Release.dll`. Its queries are among that DLL's strings:
  - `select name from sqlite_master where type = 'table'`;
  - `pragma foreign_key_list(%s);` for each table;
  - `select "%s" from %s where %s not null and %s not in (select "%s" from %s);` for each key.

  Every row it returns is logged as `Invalid Reference on %s.%s - "%s" does not exist in %s`.
  Only NULL is exempt; an empty string counts as a value. The localization database is
  attached, so a `REFERENCES Language_en_US` clause is checked against the merged text.
- **Tag format**: in every table `Languages` names, a tag must be at most 128 bytes, start with
  `TXT_KEY_`, and hold only `A-Z`, `0-9` and `_`.
- **Unit 2D scripts**: every row of `Units` needs a `UnitGameplay2DScripts` row.

The game ignores the verdict (`//TODO: Figure out how to handle cases where Validation has
failed.`). The data loads, and a broken text reference shows on screen as its raw key.

Vanilla fails too. The base the installer snapshots has nine broken
`ArtDefine_Landmarks.LayoutHandler` references and a `UNIT_BARBARIAN_HORSEMAN` without a 2D
script. Vox Populi happens to clear all ten.

## The decision

The Modpack assembler runs the same three checks, as the same queries, twice: on its working
copies before the first update, and after the last. It reports the difference, counted per
line: what the mods brought, in the game's words. Two additions make each line stand alone:
a tag line names its table, which the game says on a line of its own, and a missing 2D script
names the table it is missing from.

- **Where it is said**: under the result line, in a notice in the game's negative red, before
  anything else on the page. It lists up to 12 findings and says how many more there are; the
  log keeps every one. An activity line alone was not enough, because a finding read
  there is easily missed among the lines that follow. Never a refusal, because the game loads
  the data anyway and a player's own picks are theirs to judge.
- **A Modpack Deployment** checks its pack.
- **A Mods Deployment from a Local Repo** runs the same merge only for the check. It merges
  what the Deployment puts in MODS: completed modinfos, selections and exclusions, with the
  Text Folder's files first. Then it throws the merge away. Its lines come under their own
  stage, "Checking the game data". When there is no base to merge onto, it says so and the
  Deployment goes on.
- **An Upstream Cache Version** is not checked when it is installed as mods. It is published,
  and nothing a player could do would come of it.

The merge ran 18 s on Vox Populi either way: the check adds well under a second to a
Modpack. In a Local Repo's Mods Deployment the whole merge is new, which is the price of
learning before the game does.

## Evidence

- Upstream `d88c1c80f`, merged onto the installer's real base: exactly the developer's line,
  and nothing else. `e325e3b5f`: nothing. (`crates/modpack/tests/real_merge.rs` prints it.)
- The fast suite holds each rule on miniature game schemas (`crates/modpack/tests/assembler.rs`,
  "Database Validation"), and the Core's use of it in `crates/core/tests/data_check.rs` and
  `modpack.rs`.
- Not yet held against the game itself: that needs a launch with `ValidateGameDatabase = 1`.
  The headless harness answers `ShouldValidateGameDatabase` with false today.

## Consequences

- The assembler's progress lines carry the stage the Core gives the job. Before this they
  reported under "Preparing the DLL", which a Modpack build on a Release never does.
- Prepare Release (ticket 22) can refuse on what this finds, where an install only warns.

## Amendment (2026-12-09): whose rows they are

A player's modpack showed ten `Invalid Reference on Resource_YieldChanges.ResourceType` lines
and a `Missing Entry for UNIT_SUPERSETTLER`. The lines name tables and values, not mods: it took
reading three mods' SQL to see that "VP Fun Rebalance" gives yields to six city-state luxuries
that only "Unique City States" adds, while the player had the build of "Even More Resources" that
leaves adding them to Unique City States, and no Unique City States.

- **The merge says whose each broken row is.** While a player's mod is merged, temporary
  triggers write down every row it adds, besides the values it changes (ADR-0034's watch, now on
  whenever the merge has a player's mod in it). A removed row is written down as nobody's, so a
  row added in its place later is not taken for its; a row the DLL's renumbering moves takes what
  was written of it along. Each line of the check comes back with the player's mods that wrote
  the rows it is about (`MergeReport::written_by`): whoever last added the row or set the value
  it points with. The installed mods' rows are nobody's.
- **The page says it in sentences, above the game's lines**: "VP Fun Rebalance (v 1) writes rows
  of Resource_YieldChanges for RESOURCE_BEER, ... and nothing in the pack adds them to
  Resources." A value nothing selected adds is looked for in the MODS folder's other mods, in the
  rows their database files add (comments left out, as the game leaves them out), and the mod that
  adds it is named: "... are added to Resources by (overhaul) Unique City States for VP, which is
  in the MODS folder but not in the pack." The game's lines stay as they were, below.
- **Two folders with one mod's ID and version**, the two builds of Even More Resources both being
  version 15: the game's mods database keys every row of a mod by ID and version, so it cannot
  tell them apart, and the page lists one mod per ID. The one listed says, under it, which other
  folder holds a different mod by the same ID and version, which one the page and a modpack use,
  and to remove the one not wanted. Two copies with the same `.modinfo` are the same mod and say
  nothing.

