# Play starts the game directly

The owner wants Civilization V's start at least ten times faster (2026-12-09, "I want this speed
up to be both on my Linux and also on other people's Linuxes and on Windows"). Measured that day
on the owner's machine: Play asked Steam (`steam://rungameid/8930`), and the game's process
existed **6 s after the click**. On Linux Steam boots a whole Proton only to run the game's
install scripts (the VC++ 2008 runtime, DirectX 9 and 11), finds all three installed as on every
launch - it ran them on every Play since at least 2026-12-06, 4 to 8 s each - then checks the
shader depot, the cloud and stats, and asks DirectX 9 or 11. None of it is work the game needs.

## The decision

Play starts the game itself when the Core can say how, and asks Steam as before when it cannot.

- **Windows:** `CivilizationV_DX11.exe`, from the game's folder, with `SteamAppId=8930`.
- **Linux, under Steam's Proton:** Steam's own command for the game, word for word: the player's
  launch options through `sh -c`, with `%command%` standing for Steam's launch wrapper and reaper
  (`reaper SteamLaunch AppId=8930`, which is how this installer recognises the running game,
  ADR-0024), the Steam Linux Runtime and Proton's `waitforexitandrun`, plus the `STEAM_COMPAT_*`
  variables Steam sets. The Proton is the one that last ran the game, read from `config_info`
  beside the prefix, and only while it is still the one picked in Steam's Properties; the runtime
  is the one its `toolmanifest.vdf` requires, found by its `appmanifest`. On the owner's machine
  the plan is the command Steam logged for its own Play, byte for byte.
- **Always DirectX 11**, the version the 64-bit patch needs; Steam's choice no longer comes up.
- **`steam_appid.txt` (`8930`) beside the EXE**, written before the start when it is not already
  there: without it the EXE asks Steam to start it again (`SteamAPI_RestartAppIfNecessary`).

**Through Steam instead**, every time, when: Steam is not running (the game's `SteamAPI_Init`
needs it, and `steam://` starts it); the EXE is missing; on Linux the game is not in Steam's
prefix, Steam runs it with no tool or another tool than last time (Steam then starts it once and
`config_info` follows), the tool is not started as Proton is, or the runtime, the reaper or the
entry point is missing; or the start itself fails. The log says which.

## What is kept and what is lost

The game still checks its ownership with the running Steam client and registers with it: Steam
shows it in-game and counts its playtime (seen in Steam's log, "Game process added", for a game
started this way). Steam's overlay is not injected, as Steam injects it only into a launch of its
own; the cloud sync Steam makes before a launch is skipped - Civilization V reads and writes its
Steam Cloud saves itself, through the API.

## Rules amended

`CODING_STANDARDS.md` rule 5 gets a third exception: the game itself, started at the player's
Play. Rule 6 lists `steam_appid.txt` in the Game Installation beside the shim of ADR-0024.
