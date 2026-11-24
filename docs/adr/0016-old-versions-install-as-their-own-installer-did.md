# Old Versions install as their own installer did

The installer offers every `Release-*` tag, back to `Release-1.0` (September 2021). It assumed the
layout upstream has used since 4.9: every Claimed Folder at the repository root under its
deployed name. Installing 1.0 failed with "missing the (1) Community Patch folder". Vox Populi
from any Release before 4.9 failed the same way, on `VPUI` or `(4a) Squads for VP`.

Upstream has packaged its Releases three ways. Each era committed its InnoSetup script beside the
mods (`CPPSetupData.iss`, later `VPSetupData.iss`), so what each Release's own installer deployed
is on record:

- **4.9 on (current):** every folder at the root.
- **2.0 to 4.8.1 (installer files):** the mod folders at the root as now, and `UI_bc1`, `VPUI`
  and `VPUI Text` under `Vox Populi Installer Files/`. What came with Vox Populi changed from
  Release to Release:
  - VPUI from 2.5, the tips from 3.2, Squads from 4.7;
  - the Promotion Icons until 3.7.3, and the Promotion Tree until 4.6.2, as mods of their own.

  Each Release's script deployed exactly the mod folders the Release had. The one exception is
  `(4c) Leugi's Israel` in 2.0 to 2.2, which was in the repository and in no install. That was
  checked for all 108 Releases of the era.
- **1.x (ModBuddy projects):** the mods are ModBuddy projects in folders named after the
  project: `Community Patch`, `Community Balance Patch` (`… Overhaul` from 1.2). Vox Populi was
  the Community Balance Overhaul and came as eight mods: `(1)`, `(2)`, `(3)` City-State
  Diplomacy, `(4)` Civ IV Diplomatic Features, `(5)` More Luxuries, the Promotion Icons and Tree,
  and one interface mod, `(6a)` with EUI or `(6b)` without. The interface mod carries all the
  Lua, so `(1)` and `(2)` deploy without their `LUA` either way. Up to 1.1.4, `(1)`, `(2)`,
  `(6a)` and `(6b)` have no `.modinfo` committed at all: the release build ran ModBuddy, from
  the developer's Documents folder.

## Decision

The **Source Layout** is settled by looking at the source, since an Arbitrary Ref or a Local Repo
has no version number:

- `(1) Community Patch` at the root, with `UI_bc1` under `Vox Populi Installer Files/` and none
  at the root, means installer files;
- `(1) Community Patch` otherwise means current;
- a `Community Patch` folder without it means ModBuddy projects.

The rows of the deployment matrix (Flavor × EUI × 43 Civs) stay the same; what fills them is the
layout's, after that era's script.

- **Installer files:** VPUI, the tips, Squads and the two Promotion mods are deployed when the
  Release has them and left out when it does not, as its own installer did. Everything else is
  still required, so a broken source still stops the install before the game is touched.
- **ModBuddy projects:** the eight mods, each from where that Version keeps it. 43 Civs is
  refused, before anything is touched. In 1.x it was a mod with a folder per interface and a map
  script that replaced the root one for the Community Patch alone, put together by hand at
  release time, and nothing here reproduces that.
- **A mod with a `.civ5proj` and no `.modinfo`** gets the one ModBuddy's Build would have
  written. That file is the empty skeleton upstream's `generate_modinfo.py` writes from the
  project's header (`<Mod>`, the properties, dependencies, references and blocks), then
  completed as ADR-0014 completes a committed one. So every line is the script's line, and the
  same rules apply: nothing this Deployment does not deploy, and nothing that does not exist.

  The one addition is the DLL at the top of `(1)`. The folder copy skips it because Sync places
  the one DLL itself, but the written modinfo must list it: its `OnGetDLLPath` action is what
  makes the game load it.

  Unlike completion, this is not optional. A mod without a `.modinfo` does not exist to the
  game, so a project that cannot be read stops the install.
