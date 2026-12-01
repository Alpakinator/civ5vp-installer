# A pack holds what its DLL does to the database at load

Every time the game loads its database, the game DLL runs
`CvDllDatabaseUtility::PerformDatabasePostProcessing`: Vox Populi's renumbers the IDs of the
tables its `Remapper` table names, resolves `PostDefines` into `Defines`, sets
`ResourceUsage`, and writes its own constants (`MAX_MAJOR_CIVS` and the rest) into `Defines`.
A pack was built without it, from a base the game's own DLL had left, so its dump held the
state before: `MAX_MAJOR_CIVS` 22 in a 43-civ pack, stale `PostDefines`, 2,602 IDs not
renumbered.

The DLL's pass at load fixes the database, but too late for Lua: `GameDefines` keeps the first
value it reads for the whole session, and reads the pack's first. In a 43-civ pack Advanced
Setup stopped at 22 players and map scripts took civs 23 to 43 for city states. Found and
proved in the game by the session working on the DLL (2026-12-01), with a pack fixed by hand
that read 43 everywhere.

## The decision

- **The build does the DLL's pass, in the DLL's order, after the mods' updates**, so the dump
  holds what the DLL would leave and its pass at load changes nothing. Each step is as
  forgiving as the DLL's: a table that is not there is passed over.
- **The values are those of the DLL the pack runs** (`DllPostProcessing`): the Community
  Patch's, 32- or 64-bit, for 22 majors or 43 with 43 Civs; the game's own (no renumbering,
  fewer constants) for a pack with no DLL in it. A player's mod that brings its own DLL gets
  none: what that DLL does is not known, and the pack is as before.
- **A check does not do it.** It dumps nothing the game loads.
- **Checked against the game's own result:** the database of a 43-civ pack as the game loaded
  it, run through the build's pass, equals the one VP 5.5's 43-civ DLL left - every define,
  every renumbered ID (`real_postprocess.rs`).
