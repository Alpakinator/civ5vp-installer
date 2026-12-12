# Replaced Files, and LuaJIT as the game's Lua engine

Civilization V loads its script engine from `lua51_Win32.dll` in the Game Installation root.
The shipped file is stock Lua 5.1.4 (PUC-Rio) - verified by its version string - and the game's
own executables, its stock DLLs and Vox Populi's `CvGameCore_Expansion2.dll` import 80 symbols
from it between them, every one of them a standard Lua 5.1 C API function. LuaJIT is
ABI-compatible with Lua 5.1 by design, so a 32-bit LuaJIT build renamed to `lua51_Win32.dll`
satisfies all of them. The community has been doing this since 2013.

Until now the installer has never written outside its Claimed Folders. That invariant is what
lets a player trust it beside their other mods, and it is stated in `CONTEXT.md` and
`docs/spec.md`. Replacing the engine cannot be done inside a Claimed Folder: the file belongs to
the game and lives in a directory the installer otherwise only reads.

## Decision

Introduce a third category beside Claimed Folders and Claimed Files: the **Replaced File**. A
Replaced File is a game-owned file the installer may overwrite, subject to four rules that
Claimed things do not need.

1. The original is copied into the App Data Store *before* the first replacement, and that backup
   is never written again. A second Deployment must not save LuaJIT over the stock engine.
2. Uninstall restores it. Removing the installer's work must leave the game with the engine it
   shipped with.
3. It is opt-in. The default configuration replaces nothing.
4. Opting back out restores it too. A Deployment that does not ask for the replacement puts the
   original back, so the choice is reversible by the same control that made it. Without this the
   checkbox is one-way, and the only route back is uninstalling everything else as well.

Rule 4 is driven by what the Backup Store holds, not by what the remembered settings say. An
older build that has never heard of this choice rewrites the settings file without it, so a held
backup is the only trustworthy evidence that an engine was replaced and still needs putting back.

The only Replaced File is `lua51_Win32.dll`.

*Later additions, on the same four rules:* Brave New World's main menu theme
(`OpeningMenu_Exp2.wav`, replaced with generated silence) and its opening movie
(`Civ5XP2_Opening_Movie_en_US.wmv`, replaced with the Vox Populi intro carried in the binary).
The movie cannot be overridden from a mod or the Modpack: `CivilizationV.exe` names it by its
full path under `Assets\DLC\Expansion2`, so replacing the game's file is the only way in.

LuaJIT is built from source with the bootstrapped toolchain rather than shipped as a prebuilt
DLL, for the reasons already given in ADR-0001: the installer does not deploy binaries it did not
compile. The pin is in `docs/pinned-artifacts.md`.

## Considered Options

- **Ship a prebuilt LuaJIT DLL** - rejected: it contradicts ADR-0001, and the binaries on offer
  are abandoned. The circulating community builds date from 2013-2017, and MoonJIT's repository
  has been archived since 2021.
- **Upgrade the game's SQLite as well** - not possible rather than rejected. SQLite 3.7.17 is
  statically linked into `CvGameDatabaseWin32Final Release.dll`, which exports 135 mangled C++
  symbols and no `sqlite3_*` entry points at all. There is nothing to bind a modern SQLite to.
- **A fourth injected boundary in the Core, for LuaJIT** - rejected: the work splits cleanly along
  the two that already exist. Fetching pinned source is the source provider's job and compiling it
  is the toolchain runner's, and neither needs to learn anything it does not already do.

## Consequences

- `GameFolders` gains the Game Installation root, which the Core was previously and deliberately
  not given. A path that decides where a game file gets overwritten is one detection must resolve,
  not one Sync may infer.
- Uninstall becomes stateful: it needs the backup store to do its job. A player who deletes the
  App Data Store between install and uninstall keeps LuaJIT, and the uninstall reports that rather
  than failing.
- Steam's "Verify integrity of game files" silently restores the stock DLL. The installer
  therefore treats a stock DLL in the game as "not deployed" and replaces it again on the next
  run, rather than assuming its own last write survived.
- The honest performance claim is narrow. The measured community results are for Lua-dominated
  work - map generation, the interface, script-heavy add-ons. Vox Populi's AI turn time is native
  C++ in `CvGameCore_Expansion2.dll`, which LuaJIT cannot affect, so the UI must not promise
  faster turns.
- Mods relying on Lua 5.1's deprecated implicit `arg` table in vararg functions break under
  LuaJIT, which never implemented it. That is the known source of breakage (InGame Editor,
  CivWillard, Cultural Capitals), and it is why the option is one a player turns on rather than
  one they inherit.
- **The engine is built from patched source.** A drop-in replacement has to agree with the
  engine it replaces about behaviour Lua leaves undefined, because that is what the mods were
  written against - not the standard. Vox Populi's own top panel proved it: `table.insert` with
  an explicit position measures the table with `#t`, `#t` on a table with a hole is undefined,
  and the two engines answer differently, which cost the panel every strategic resource icon but
  horses. Divergences of that kind are closed in `crates/toolchain/src/luajit/patches.rs` and
  documented in `docs/pinned-artifacts.md` §7. The rule for adding one: it must be behaviour the
  language leaves undefined *and* a case where the shipped engine's answer is the one mods
  depend on. Anything where LuaJIT is simply stricter than a mod expected - the `arg` table
  above - is the mod's bug and stays the mod's bug.

