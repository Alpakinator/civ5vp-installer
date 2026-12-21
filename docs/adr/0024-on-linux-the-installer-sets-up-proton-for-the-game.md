# On Linux the installer sets up Proton for the game

Civilization V is a 32-bit program with 4 GB of address space. Under Proton's default the Linux
side of Wine - its libraries and the graphics driver - is mapped into those 4 GB too, and a late
Vox Populi game runs out of them. The owner's CivFanatics guide (2026-11-02, "Preventing Civ 5
crashes on Linux via Steam launch options") is the fix every Linux player of Vox Populi needs,
and the owner asked for it as buttons in the installer, for 32-bit and 64-bit Vox Populi alike,
saying what they change (2026-11-29).

## The decision

On Linux, with the game under Proton, a fold under the card, **Linux: set up Proton**, open
while the setup is missing. It says what it changes and shows the launch options before and
after; **Set up Proton** makes the two changes, **Undo** takes them out.

1. **The game's launch options in Steam** get `PROTON_USE_WOW64=1` and
   `WINEDLLOVERRIDES="msimg32=n,b"`. WoW64 runs Wine's Linux side as 64-bit, outside the game's
   4 GB.
2. **`msimg32.dll` beside `CivilizationV_DX11.exe`**, 2.5 KB: `assets/linux/msimg32.dll`, the
   guide's DLL as the owner plays with it, beside its source `assets/linux/msimg32.c` (rebuilt
   with clang it is the same code; only the linker's version, timestamp and import layout
   differ). Under WoW64 the game gets the whole
   4 GB, its memory reaches the top, a pointer wraps past 4 GB and the game crashes at startup;
   the shim reserves the top 64 KB in `DllMain` and forwards the one function the game takes
   from `msimg32` (`AlphaBlend`) to `gdi32.GdiAlphaBlend`. The override makes Wine load it.

The same two for 32-bit and 64-bit Vox Populi: the 64-bit patch moves the game's data into its
64-bit server, but the 32-bit EXE - the window, its graphics, the shim's reason - stays.

### The launch options

Steam runs them through a shell with `%command%` replaced by the game's command, and appends them
to the game's arguments when there is no `%command%`. The variables go in front of the command
that runs `%command%`: not straight before it (`gamemoderun PROTON_USE_WOW64=1 %command%` would
pass the variable to `gamemoderun` as a program) and not at the start of the line
(`W=…; $W %command%` would make it a shell variable the game never sees). An override list the
player has is extended, not replaced. A line that sets either variable somewhere else - an
`export`, another command - is refused with the line to add by hand, never guessed at. Everything
else in the line is kept byte for byte.

They live in `userdata/<account>/config/localconfig.vdf` of the Steam client whose libraries hold
the game, for the account `config/loginusers.vdf` marks `MostRecent`. Steam keeps the file in
memory and writes it back when it closes, so it is written only while Steam is closed: the fold
says so and offers **Close Steam** (`steam://exit`). One value is replaced, or one key added;
every other byte of the file is kept.

A line written as a shell script - an `if`, a `$( )`, a subshell, backticks - is refused the
same way: where the game's command starts in it is not to be guessed at, and variables put in
the wrong place break the line or never reach the game. In an override list `dll=` (disabled)
keeps its `=`: an entry without one Wine skips.

