# Several DLL mods in one game: merged at the source, compiled as one DLL

Status: **built 2026-12-29 for the 64-bit DLL**; ADR-0048 says how it works, and wins where this
plan differs: a mod brings whole source files and not a git repository, the 64-bit patch's source
is the base and not a layer on top, and a clash is found by the install. Still open from this
plan: the mods catalogue saying that a mod is a DLL mod, the clash shown in the picker, 32-bit
DLLs, and proof that two computers compile the same bytes.

## Why a merge, and not several DLLs at once

The game loads one `CvGameCore_Expansion2.dll` and asks it for one game context
(`DllGetGameContext`). A proxy can stand in that place - the 64-bit patch does (ADR-0022) - but
a DLL mod is not a plugin: it is a fork of the whole game core, its own `CvPlayer`, `CvCity`,
AI and save format. Two loaded together would be two simulations of one game with nothing
between them to join; a proxy can only forward to one. So the mods are joined in their source
and compiled once.

## What a DLL mod must be (the contract, like the catalogue's "what a download must be")

- A git repository descended from `LoneGazebo/Community-Patch-DLL`, its own commits on top of a
  Community Patch commit (a `Release-*` tag ideally). Only `merge-base(mod, CP)..mod` is the
  mod; everything below it is Vox Populi's. Without that, a mod based on 4.22 would bring every
  Community Patch change since as conflicts against 5.5.
- Its SQL/XML/Lua are an ordinary mod beside it, handled as every mod is today.
- The catalogue needs a way to say a mod is a DLL source mod (repo, the base it is made for);
  raise `format` if older installers could misread it.

## The build

1. Take the player's Community Patch Version, as today.
2. Lay each ticked DLL mod's diff onto it with git's 3-way merge, one after another, in a fixed
   order (selection order or catalogue order - decide; it must be the same on every machine).
3. The 64-bit patch on top when it is ticked: it is itself a source patch over the Community
   Patch (ADR-0023).
4. Compile with the toolchains that exist (ADR-0001 32-bit, ADR-0023 64-bit). A merged DLL is
   always compiled; no Shipped DLL applies.

## Conflicts

- Found **in the picker**, live, pair by pair, as mods are ticked (`git merge-tree` is fast),
  and shown as a clash beside `<Blocks>` and the one-DLL rule in `settle_selection`
  (ADR-0010): which two mods, which file and function. Checked again in the build.
- **The player chooses** which to untick, then builds. Nothing is rejected for them.
- **No automatic resolution beyond git's own merge** - no heuristics, no AI: that would be code
  nobody reviewed, in a game where every multiplayer peer must run the same code.

## Open problems to settle when it is built

- **A clean merge is not a working DLL.** Two mods can change one behaviour in different
  functions, add save data in `Serialize` (versions colliding), or add database columns the
  other's SQL does not expect. Compiling catches little of it: prove the merged DLL in a real
  game through `civ5test.py` (the shared test tool), not just a build.
- **Multiplayer:** every peer needs byte-identical DLLs. Prove the pinned builds are
  reproducible across machines (Linux vs the Windows VM); then a shared pack (ADR-0038) and the
  Build Fingerprint carry the mods' commit hashes, so players compare sources, not binaries.
  Fits the desync-hunting goal.
- **64-bit fallback:** the x86 fallback is the release's Shipped DLL (ADR-0023). With a merged
  mod it would be plain Vox Populi, so it needs compiling too, and the patch's manifest
  rewriting for it.
- **ADR-0035:** a player's DLL currently gets no database pass from the build ("unknown"). A
  merged DLL whose mods leave `PerformDatabasePostProcessing` and the `Remapper` alone can get
  the Community Patch's values - checkable from the diff.
- **Save games:** a game saved with a merged DLL loads only with the same merge; say so where
  `AffectsSavedGames` is said today.

## First step when started

Two real (or made-up test) DLL mods forked from a Release: merge by hand with the recipe above,
compile with the installer's toolchain, start a game with `civ5test.py`. Then the catalogue
format, then the picker's clash, then the build.
