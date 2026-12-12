# A modpack shared for multiplayer

A multiplayer game of Civilization V needs every player on the same game data: with modpacks,
the same pack. Players have so far compared mod lists by hand and still met desyncs from a mod
one version apart, or a pack built from another Vox Populi.

## The decision

- **The modpack's code** - eight hexadecimal digits, `7F3A-9C21` - is a SHA-256 over every file
  of the built pack (path and contents). Two packs with one code are the same byte for byte.
  Worked out off the drawing thread when the page opens and after every run: a Vox Populi pack
  is some 300 MB, two seconds.
- **"Multiplayer"**, a fold under the card, shows the code, and:
  - **"Share this modpack"** writes one zip into the installer's data folder
    (`shared-modpacks/`): `modpack.txt` - a format number, the code, and the install record's
    choices in the settings file's own lines - `files.txt`, every file of the pack with its
    SHA-256, and `MODS/`, the player's own mods in the pack, whole. Vox Populi itself is not in
    it: the friend's installer gets it from GitHub. A pack built from the player's own checkout
    is refused - a friend's installer cannot get that checkout.
  - **"Open a shared modpack"** - a file picked in the installer's browser, which opens in
    Downloads, or the file dropped on the window - unpacks it with a mod download's guards,
    puts its mods into MODS, and sets the page's choices to its: Vox Populi's version, the
    components, the options, the modpack, its mods ticked and no others. The main button then
    builds the pack. A mod of the same folder name already in MODS with other contents is
    refused, never overwritten, and nothing is written; one there and the same is left as it
    is.
  - After the build the codes are held against each other: "The same as the shared modpack's",
    or the files that differ - which names what to look at when two machines build otherwise.
- **A later format is refused** by an older installer, with the advice to update it.
- **The picker shows shared modpacks first** - `.zip`, and `.7z` for one a player packed again -
  with "All files" a choice away; the unpacker tells the archive by how it begins, and the
  shared files may sit loose or in one folder. A file that is no shared modpack - a modpack
  made by hand, without `modpack.txt` - is refused with what to ask the sender for, not hidden
  (owner, 2026-12-02).

## Amended 2026-12-02: the build follows the code, and the DLC are recorded

Players' reports from 1.1.0: a friend who opened a shared modpack was shown **Play** over
"Open the modpack folder", or "Update to …" over "Play what is installed", and nothing that
said "build". The page compared the shared choices with what was installed, and with the same
choices took the pack in the game for the shared one - though the two codes differed.

- **Until the pack in the game has the shared pack's code, the main button reads "Build the
  modpack"**, whatever the choices say; the note under Multiplayer says to press it.
- **The recipe names the DLC of the game it was built in** - a `dlc` line, the folders of
  `Assets/DLC` but those this launcher puts there. The pack carries the game's database, and
  every DLC adds to it: two players' packs of one recipe, one game with the three map packs
  (`DLC_SP_Maps`, `_2`, `_3`) and one without, had 2765 files the same, the map packs' three
  overrides in one only, and the two database dumps different. Opening a recipe from a game
  with other DLC says which ("Yours lacks Korea. Yours also has a map pack (DLC_SP_Maps).") and
  that the codes will not match however often one builds; the main button then builds only
  where the choices differ, as for any change. Civilization and scenario packs are named, the
  map packs are "a map pack" with their folder, anything else its folder.
- The format stays 1: a launcher before the `dlc` line ignores it, as it ignores every line it
  does not understand; a recipe without one is held to the code alone.

## Amended 2026-12-07: a recipe, said so; bits in the code; a built pack refused unopened

- **The shared file is a recipe**, and the page says so (owner: "this is not truly a modpack
  ... it's a recipe"): **"Share this modpack's recipe"**, **"Open a modpack recipe"**, the file
  `Vox Populi modpack recipe <code>.zip`, and "It matches the recipe's code." The format and
  the internal names stay; a file saved before opens the same.
- **The archive's names are read before it is unpacked.** One without `modpack.txt` at its top
  or in its one folder is refused at once; with a `.Civ5Pkg` in it, as "a built modpack, not a
  recipe" - a player had sent the pack itself, and all of it was unpacked only to be refused.
- **32 or 64 bits** (owner: players on each desync, and the code is to tell a desync): the
  64-bit patch's files and switch are in the pack, so the codes already differed; the code now
  also says which DLL runs the game - 64-bit only with the patch in and its switch on - the
  recipe has a `bits` line, and a friend whose bits differ is told that first. The patch's
  options are not in the code: they live in Documents, and none changes a network game.

## Amended 2026-12-08: the game's language is left out of the code, and said beside it

A game in Polish and one in English built one recipe into two codes: the pack's text dump holds
the game's text in the game's language, and the pack's empty stand-ins for the game's own files
include its text files, one named after the language (`English.xml`). The game is made for
players of different languages to play together, so the code told a difference that is not one.

- **The code leaves out** the text dump (`Override/CIV5Units_Mongol.xml`) and the empty files
  directly in `Override`. Text decides nothing in a game; the stand-ins only say which files the
  player's game has, which the database dump and the recipe's `dlc` line say already. Every
  file is still listed in the recipe and hashed, and a file left out is never named as one that
  differs.
- **The language is said instead**: after the code ("· game in Polish", from the game's
  `config.ini`), and in a recipe's `language` line; a friend whose game is in another language
  is told so, as rarely mattering. Only a mod deciding something by translated text could make
  two languages desync.
- **A launcher works out the recipe's code from its files' list**, as it works out its own, so a
  recipe from 1.2.0 matches too. The recipe's `code` line keeps the code over every file, which
  1.2.0 compares with its own.

## Amended 2026-12-12: everyone plays with LuaJIT, and the engine is said beside the code

The original Lua engine and LuaJIT make different maps from the same settings, so players on
different engines desync, and only LuaJIT gives the same maths on Windows and Linux (ADR-0006,
amended the same day). The engine is outside the pack, so it is not in
the code; it is said beside it instead.

- **Beside the code**, the engine: " · LuaJIT 1a2b3c4d", by its build - eight hexadecimal
  digits of the SHA-256 of the DLL with its link time and checksum cleared, so one build has one
  name however often it is linked - or " · original Lua", with a line under it saying what to
  tick.
- **A recipe is not shared from a game with the original engine.** One shared has a `lua` line
  (`luajit 1a2b3c4d`); a launcher before it ignores the line.
- **A recipe opened selects LuaJIT**, whatever its `luajit` choice says: one from an older
  launcher can say off, and the pack is the same either way.
- **A friend whose engine is not the one in the recipe is told**: another LuaJIT build means another
  launcher version, so the same launcher for everyone and "Update LuaJIT".

## Consequences

- Two builds of the same choices give the same pack on two machines (a test builds one twice,
  apart, and compares every file). What can still make two packs differ is the game itself:
  its own data, read from the player's game into the pack, differs with the DLC a player owns.
  The files that differ say so. The game's language is left out of the code (amended
  2026-12-08).
- A shared modpack holds other authors' mods, as players already pass them around among
  friends; it is a file for the people one plays with, not for publishing.