## Amended 2026-12-11: on by default, built by the release

The owner wants LuaJIT ticked by default. Built on the player's machine, that would have cost
every first install the build tools - about 1.1 GB and a question about Microsoft's terms -
where a Release install otherwise downloads none. So each release of the launcher builds the
engine once, in the release workflow, from the same pinned source and patches with the same
bootstrapped compiler (`crates/sources/examples/build-luajit.rs`), attaches it to the release
as `lua51_Win32.dll` with LuaJIT's `COPYRIGHT` beside it, and builds both binaries with its
SHA-256 (`CIV5VP_LUAJIT_SHA256`). The launcher downloads that file by its own version's tag,
uses nothing that does not hash to it, and checks it against the player's game exactly as a
built one is checked (`crates/toolchain/src/luajit/released.rs`).

This relaxes "the installer does not deploy binaries it did not compile" as far as it must and
no further: the binary is compiled by this project's own build, from this project's pinned
inputs, and is pinned by checksum into the binary that uses it - not a community build.

- A launcher built without the checksum - a developer's own - compiles the engine as before.
- A released engine that cannot be downloaded is built locally only where the build tools are
  already installed; otherwise the install stops before the game is touched and says to try
  again or untick LuaJIT. A failure never sends a 1.1 GB download nobody agreed to.
- Ticked by default on a **first run** only. A settings file from before says what its player
  had - off, for nearly everyone, since that was the default - and it is kept: an update of the
  launcher still never opts anyone into replacing a file of the game. The arg-table breakage
  above is why the note "Some older Lua mods do not work with it" stands under the tick.

## Amended again 2026-12-11 (2.1.1): carried inside the launcher

2.1.0 attached the engine and LuaJIT's `COPYRIGHT` to its release page, and the owner found
the page confusing: it is to hold the two launchers and nothing else. So the engine is no
longer downloaded at all. The release workflow still builds it once, as above, and both
binaries are built with it inside (`crates/toolchain/build.rs`, from the folder
`CIV5VP_LUAJIT_ENGINE` names), with LuaJIT's licence shown in full under "About and licences".
The launcher writes the engine out to its data folder and checks it against the game as
before. About half a megabyte on each launcher, and no download that can fail.

- The checksum (`CIV5VP_LUAJIT_SHA256`) is gone with the download: the engine comes from the
  same workflow run as the binary that carries it.
- 2.1.0's release keeps its `lua51_Win32.dll`: the launchers of 2.1.0 download it from there by
  their own tag.
- A carried engine that cannot be written out is built locally only where the build tools are
  already installed, as a failed download was.

## Amended 2026-12-12: the maths functions are compiled in; multiplayer is played with LuaJIT

The owner heard of desyncs in multiplayer with LuaJIT (one public report: a player with LuaJIT and
one without desynced on turn 2). Measured with one Lua probe run by both engines on Windows 11,
Wine 11.23 and Proton 11:

- **Between the two engines**, on any one system: `math.random` after the same seed, the order
  `pairs` visits number keys in, `#` of a table with holes, `math.deg` in the last bit, and how
  numbers are written (`1e+15` against `1e+015`, `-0`, `%d` past 2^31). Each engine is the same
  on every system, so these desync only players on different engines.
- **Between Windows and Linux**, for both engines alike: `sin`, `cos`, `tan`, their inverses and
  hyperbolics, `exp` and `log10` of the C runtime differ in the last bit for up to a fifth of
  arguments. Arithmetic, `sqrt`, `pow`, `log` and `fmod` agreed.

Then in real games, Linux (Proton 11) against Windows 11 in the VM with the same files, settings
and seeds, a digest of every plot and player each turn (Vox Populi 32-bit, four civilizations on a
small map): Communitu for 40 turns and Climatic for 5 played the same on both systems with the
original engine, LuaJIT 2.1.3 and this build alike. Between the original engine and LuaJIT the map
already differed. So the desync shown is players on different engines; the last-bit differences
did not reach these two map scripts, and the musl functions close them for scripts and mods that
they would reach. A first Climatic pair differed for another reason: a map option the setup leaves
at what that machine last saved (option 16, override AssignStartingPlots, unsaved on one of them)
- in a real multiplayer game the host sends its options.

A multiplayer game runs the Lua that decides what happens - the `GameEvents` handlers of mods, and
the map script if each machine generates the map - on every machine. So the engine carries the maths
functions of musl, compiled from source like the rest of it, and every caller in LuaJIT reaches them
(`crates/toolchain/src/luajit/detmath.rs`; the pin and the measurement in `docs/pinned-artifacts.md`
§7). The same Lua now gives the same bits on every machine, which the original engine cannot - so
multiplayer is played with LuaJIT (owner: "I am fine with enforcing LuaJIT for players playing
multiplayer"). A modpack recipe is not shared from a game without it, a recipe opened selects it,
and the Multiplayer fold names the engine beside the code (ADR-0038).

This is not the rule above for patches - the original engine is no better here - but the reason the
engine is patched at all: a replacement that makes the game of one player differ from that of a
friend is broken, whatever the standard says.