- **Every folder an old install leaves behind is Claimed:**
  - the old mods: `(3) CSD for VP`, `(4) Civ IV Diplomatic Features`, `(5) More Luxuries`,
    `(6b)` and the Promotion mods;
  - every older name of each, and of `(2)`, `(3a)` and `(3b)`: `(2) Community Balance
    Overhaul`, `(6a) …`, `(6c) 43 Civs CP`.

  These are the names `VPSetupData.iss` deletes on every install today. Before this the
  installer did not delete them, so a player coming from an old official install kept, for
  example, the old City-State Diplomacy mod active beside a current Vox Populi.

Folders deploy under their current name, whatever the Version called them, as `(3a)` already did.
That is the latest name upstream used: CBO deploys as `(2) Vox Populi`, the mod it became by ID,
and `(7b)` as `(4a) UI - Promotion Tree for VP`. The game reads the mod's name from its modinfo,
so the folder name only decides what Sync replaces.

## Evidence

- Measured against `Release-1.2`, the first Release whose modinfos ModBuddy built and committed,
  the generator writes the same lines, apart from two things:
  - the md5 of text files that git checks out with other line ends on Linux, which the game does
    not check (ADR-0013). Since ADR-0018 every md5 is taken as a Windows checkout holds the
    file, which is what ModBuddy hashed;
  - the final newline.
- Against `generate_modinfo.py` on 1.0 the only lines missing are of files the installer never
  deploys: `SampleEvents.xml`, `INSTRUCTIONS.txt`, and an action naming a file the mod lacks.
  The fixture oracle in `crates/core/tests/fixtures/modbuddy-oracle` holds this.
- Of all 200 `Release-*` tags, 191 refreshed the checked-in DLL in the Release commit itself
  and deploy it. Of the other nine:
  - 1.0.1, 1.0.3, 1.1, 1.1.1 and 1.1.2 are not listed. The game code changed after their DLL
    was last committed (by 2 to 82 commits of C++), and the official `.exe` packed one built on
    a developer's machine, which no commit has. Before 2.6 nothing can be compiled either.
  - 1.3.1 and 1.3.2 changed no C++ after 1.3's DLL, so it is theirs, and ADR-0001's third
    correction accepts it.
  - 3.10.6 and 4.2.5a compile.
- Compiling is another matter. The build needs upstream's `clang.cpp` at the repository root,
  which Releases have from 2.6 on, so before 2.6 the Shipped DLL is the only one there can be. A
  failed compile with "Compile the DLL myself" ticked, of a Release whose Shipped DLL is
  current, says to untick it. Building 2.6 to 4.8.1 is untested.
- 1.0 to 1.1 have no `.Civ5Pkg` in `UI_bc1`: their script copied it from a developer's own
  folder, which had the three EUI packages, and upstream committed them a month after 1.0 as
  "Add missing UI_bc1 files to the repo" (`fb3c75ba3`). Without them the game registers none
  of EUI's folders ("Unable to load texture [TopPanelGoldenAge.dds]"). The three files are
  byte-identical in every Release since and have never changed, so the installer carries them
  (`assets/eui-packages`) and adds them to a deployed `UI_bc1` that has no package of its own.
- 1.0 to 1.1.4 also have a `UI_bc1` at the root, a month older than the one under
  `Community Patch Project Installer Files/` (`EUI_tooltip_library.lua` differs). The
  installer-files copy is the one that era's script installed, and the one deployed.

## Consequences

- The Lua rule is today's for 2.0 on. Until 5.0 the official installer left `(1)`'s `LUA` out of
  Vox Populi without EUI. Upstream removed that as a bug ("Don't delete LUA folders in VP
  non-EUI", #11927, September 2025), so the installer does not bring it back for old Releases.
- What the offer of a player's own mods reads before any source is in hand
  (`Selection::managed_by` in the Modpack) is the current layout's. An older Version brings no
  mod that a player's mod could need and a current one lacks.
