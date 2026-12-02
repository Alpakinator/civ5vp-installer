# A bug report in one click

Vox Populi's issue template asks every reporter for the same things: the version and the
components installed, the other mods, a save from the turn before, the Logs folder - with
logging switched on in `config.ini` before the bug - and for a crash `crashes.log`,
`CvAssert.log` and the minidump from the game's `crashlogs` folder. Players find these in three
places, two of them hidden, and reports come without them. The installer knows where all of it
is.

## The decision

- **"Report a bug"**, a fold under the card:
  - **"Logging for bug reports"**, a switch: the seven settings Vox Populi's DEVELOPMENT.md asks
    for set to 1 in `config.ini` - `ValidateGameDatabase`, `LoggingEnabled`, `MessageLog`,
    `AILog`, `AIPerfLog`, `BuilderAILog`, `PlayerAndCityAILogSplit` - and `TurnsBetweenAutosave`
    to 1 in `UserSettings.ini`, so there is always a save from the turn before. Off sets the
    seven to 0 and leaves the autosaves, which are the player's choice in the game's options
    too. Changed in place, line endings kept; not while the game runs, which writes its
    settings back when it closes.
  - **"Make a bug report"**: one zip in the installer's data folder (`bug-reports/`), packed off
    the drawing thread, with:
    - `report.txt` first: the template's first three answers in its own words ("Vox Populi with
      EUI (43 Civ version)"), how it is installed (mods or modpack, 32 or 64-bit, LuaJIT), the
      MODS folder, whether logging was on, the installer's version and system, and what is in
      the zip;
    - the whole Logs folder, `config.ini`, `UserSettings.ini`;
    - `crashes.log`, `CvAssert.log` and the three newest minidumps;
    - the two newest saves, from `ModdedSaves` and `Saves`;
    - the installer's own record of the install and its log.
  - A file over 512 MB is left out and named in `report.txt`; one that cannot be read is left
    out and logged.
- **A crash is said under the card**: a minidump from the last three days the player has not
  been told of, with "Make a bug report" and "Not now". Told once - the dump's name is kept in
  the data folder - and looked for when the installer starts and when the game closes.
- **Nothing is sent anywhere.** The player attaches the zip to an issue themselves; the page
  links to Vox Populi's issues and says the zip holds paths with their user name in them.
- The zip is written by the installer's own small writer over `flate2` (`report_zip.rs`):
  deflated members, UTF-8 names, no zip64 - a report is far below 4 GB.

## Consequences

- The installer now writes two of the game's own settings files, on the player's click only.
- The mods themselves are not in the report (the template asks for them): the list names them,
  and those of the catalogue can be had from where the installer gets them.
