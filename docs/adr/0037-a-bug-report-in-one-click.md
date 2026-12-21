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

## Amended 2026-12-21: a report fits GitHub, says where it goes, and holds the Mods table

GitHub takes no attached file over 25 MB, and the whole Logs folder made reports far larger. On
the owner's machine Logs held 649 MB in 270 files: ten runs of the 64-bit patch in
`Logs/VP64/run/<stamp>/` (`render.log` up to 52 MB, `shell_composite.log` up to 28 MB each) and
earlier sessions' `shell_composite.<stamp>.log` up to 39 MB, all from earlier games. Two reports
made from it on 2026-12-15 were 98 and 110 MB, and a player could not attach theirs for days.
The report and the page also sent everything to Vox Populi's issues, while a problem with the
launcher belongs to the launcher's.

- **At most 24 000 000 bytes** (`BUG_REPORT_LIMIT`): a megabyte under GitHub's 25, read either
  way.
- **What a report needs is always in**: `report.txt`, `mods-table.txt`, the game's current logs
  (the files directly in Logs - not an earlier session's, whose name holds a date between dots),
  the patch's newest run, `config.ini`, `UserSettings.ini`, `VP64Options.ini`, `crashes.log`,
  `CvAssert.log`, the three newest dumps, the two newest saves, and the launcher's record and
  log.
- **The rest goes in newest first, each piece where it still fits**: earlier sessions' logs,
  older runs of the patch - a run whole or not at all - and the other files under Logs.
- **A long text goes in as its start and its end**: each text keeps at most 8 MiB, a quarter
  from its start (what failed to load) and three quarters from its end (the bug), cut at line
  ends, with a line between in its own line endings that says how many bytes are left out
  there. Where what a report needs does not fit at that, the longest of 4, 2, 1 MiB, 512 or
  256 KiB at which it does. A test game with the logging on wrote Lua.log of 0.5 to 5.8 MB and
  Database.log of 55 to 113 KB on the owner's machine: whole. A text is never left out as too
  large any more; another file over 512 MB still is.
- **Measured, and made again**: the Core chooses by what each file is expected to deflate to -
  a fifth for a text, the whole size for a save or an archive, a third for anything else, as the
  owner's files did (logs 4 to 9 times smaller, a dump 9.6, a save 93 % of its size). The shell
  writes the zip and measures it; one over the limit is made again with what was expected scaled
  down by how far over it came, until it fits or holds only what a report needs at the shortest
  cut - at most six times. The owner's 649 MB made a 15.8 MB report the first time.
- **`report.txt` says what was done**: each cut file with how much of it is in ("cut to its first
  2.0 MB and its last 6.0 MB of 17.4 MB"), and each piece left out with its size and why ("no
  room", "too large").
- **Where it goes**, at the top of `report.txt` and in the fold's text, with a link to each beside
  "Make a bug report": a problem with the launcher - installing, building the modpack, or mods
  that behave otherwise than without the launcher - to the launcher's issues
  (`LAUNCHER_ISSUES_URL`); a bug in Vox Populi itself to Vox Populi's (`VP_ISSUES_URL`).
- **The page says the size** beside "The report is in …". When what a report needs is larger
  than the limit by itself, the report holds only that, and the page says, in the warning's
  colour, that it is larger than GitHub takes, to make the issue without it, upload the zip to a
  file host and send its link in a private message on the CivFanatics forums to the developer who
  answers.
- **`mods-table.txt`**: the `Mods` table of the game's `cache/Civ5ModsDatabase.db` - each row's
  `RowID`, `Enabled`, `Version`, `ModID`, the `Name` of its properties and the folder of its
  `.modinfo` - the order the game reads the ticked mods in, and what tells a game with the
  launcher from one without it. Read through the modpack assembler (`mods_table`, a method of
  boundary three, not a fourth), opened read-only and waiting up to two seconds for a game that
  is writing it: the report is made while the game may run.

A report may now come without the logs of earlier sessions; a developer who needs one asks, and
`report.txt` names each one left out.
