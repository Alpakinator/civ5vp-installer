# The 64-bit patch is offered where it exists

The Vox Populi 64-bit patch ("VP64", `artemigkh/Community-Patch-DLL`, `64bit/`) runs the
Community Patch's game DLL that Vox Populi ships, and the parts of the world renderer that grow with a game, in a separate
64-bit program. The game's own 32-bit EXE stays as it is: a 32-bit proxy takes the DLL's place
inside it and forwards to the 64-bit server. Long games stop running the 32-bit address space
out of memory, and AI turns are faster. Saves are the same either way.

The patch ships as an Inno Setup installer per release - an add-on to an installed Vox Populi
Release, made for that Release's own DLL - and its notes say to run it again after every Vox
Populi install. The owner wants every feature of that installer in this one, with all of the
patch's releases, and 32-bit kept (2026-11-29).

64-bit was the pre-selected choice for a day. Then the patch was offered to Vox Populi
(LoneGazebo/Community-Patch-DLL#13708) and its collaborators did not take it as it stood: no one
has checked it, no one yet answers for it, and its own developer keeps it opt-in as a hedge
against a serious bug. It is a beta (0.1b5, three hotfixes in three days), tested on NVIDIA
cards, hardly in multiplayer. An installer that put it in unasked would decide for Vox Populi
what Vox Populi has not decided, and send the beta's problems to Vox Populi's tracker. So the
owner made 32-bit the pre-selected choice (2026-11-30), until the patch leaves beta or Vox
Populi takes it in.

## The decision

**The patch is part of the Install Configuration.** `Patch64Choice`: 32-bit, or the 64-bit patch
- the newest made for the Version installed, or one named. The default, for a new player and for
a settings file older than the choice, is 32-bit: the patch goes in only where a player chose it.
The page's card offers it beside "Through the Mods menu" and "As a modpack" as a second pair of
choices, **32-bit** and **64-bit**, one click apart, 32-bit on the left as the one pre-selected; which release goes in is under More options.

**The choice says what the patch is.** The 64-bit choice's tooltip ends with three sentences: it
is a beta, made by its own developers and not part of Vox Populi; multiplayer is hardly tested;
its problems are reported to the patch (`PATCH64_ISSUES_PAGE`, its own project's tracker), not to
Vox Populi. A patch that failed at a start has that link beside its reports.

**Where there is no patch, it installs 32-bit and says why.** The proxy hands the game to the one
DLL it was built against and to no other, so the patch is offered only for a Release the patch
names, with its Shipped DLL: not for a checkout, an unofficial build, a
pack of only the player's own mods, a Release no patch is made for yet, or 43 Civs where the patch
has no 43-civ pack (`std-only`). ("Compile the DLL myself" was on that list until ADR-0023: with
64-bit it now compiles the patch's 64-bit DLL, and the 32-bit fallback stays the Shipped DLL.)
The Core settles the choice (`settled_patch64`): 64-bit greyed,
32-bit lit, the reason under them. The player's preference is kept as made, so a Version with the
patch brings it back.

**The installer is read, not run.** The source provider lists the patch's releases (one GitHub
API call), downloads the chosen installer into the App Data Store, checks it against the
release's `SHA256SUMS.txt`, and unpacks it in-process (the `inno` crate). Everything else is
read from that installer too, so no list of the patch's is kept here:

- its two **Patch Packs** (`std`, `m43`): the files that go beside the DLL, each checked against
  the installer's own SHA-256 list;
- each pack's manifest - the Vox Populi DLLs it is made for - and its release option set;
- the option tree its options page shows, from its compiled script;
- the Visual C++ runtime it needs;
- the game EXE builds it knows, from its source at the release's tag.

**A Patch Pack goes into `(1) Community Patch` after the DLL.** Vox Populi's DLL moves aside to
`CvGameCore_Expansion2_x86.dll`, the proxy's fallback; the proxy takes its name; the helper,
`vpproxy.ini`, the compositor, the notices and `VP64\` go in beside them - in MODS for a Mods
Deployment, inside the Modpack for a Modpack one. `(1)` is a Claimed Folder, replaced whole by
every Sync, so none of the patch installer's backups or install record is needed here; the
layout is the one its own installer recognises as installed by hand.

**The switch is written by the Core.** The patch keeps the game's memory savers in `config.ini`'s
`[DisableSystems]` and `ServerRenderer = 1` in its `VP64Options.ini` while it is on; its helper,
`vp64helper.exe on`/`off`, sets both and keeps the player's own values in two side files. The
installer starts no program it does not bring (rule 5) - on Linux the helper would need wine -
so the Core writes the switch itself, from the helper's documented contract and file formats, not
from its source (the patch is GPL-3.0, this installer Apache-2.0). Each side reads what the other
writes: the patch's own off switch and its in-game "Remove 64bit patch" put back what the Core
switched on.

**Everything that can refuse does so before the game is touched.** After the DLL is settled and
before Sync: the release is looked up and unpacked; the game's DirectX 11 EXE must be a build the
patch knows (an unknown build is refused - the patch would only switch itself off - and a known
one it does not run yet is said); the DLL going in must be one the pack is made for; the pack's
files must match their hashes. On Windows a missing or old Visual C++ x64 runtime is said with
Microsoft's link; Proton brings its own. LuaJIT beside the patch is said, untested.

**Sync turns the switch off first when the patch is leaving** - for 32-bit, and in Uninstall -
since it is the one step there that can refuse, and the game must not keep the patch's settings
with nothing left to undo them. Installing the patch writes the release's option set for every
key `VP64Options.ini` does not set already, then turns the switch on. A player's own `mode=off`
survives an install over it, as on the patch's own update.

**The game is the patch's to start.** The switch is settled again before a Launch and when the game
closes: a game never started has no `config.ini` to write into until its first start, and the
patch can switch itself off at a start that failed. The card says when the patch is switched off
or failed, and offers to switch it on again; the patch's reports are a click away.

**The options are the file's.** The patch reads `VP64Options.ini` at every game start, a player
may edit it, the patch's own installer writes it. So the page reads it every few seconds and a
click writes the one line it changes, never while the game runs. `ServerRenderer` belongs to the
switch and is shown, not changed.

**Before the patch is in, the page shows what the install will set.** The patch's bare defaults
have nearly everything off; the release's option set, which an install writes for every key the
file does not set, turns on what its developers ship switched on (in 0.1b5h2: the server drawing
units, fights, cities, farm fields and landmarks, and three of the AI-turn speed-ups). Shown as
bare defaults the page read as "almost everything disabled" beside the patch's own installer
(owner, 2026-11-30), so until the patch is installed an option the file does not set shows the
option set's value; once it is installed, the file holds those values and the page reads them.

**What is installed is read from the game.** The Deployment State takes the patch from `(1)` - the
proxy settings and the kept DLL beside it, its version from the notice - so a patch added by its
own installer, or removed by Vox Populi's, is seen as it is. A newer patch for the installed
Version is `NewerPatch64`: the button reads "Update the 64-bit patch".

## Alternatives not taken

- **Run `vp64helper.exe`.** The contract's owner, but a Windows program: on Linux it needs wine,
  which rule 5 rules out, and on Windows it would be the first program run that the installer
  does not bring.
- **Build the patch here.** Its x64 build needs an MSVC toolchain, PGO and its own pinned
  libraries; the releases are what its developers test.
- **Ask the patch's developers for a zip beside the installer.** Cleaner to read, and still a
  good request; until then the installer is the only published form, and reading it works.
- **The patch's options in the installer's own settings.** A second copy of a file the patch
  owns; it would drift the first time a player edited the file.

## Consequences

- Rule 6 gains four files outside the Claimed set, all in the Documents Folder and all written
  only by the switch and the options: `config.ini` (its `[DisableSystems]` keys of the patch,
  nothing else), `VP64Options.ini`, `vp64-config-side.ini` and `vp64-options-side.ini`.
- A Version with no patch yet - a Vox Populi Release out before the patch for it - installs
  32-bit until the patch's developers publish one; the page says so, and a player's 64-bit
  choice follows on its own.
- An update of the game's EXE that the patch does not know refuses 64-bit until a patch release
  knows it; 32-bit installs meanwhile.
- Not carried over from the patch's installer: Vox Populi 5.4.8's own Lua crash fixes (5.5 has
  them), the "also remove logs, reports and settings" box (Uninstall keeps them, the patch
  installer's default), and the helper's diagnostic report (the patch writes one itself when it
  fails, linked from the card).
- The patch's releases come from its developers' fork; `PATCH64_REPOSITORY` is one edit when
  they move.

## Found before 1.0 (2026-11-30)

- **Which copy is the installed patch.** A Modpack that holds the Community Patch is what the
  game runs; a copy an earlier Mods install left in MODS (a Modpack install keeps the MODS
  folders) is not the installed patch. Read the other way, the switch was turned back on for a
  32-bit Modpack game, which then drew no forests or fog.
- **On means its settings are in.** With a `config.ini` that does not hold the patch's settings -
  a game first started from Steam, the installer closed - the patch still waits; the installer
  settles the switch when it starts, as well as before a Play and when the game closes.
- **Uninstall works without a `config.ini`.** Deleted by the player, it has nothing to be put
  back into: its record goes and the Uninstall goes on.
- **An empty value** in `[DisableSystems]` is recorded as the 0 it means; a record with an empty
  value cannot be read back, and lost all eight.
- **A `:` in a path inside the patch's installer** is refused with `..`: on Windows `C:` joined to
  the unpack folder replaces it.

## Amended 2026-12-21: releases that describe themselves

The patch moved to `VoxPopuliTeam/VP64`, and its releases now carry a file that says what is in
them, with a zip per pack - the good request above. Where there is one it is read in place of the
installer (ADR-0048); the releases before it are read as described here.

## Addition (the extras pointed out, 2026-12-02)

The patch's own installer walks every player through its options page, where its visual
additions and gameplay changes start off. Here those were in a fold a new player might never
open. So while 64-bit is chosen and the patch is not in the game, a line under the 32/64-bit
choice says the extras are there, all off, with **Show the 64-bit options**; choosing 64-bit
opens the options section, and the button scrolls the page to it. Nothing is switched on for
the player: the values stay the release's option set (owner, 2026-12-02: so players do not miss
useful features).