Only for a game in Steam's own prefix, `steamapps/compatdata/8930/pfx`. Another launcher's Wine
prefix (Heroic's for the Epic copy) has a `drive_c` too, but Steam's launch options are not what
starts that game.

### Undo

The launch options as they were, when they still read what the setup wrote (the App Data
Store's `proton-setup.txt` holds both); otherwise only the setup's own words are taken out, and a
variable the player has since given another value is theirs. The shim only while it is the
installer's, byte for byte: another `msimg32.dll` is shown and left alone. One that Set up
replaced - the fold says so before the click - is kept in the App Data Store
(`proton-msimg32-before.dll`) and put back.

### Whether it took effect (2026-12-03)

A setup in place says only what Steam was told. A Proton that ignores `PROTON_USE_WOW64`, a game
started without Steam's launch options (outside Steam, under another account), or Wine not
loading the shim leaves the game squeezed - or, WoW64 without the shim, crashing - under a card
that said "set up". The owner asked for no false sense of security.

So each run of the game, while the installer is open, is looked at once it has run ten seconds,
through `/proc`: the program the process runs is Wine's 64-bit loader under WoW64
(`x86_64-unix/wine-preloader`) and the 32-bit one otherwise; with the shim the memory map holds
`ffff0000-100000000 ---p`, the top 64 KB reserved, and without it nothing is there; the
`msimg32.dll` mapped is the game folder's or Wine's own; and the environment says whether the
two variables reached the game. Seen on proton-cachyos 11.0, 2026-12-03, with and without each
half. The process is the one whose program is one of the game's EXEs, not the 64-bit patch's
server, which is 64-bit under any Proton.

The card says "it works" only from such a run, made under the launch options and shim as they
are now (the App Data Store's `proton-run.txt` keeps the last). Until then a setup in place is
"not yet seen working". A run that went without a half says which, and why: the variable never
reached the game, its Proton ignored it, or Wine did not load the shim.

**A game that crashes at startup is read too (2026-12-05).** The process was first looked for
every 2 s and read once it had run 10 s. Under WoW64 without the shim the game is gone half a
second after Wine loads it: a player's Proton log (Proton Experimental 11.0-20261123b, NVIDIA,
CachyOS, `PROTON_USE_WOW64=1` alone) ends in a page fault reading `0xfdfffffe` at `0x7bf7ea01`,
in `ntdll` under `msvcr90`, with Wine's own `MSIMG32.dll` loaded - and the same Proton on the
owner's machine does the same, to the address. That run, the one the card is there for, was
never seen: the fault comes half a second after the EXE loads, and the process is gone a second
or two after it started. Now the process table is scanned for the game four times a second,
and once found, its memory map is read every 100 ms until it has run 10 s or has closed; one
that closed first is judged by its last map, and the card says it crashed at startup and how
soon. The scan is the costly part - the whole table, about half a core while it runs in a
debug build - so it runs only from the game's start (its Steam launcher up) until the EXE is
found, and gives up after 90 s, where it waited 240: measured, a look that never found the
game scanned for the full wait. Wine names the process and rewrites its arguments as
it starts, so the arguments are read afresh each time, only of the processes named like the
game. Seen catching that crash on the owner's machine (2026-12-05).

## Evidence (2026-11-30, Proton 11.0, RTX 3050 laptop, 0.1b5h2 on Release-5.5)

A turn-100 Standard map, 8 players, held paused on the largest city at 1600x900, VSync off; frame
rate and the per-second 99th-percentile frame time from the patch's compositor log over 60 s,
cross-checked by DXVK's HUD; free address space in the 32-bit EXE by reserving it in halving
blocks (the guide's probe).

| | fps | p99 frame time | free in the EXE |
| --- | --- | --- | --- |
| 64-bit patch, WoW64 + shim | 126 | 10 ms | 2.4 GB |
| 64-bit patch, Proton's default | 73 | 36 ms | 1.4 GB |
| 32-bit, WoW64 + shim | ~120 (HUD, 88-160) | - | 2.2 GB |
| 32-bit, Proton's default | ~120 (HUD, 103-138) | - | 1.1 GB |

The 32-bit game does not go through the patch's compositor, so its rate is DXVK's HUD read off
three screenshots, not a 60-second count. WoW64 roughly doubles the free memory either way; for
the 64-bit patch it is also 70% more frames on this card. The guide's own 32-bit figure, late in
a huge game: a turn-282 save, 414 MB free without WoW64, 1,744 MB with it, and a crash on the
first AI turn without.

## Not taken: issue 18's AMD settings

The patch's issue 18 (an AMD RX 9070 XT) went from 32 to 133 fps with
`VPSHELL_MODEL_DIRECT_STREAM=all` and a `dxvk.conf` holding `d3d11.cachedDynamicResources = a`.
On this NVIDIA card the first changes nothing (123 fps) and the second costs a third of the frame
rate and four times the stutter (74 fps, p99 37 ms; both together 72 fps). The first is marked
"TEST ONLY" in the patch's compositor, and the patch's developer is expected to make the AMD path
the default. Neither is written; an AMD-only setting can be reconsidered if the patch does not.

## Not taken: anti-aliasing off

The patch's 0.1b4 notes had MSAA 2 or 4 fog the map after about ten seconds. On 0.1b5h2 with
WoW64, MSAA 2 drew the same map for over a minute and a half, at 101 fps (p99 15 ms) against 126
without, and the patch wrote no report. The game's own setting is left alone.

## Consequences

- Two more things written outside the Claimed Folders, both only by this button and both undone
  by its Undo: one value of Steam's `localconfig.vdf`, and `msimg32.dll` in the Game
  Installation. Steam's "Verify integrity" leaves the shim alone: it is not a game file.
- The shim is a binary in the repository, beside its source; it changes only with the source.
- Nothing on Windows: the fold needs the Documents Folder inside a Proton prefix.
- The setup needs Proton 10 or newer (owner, 2026-11-30: say so). Valve's `proton` launch script
  reads `PROTON_USE_WOW64` from its `proton_10.0` branch on; `proton_9.0` and `experimental_9.0`
  do not have it, and an older Proton ignores the launch option without a word. The card reads
  the Proton of the game's last run from the `version` file beside the prefix
  (`compatdata/8930/version`: "11.0-100", "9.0-203", GE's older "GE-Proton9-20"; the first number
  is the version) and, when it is under 10, says the setup changes nothing there and where in
  Steam to choose a newer one. A warning, not a stop: the file tells of the last run, and the
  setup is right for the Proton chosen next. No file, or one without a number, says nothing.
- The fold is on every Linux page (amended 2026-12-02, a player's report from CachyOS: it was
  hidden where the setup could not be made, and the player looked for it in vain). Where it
  cannot be made - no Steam settings for the account, or a Documents Folder outside Steam's
  prefix - it is folded and says why, naming the Documents Folder in use.

## Amended 2026-12-09: Proton 11 or Experimental is recommended

The owner: "I would like to encourage people to use 11 or experimental" - the Protons the
installer is tested with. The card reads which Proton the player picked for the game, from
Steam's `config/config.vdf` (`CompatToolMapping/8930/name`: `proton_11`, `proton_experimental`,
`proton_10`, `GE-Proton10-25`), which counts from the next start; the prefix's `version` file,
which only says what the game last ran under, stays the fallback, and cannot tell 11,
Experimental and Hotfix apart (all write `11.0-100`).

- **Proton 11 or newer, Experimental:** nothing is said.
- **Proton 10:** a gold note - it works, and 11 or Experimental is recommended.
- **Older than 10:** the warning as before, that it ignores the setup.
- **No tool picked:** Steam runs Civilization V's own version for Linux, which cannot load Vox
  Populi's Windows DLL: said in red.
- **Hotfix and tools it does not know:** nothing.

Each says where to pick one, as Steam's Properties window has it now: 'Compatibility', 'Select
compatibility tool', and 'Show all compatibility tools' when it is not listed. Nothing is
picked for the player: Steam rewrites `config.vdf` while it runs.

## Amended 2026-12-21: the account with Steam settings

2.1.9 took the account `config/loginusers.vdf` names - marked `MostRecent`, which the Steam
client of 2026-12 no longer writes (here, and on a player's CachyOS), or else with the latest
`timestamp` - whenever `userdata` has a folder for it, without asking whether that folder has
`config/localconfig.vdf`. The player's `userdata` held 16 account folders, one of them with the
file, and a `loginusers.vdf` without `MostRecent`; where the latest timestamp names one of the
other 15, the setup ends in "Could not read …/localconfig.vdf". A test of 16 such folders does
exactly that against 2.1.9.

Now the account is chosen among the folders that have the file: the one `loginusers.vdf` names
when its folder has it, and otherwise the one with the file Steam wrote last. With none, the
fold says how many account folders `userdata` holds, that none of them has Steam settings yet,
and what makes Steam write them: open Steam and sign in, then close Steam, which writes them as
it closes. A file that is there but cannot be read is still said with "Could not read" and the
reason.
