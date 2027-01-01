# Changelog

Notable changes, newest first. Versions follow [semantic versioning](https://semver.org),
and each one is the tag the [releases page](https://github.com/Alpakinator/civ5vp-installer/releases)
publishes binaries for.

## 2.3.1 - 2027-01-01

### Fixed

- **A mod that blocks only old versions of another no longer blocks the new ones too.** The launcher
  now goes by the versions a mod names, as the game's Mods menu does.
- **A preset of the 64-bit patch is no longer missing because of its internal name.** One with a
  hyphen in it, or a digit first, was left out.
- Going back to 32-bit, or an Uninstall, no longer stops at a graphics settings file that cannot be
  edited. Your own number is kept and the next one tries again.
- The patch's settings in `config.ini` go back also where its folder was replaced by another
  installer, by the launcher's own record of your values.
- The checksum of the 64-bit patch's installer is looked up again where the release's description
  cannot be used and GitHub gives none.

### Changed

- Putting the 64-bit patch's options back to what the release ships is one write, so a running game
  that takes changes sees all of them or none.
- "Compile the DLL myself" uses the release's own DLL where the release says how it was compiled in
  a way the launcher cannot read, and the result says so.

## 2.3.0 - 2027-01-01

### Added

- **Mods that change the game's DLL, several at once.** The game loads one DLL, so until now such
  a mod replaced Vox Populi's and no two worked together. A mod can now bring the source files it
  changed, in a folder `DllSource`: the launcher merges the changes of every ticked one into Vox
  Populi's source and compiles one DLL, which takes about 10 minutes. Mods whose changes cannot be
  merged are named, with the files, and the game is left as it was. Works with the 64-bit patch
  only. When a mod works only with an older release of the 64-bit patch, "Latest" installs that
  release and the page says so. A mod can bring its DLL ready-made: as the only such mod ticked it
  installs without building anything. The format is in `docs/adr/0048-dll-mods-are-merged-in-their-source.md`.
- **A mod that breaks Vox Populi is named before you play.** Some mods replace a file of Vox
  Populi with a copy made for an older version, and new games then fail with no word of why:
  with Mapscript Compendium ticked, maps can start with no players and an instant defeat. The
  launcher now reads the ticked mods' copies, and where one lacks what the rest of Vox Populi
  needs, a red notice under the main button names the mod and the file, with a button to untick
  it. Mods whose copies still fit are left alone.
- **A modpack shows a mod's additions to the setup of a game.** A mod that changes a screen of the
  main menu, such as the one where you choose the map, did so in a modpack only after the game had
  started, when it was too late. Its screens are now in the main menu too.
- **The 64-bit patch is installed from the description its releases now carry**
  (`vp64-package.json`): its options show before anything is downloaded, and an install downloads
  the one zip it needs (16 MB) instead of the patch's whole installer. Releases without the
  description install as before. One made for a newer launcher says so: "Update the launcher to
  install the 64-bit patch ...", unless the release says its installer will do.
- **The patch's fixes to Vox Populi's own files come with it**, as with the patch's own installer:
  each only over the file it was made from. A file another mod or a player changed is left alone
  and named.
- **Options of the 64-bit patch can be changed while the game runs**, with a release of the patch
  that takes them there.
- **Presets for the 64-bit patch's options**: one button each above the options, setting many of
  them at once. Which presets there are, their names and what they set come with the release of
  the patch, so a new one needs no new launcher. Each option can still be set on its own.

### Changed

- **A 64-bit DLL compiled here has all of the patch's speed work in it.** The launcher's list of
  the patch's features was from an earlier release, so "Compile the DLL myself", and mods that
  change the DLL, went without the later ones. Releases can now bring the list themselves. A
  release made with another compiler than the launcher's gets its own DLL, and the result says so.
- The text on the 64-bit choice is the release's own where it brings one.
- The game's `Terrain64Chunks` graphics setting is held at 16 while the 64-bit patch is in, as the
  patch's own installer does: higher values run the game out of memory. Your own number comes back
  with 32-bit. A release can name another number, another such setting, or none.
- The 64-bit patch's releases and its issue tracker are read at their new home,
  [VoxPopuliTeam/VP64](https://github.com/VoxPopuliTeam/VP64).

### Fixed

- **The game no longer crashes while it closes because of LuaJIT.** While quitting, Civ V gives
  back functions to Lua after it has shut Lua down. The LuaJIT of launchers 2.1.2 to 2.2.0 had by
  then returned that memory to the system, and the game could crash. After updating the launcher,
  press "Update LuaJIT" under the main button.
- **With LuaJIT, screens of a game you left no longer run on in the next one.** After loading a
  save from within a game, a few closed screens could still receive the game's events and fill
  `Lua.log` with errors. The same button brings the fix.
- **Play no longer hangs on "Starting…" when Steam does not start the game.** With a copy of the
  game still open, Steam refuses the start in a window of its own, and the launcher waited a
  minute and a half for a game that never came, then said nothing. Play now comes back within
  seconds and the page says why. If no game shows and Steam says nothing, that is said too.
- **Mods that need Vox Populi can be ticked before the first install.** With "Through the Mods
  menu" chosen they were greyed out until Vox Populi was in the MODS folder, so a new player had
  to install, tick the mods and install again. What the main button installs now counts as there.
- **"Force close the game" ends the 64-bit patch's server of an install through the Mods menu
  too.** On Windows only a server in the game's own folder was looked for, where an install as a
  modpack has it, and only one called `server.exe`. It is now the very program in your install, by
  the name the patch gives it. No other program of that name is touched.
- **The pattern follows the rays of the Play button at once.** When Play starts the game, rays
  grow out of the button and then a pattern is drawn inside them, but it began about a second
  after the last ray had arrived: it waited for lines that ran on unseen past the edge of the
  card. It now begins a tenth of a second after the rays, as it was meant to.
- **Play always starts the DirectX 11 version.** Steam remembers a DirectX 9 choice once made,
  and Play followed it from then on, without a word. The 64-bit patch does not run there. Play
  now asks Steam for the DirectX 11 version by name, so Steam no longer asks and what it
  remembers makes no difference; nothing has to be changed in Steam. Starting the game from
  Steam itself still follows Steam's own choice.
- **"Could not save the 64-bit patch. Check that the disk is not full" with room on the disk.**
  The launcher said so whatever Windows refused, and gave up at the first refusal - which an
  antivirus causes for a moment, while it scans the files just unpacked. It now waits up to
  eight seconds for the files to be let go, calls the disk full only when it is, and otherwise
  names the folder to allow in the antivirus.
- **A modpack no longer takes a file from a mod that keeps it to itself.** A mod marks the files
  the game may use in place of others (`import="1"`), and the modpack did not read the mark: a map
  with its own unmarked `AssignStartingPlots.lua` took Vox Populi's out of the pack, and maps
  that need Vox Populi's could start with no players and an instant defeat. Such a file no longer
  replaces another mod's, and the notes on shared files no longer count it. 'Rebuild the
  modpack' is offered once; players sharing a modpack update and rebuild together.

### Changed

- **The main button's face is the Colossus**, the next wonder of the tree after Petra.

## 2.2.0 - 2026-12-21

### Fixed

- **A modpack notices a mod updated in the MODS folder, even under the same version.** The
  modpack holds the copy of each mod it was built with, and the page said Play after an update
  as long as the folder name stayed the same. Now it names the changed mods and the big button
  reads 'Rebuild the modpack'.
- **A mod with a broken database file goes into a modpack, as far as the game loads it.** The
  modpack stopped at the first file that failed ("Remove or update that mod"), while the game
  loads such a mod anyway. Measured in the game: an .sql file runs up to its failing statement
  and the rest of that file is skipped, an .xml file that fails anywhere is left out whole, and
  loading goes on. The modpack now does exactly that, and says in red which files failed and why.
  Its reading of .xml files is as forgiving as the game's (stray `&`, unknown entities, Windows
  characters, a second root), so files the game loads are no longer dropped.
- **With a modpack, Play leaves your other mods ticked in the Mods menu.** Every Play unticked
  every mod there, so a mod kept beside the pack had to be ticked again each time. Now only
  what the modpack holds is unticked, the page names the mods that load through 'Mods', and
  their ticks survive a rebuild of the pack.
- **A bug report fits a GitHub issue.** It carried the whole Logs folder - 98 and 110 MB here,
  where GitHub takes 25 MB - so it could not be attached. It now keeps the logs of the last game
  whole where it can, cuts very long logs to their start and end, leaves out older logs that do
  not fit and says which, and adds the Mods table and the crash records of the 64-bit patch. It
  names where to send it: 'Launcher issues' for a problem with the launcher, 'Vox Populi bug
  reports' for a bug in Vox Populi.
- **Mods ticked by an older launcher load in the right order even when the game starts from
  Steam.** 2.1.8 put them in the order of the game at Play; a game started from Steam kept the
  old order until then. The launcher now puts them in order when it starts and when the game
  closes.
- **The folders an install adds to MODS are made in the order of their names**, so on an exFAT
  or FAT32 drive the game lists them as it does on NTFS.
- **Proton setup reads the Steam account that has Steam settings.** With many account folders
  and only one with settings, it could pick an empty one and fail; when none has settings, it
  says to open Steam, sign in and close it.

### Changed

- **A modpack an older launcher built is offered a rebuild.** Fixes to how modpacks are built
  reached only players who built theirs again, and the page said Play over the old pack. Now
  'Rebuild the modpack' stands under Play, with a line saying why, whenever the launcher builds
  packs differently from the one that built yours. Play still plays what is installed.
- **The main button's face is Petra**, the next wonder of the tree after the Temple of
  Artemis.
- **A modpack whose mod re-adds rows that are already there leaves that file out**, as the game
  does; it kept the rest of the file before. Such a pack gets a new code, so players sharing a
  modpack for multiplayer need the same launcher version.

## 2.1.9 - 2026-12-21

### Fixed

- **"Could not find the Steam settings" says why.** The Proton section now names the step that
  failed - no Steam folder with a `userdata` folder (and where it looked), no account, or a
  `localconfig.vdf` it could not read.
- **The Proton setup works on a computer with several Steam accounts.** Steam no longer marks
  the account signed in last (`MostRecent`), so with more than one account in Steam's
  `userdata` folder the setup gave up. It now goes by the time Steam notes for each sign-in,
  and failing that, by the account whose settings Steam wrote last.

## 2.1.8 - 2026-12-21

### Fixed

- **Mods ticked by the launcher load in the order the game would load them.** Through the Mods
  menu, Play ticked the mods in an order where the Community Patch came after Vox Populi, so
  its older copies of Vox Populi's files were the ones the game used: no Optimize or Swap
  buttons in the Culture Overview, a squad that moved one unit at a time, EUI screens from the
  Community Patch, and its older start placement for every map: Communitas stopped while
  making the map, and with More Wonders no city-state was placed. The game itself orders the
  mods by their folders' names, and now so does the launcher.
- **More Wonders for VP goes into a modpack.** A mod whose database files were saved in the
  Windows code page rather than UTF-8 stopped the modpack ("did not contain valid UTF-8"); the
  game runs them, and now so does the modpack.

### Changed

- **A modpack orders the mods as the game does.** It put Vox Populi's folders first and the
  player's mods after them; the game takes every folder by its name, as Windows sorts names.
  The two differed for a mod whose folder name sorts before one of Vox Populi's, such as
  `!My Mod` or `(1b) My Mod`, and for names in mixed case: there the game uses Vox Populi's
  copy of a file they share, and runs the mod's database changes first unless it depends on
  Vox Populi. A modpack now does the same, whatever order the mods were ticked in, and the
  notes under mods ticked for the Mods menu now say which copy the game uses.

## 2.1.7 - 2026-12-15

### Fixed

- **The Linux launcher starts on Debian 13 again.** Since 1.1.0 it was built on a newer Linux
  than Debian 13 and stopped at once with "version `GLIBC_2.43' not found" (or seemed not to
  exist). It is now built to run on Debian 12, Ubuntu 22.04, Linux Mint 21 and everything
  newer.

## 2.1.6 - 2026-12-13

### Fixed

- **Map packs no longer keep a shared modpack's codes apart.** A friend without the map packs
  you have (or with ones you lack) was told the codes could never match. Map packs only add
  ready-made maps to the game setup's lists, so the modpack now leaves them out and is the
  same for everyone; owners still see their maps. The launcher still says when the map packs
  differ: pick a map all of you have.
- **The modpack is the same on every drive, for art too.** 2.1.5 left one copy of each Lua and
  UI file that two mods both have. Now that goes for every file the game finds by name - art and
  sounds too - and for a mod that has the same file name twice, where the copy Windows uses
  stays.

## 2.1.5 - 2026-12-13

### Fixed

- **Downloads no longer fail on a slower internet connection.** Two minutes into a download,
  the launcher gave up at the first pause of more than a second, with "Could not reach the Vox
  Populi repository" - so a Vox Populi release, hundreds of megabytes, could fail every time
  on a slower line, and so could large mods and the 64-bit patch. A download now goes on for as
  long as data keeps coming, and only stops when nothing has come for two minutes.
- **The modpack is the same on every drive.** The Community Patch and Vox Populi both have
  their own copies of 25 files, such as the Culture Overview and the map view, and the modpack
  carried both. The game uses the copy it comes to last, and on a drive that lists folders in
  the order they were written (exFAT or FAT32) that could be the Community Patch's: the
  Culture Overview lost its Optimize and Swap and Optimize buttons, trade units could no longer
  be rebased by right-click, and some map scripts failed. The modpack now carries only the copy
  that is meant to win - Vox Populi's, or that of the mod you ticked later.

## 2.1.4 - 2026-12-13

### Highlights

- **A smoother game with LuaJIT.** LuaJIT paid a Windows exception every time it gave up
  compiling a piece of code or a mod caught an error - about 100 times what the original engine
  pays for the same - and with many mods that happens thousands of times a turn. The pause when
  your turn begins was heavier than with the original engine; now it is as light or lighter, and
  map scripts with heavy maths are much faster: Climatic's climate model took 20 s on Linux and
  now takes under 4.
- **Multiplayer without desyncs from the Lua engine.** Players on different Lua engines desync:
  from the same settings, the original engine and LuaJIT make different maps. Multiplayer is now
  played with LuaJIT by everyone: sharing a modpack recipe needs it, and opening one selects it.
  And LuaJIT now gives the same results on Windows and Linux, to the last digit.

### Fixed

- **LuaJIT gives the same maths results on Windows and Linux.** Functions such as `math.sin`,
  `math.cos` and `math.exp` came from the system, and Windows and Linux (Proton) gave answers
  that differ in the last digit - a map script or Lua mod that leans on them could make the
  games of two players drift apart. LuaJIT now carries these functions, from musl, the same on
  every computer. On Linux nothing changes; on Windows the results now match Linux. Test games
  on Communitu and Climatic played the same on both; this closes the gap for the rest.
- **LuaJIT has every function of the original Lua.** Three old ones were missing in LuaJIT -
  `math.mod`, `string.gfind` and `table.setn` - so a mod calling them worked with the original
  engine and broke with LuaJIT. They now behave as in the original engine.
- **Lua errors under LuaJIT name the whole file, as the original engine does.** LuaJIT wrote
  `[string "Assets\DLC\VP_MODPACK\Mods\(2) Vox Populi\Cor..."]:12:` in `Lua.log`, cutting
  off the name of the file with the error; it now writes the full path, exactly as the original
  engine: in errors, in tracebacks and in syntax errors.

### Changed

- **LuaJIT is the engine, and the original Lua engine is for troubleshooting.** Under "More
  options", "Use the original Lua engine" puts back the engine the game came with, to check
  whether a problem comes from LuaJIT; the line under it says that in multiplayer a player on it
  desyncs with players on LuaJIT.
- **Under Multiplayer, your Lua engine is shown beside the modpack code** ("LuaJIT 1a2b3c4d"),
  so everyone can check they have the same one, and you are told if yours differs from the one
  in the recipe.

## 2.1.3 - 2026-12-11

### Fixed

- **The 64-bit patch's main switches show what they turn on.** Bugfixes, Visual additions and
  Gameplay changes each only let the parts under them work, and the patch ships every part of
  Visual additions and Gameplay changes off - so ticking one of those two changed nothing in the
  game, and the parts were far down in "All 64-bit options". Now ticking a switch opens its parts
  right under it, and says so when none of them is on yet. Under each ticked switch, a small
  button says how many of its parts are on ("Visual additions: 2 of 13 on") and opens or folds
  them.

## 2.1.2 - 2026-12-11

### Highlights

- **A faster LuaJIT.** Lua that makes many tables or fills large ones runs faster, from about
  a third to several times, depending on how much the game's Lua already holds: in games with
  Vox Populi and the 64-bit patch under Proton, a million small tables took 0.05 to 0.07 s
  instead of 0.09 to 0.26 s. The game gives LuaJIT its own memory allocator, which is slower
  than LuaJIT's; LuaJIT now uses its own, as it does everywhere else. The game never reads the
  allocator back, so nothing else changes.
- **Updating the launcher brings the new LuaJIT into your game.** Where LuaJIT is installed,
  the launcher says it brings a newer LuaJIT, and an "Update LuaJIT" button under Play puts it
  in, with what you selected installed again as it is.

### Fixed

- A launcher that builds LuaJIT itself, rather than one from the releases page, builds it anew
  when the way it is built changes, instead of taking the earlier engine from its cache.

## 2.1.1 - 2026-12-11

### Highlights

2.1.1 is 2.1 with a simpler download page. What 2.1 brought:

- **Mod groups**: save the mods you play together under a name, and tick them all at once.
- **LuaJIT is on by default** for new players, and comes ready-made inside the launcher: no
  build tools to download for it.
- **The 64-bit patch's main switches** - Bugfixes, Visual additions, Gameplay changes - sit
  right under the 64-bit choice.
- **The 64-bit patch is never "updated" to an older one**, and "Latest release" waits for the
  patch when a Vox Populi release comes out before it.
- **The main button's face is the Temple of Artemis**, the next wonder of the tree after the
  Mausoleum of Halicarnassus.

### Changed

- The download page holds the two launchers and nothing else: the Windows `.exe` and the Linux
  `.tar.gz`. The LuaJIT engine is inside the launcher now, with its licence under "About and
  licences", so nothing is downloaded for it at all. The bare Linux file is gone: launchers from
  1.2 update from the `.tar.gz`, and Linux players still on 1.0 or 1.1 download the new one by
  hand once.
- No more warnings that LuaJIT may cause Lua errors in modpack games, or that the 64-bit patch
  was not tested with it: four 30-turn games with LuaJIT and the 64-bit patch in a modpack ran
  as cleanly as four without. The note that some older Lua mods do not work with LuaJIT stays.

## 2.1.0 - 2026-12-11

### Highlights

- **Mod groups**: save the mods you play together under a name, and tick them all at once.
- **LuaJIT is on by default** for new players, and comes ready-made with the launcher: no build
  tools to download for it.
- **The 64-bit patch's main switches** - Bugfixes, Visual additions, Gameplay changes - sit
  right under the 64-bit choice.
- **The 64-bit patch is never "updated" to an older one**, and "Latest release" waits for the
  patch when a Vox Populi release comes out before it.
- **The main button's face is the Temple of Artemis**, the next wonder of the tree after the
  Mausoleum of Halicarnassus.

### Added

- Mod groups: tick the mods you play together, type a name under the list and save them as a
  group. The group is a tick above your mods that ticks them all at once, and unticks them
  again, leaving any other ticked group whole. Groups combine, single mods still tick beside
  them, and they work the same for a modpack. A group can be replaced by the mods ticked now,
  or deleted. Suggested by Jarcast.

### Changed

- LuaJIT is ticked by default for new players. Each launcher release now carries the LuaJIT
  engine, built from LuaJIT's source by the release itself, so installing with it downloads
  half a megabyte instead of 1.1 GB of build tools. Players who installed before keep what
  they had chosen. The engine is checked against the 64-bit patch's DLL as well as the game's
  own before it goes in.
- With 64-bit chosen, the patch's three main switches - Bugfixes, Visual additions and Gameplay
  changes - are right under the 64-bit choice, with "All 64-bit options" beside them, so they
  are seen without scrolling. Each one's tip names the extras it turns on. Choosing 64-bit no
  longer opens the full list at the foot of the page, out of sight.
- A downloaded mod taken back to its version before has one button to go forward again,
  "Update", not "Update" and "Revert to version" both, which did the same. When the newest
  version is the one kept from before, Update puts it back without downloading it.

### Fixed

- With the 64-bit patch, "Latest release" waits for the patch: when a Vox Populi release comes
  out before a 64-bit patch for it, the page stays on the newest release the patch has, says
  so under the 64-bit choice, and offers the update once the patch is out. Before, it moved to
  the new release without the patch, and keeping the patch meant picking the older release by
  name - after which nothing said the patch had come.
- A release picked by name, with the 64-bit patch, is told under the 64-bit choice when a
  newer Vox Populi release has the patch, and how to get it.
- With a 64-bit patch in the game that is newer than any made for the chosen Vox Populi
  release - 0.1b8, made for 5.5.1, with the page still set to 5.5 - the button no longer
  offers to "update" the patch to the older one. The line under the 64-bit choice says the
  patch in the game is made for 5.5.1, and how to install the two together.
- On Windows with Intel Iris Xe graphics, the corner ornaments and the frames of the round
  icons no longer show red squares. The graphics driver showed old memory in the fully
  transparent parts of a new picture; the library the launcher draws with now asks for cleared
  memory on Iris Xe (wgpu issue 10651), and nothing drawn changes.
- "Clear stored data" keeps your settings, as it says: they were deleted with the rest and
  written back only at your next change.

## 2.0.0 - 2026-12-10

### Highlights

- **A modpack is built 30 to 50 times faster**: Vox Populi with EUI, 43 civilizations, the
  64-bit patch and five mods of your own took 49 seconds; now 1.5, and under 1 when you build
  it again. The pack is the same, byte for byte.
- **The database check says which of your mods brought a problem**, and names the mod in your
  MODS folder that would fix it.
- **The main button's face is the Mausoleum of Halicarnassus**, the next wonder of the tree
  after the Statue of Zeus.

### Changed

- Building a modpack: both databases are merged in memory, the mods' files are read on every
  core while the merge runs, Vox Populi's merged data is kept for the next build while Vox
  Populi stays the same, the text and the gameplay data are written out side by side, and only
  the files that changed are copied into the game.
- An install no longer asks GitHub again for a Vox Populi release it has downloaded, nor for
  the 64-bit patch's releases the page looked up when it opened: it installs the release the
  page offered. A patch released after that shows up when the page looks again, as a new Vox
  Populi release does.

### Added

- When the database check finds problems, it says which of your mods brought them: "VP Fun
  Rebalance (v 1) writes rows of Resource_YieldChanges for RESOURCE_BEER, ... and nothing in
  the pack adds them to Resources". It also names the mod in your MODS folder that would add what
  is missing, when you have one there but did not pick it.
- A mod with a second folder in MODS that holds a different mod under the same ID and version
  (two builds of one mod) says so under its name, and which one the launcher uses: the game
  cannot tell them apart.

## 1.2.1 - 2026-12-09

### Highlights

- **Modpacks load mods in the game's own order**: a mod that changes another mod is now applied
  after it, as the game's Mods menu does. Before, such a change could be lost in a modpack.
  Checked against the modpack Vox Populi's in-game Modpack Maker builds: the same. Build your
  modpack again to get it.
- **Modpacks load faster**: about 5 seconds sooner to the main menu with 43 civilizations.
- **Multiplayer**: a game in Polish and a game in English now get the same modpack code.
- **The window fits the screen** on Windows, and can be made smaller.

### Added

- "Start the game through Steam" under More options, ticked. Untick it and Play starts the
  game itself instead of asking Steam: several seconds faster, but without Steam's overlay
  (Shift+Tab, F12 screenshots, the game's "Invite friends"), and always in DirectX 11. Steam
  must be open; with Steam closed, Play goes through Steam anyway.
- On Linux, the Proton card recommends Proton 11 or Proton Experimental, the ones the launcher
  is tested with, and says where to pick one in Steam. It warns when no Proton is picked:
  Steam then runs the game's Linux version, which cannot run Vox Populi.
- The launcher's log names every `.modinfo` in the MODS folder that the list of your mods
  leaves out, and why ("it gives no version"), so a mod that does not show up leaves a clue.

### Fixed

- A mod that names another under `<Dependencies>` or `<References>` is applied after it in a
  modpack, as the game applies it. Before, mods went in folder order, and a mod changing a mod
  whose folder sorts after its own had its change overwritten. The mods' UI files and addins
  go in the order the game uses for them, which is a different one: folders by name, a mod's
  addins by their names.
- A modpack starts faster: the game reaches its main menu about 5 seconds sooner with 43
  civilizations. The modpack keeps what the game needs to find its data quickly, which it lost
  before.
- The modpack code no longer depends on the game's language; the language is shown beside it.
- On Windows the window opens whole on the screen, never under the taskbar, and can be dragged
  down to 560 points tall. Before, it could not be made smaller at all.
- Version names under Play keep their own capitals: "Release-5.5", not "RELEASE-5.5".
- A copy of the game run from another folder - a second install, a test copy - no longer
  counts as your game running. After "Force-close" it kept the page on "Closing", then said
  the game was playing.

## 1.2.0 - 2026-12-07

### Highlights

- **See what is in the game** under the main button: the Vox Populi version, 32 or 64-bit,
  the mods in your modpack - and what the button would change, so you know whether to rebuild.
- **Sounds that mods add now play in a modpack**, Vox Populi's own too: the Great Writers'
  quotes, the wonder speeches. Build your modpack again to get them.
- **Multiplayer**: the modpack code says whether the game runs in 32 or 64-bit, since players
  on each desync, and what you send friends is now called what it is, a recipe.
- **Works without internet**: a release downloaded before installs, so you can still add a mod
  to your modpack offline.
- **Mods to download** can be searched, each mod's "What is new" is a click away, and there is
  a new heading, Fun, with Vern's elephant that trumpets when you build a Circus.

### Added

- A warning when Vox Populi or the Community Patch is ticked in the Mods menu while a modpack
  that has it is in the game: started through Mods, it loads twice and new games end at once.
  It says to start with Play here, which unticks it, and to choose Single Player.
- A small "Force-close the game" button under the main button while the game runs, for a
  game that hangs. It only asks: a warning opens, and only its own "Force-close" ends the game.
  The warning says what a forced close can cost: everything since the last save, and a save
  being written at that moment. Tested on a copy of the game: the cache survives it.
  It ends only your own game (and the 64-bit patch's server), never other copies.
- "Clear the game's cache" in More options, while the game is closed.
- Under the main button, whenever something is installed - while the game runs too - what
  is in the game now: the version, 32 or 64-bit, modpack or Mods menu, your mods in the
  modpack, LuaJIT, the 64-bit options you changed - and what the big button would change
  ("'Update to Release-5.5' would change: the version, from Release-5.4.8 to Release-5.5."),
  so you can decide whether to build the modpack again.
- **Mods to download**: "Elephant Sound When Circus Built" by Vern - an elephant trumpets
  when you build a Circus. With Nuclear Gandhi it sits under a new heading, Fun, for the
  silly ones.
- **What is new** beside a mod's **Update** and **Check for update**: the page where its
  authors say what each version changed - a GitHub mod's releases, newest first, or the
  CivFanatics page of a mod kept on Dropbox.
- **Mods to download** can be searched, and each kind of mod folds away. The search is
  forgiving: a plural finds the singular ("promotions" finds the Promotion Tree), initials
  find the words they stand for ("TSL", "IGE"), a mod is found by what it is about ("India"
  finds Nuclear Gandhi), and a typo or a half-typed word still finds it. Each kind - UI,
  Visual, Extension and the rest - folds with a click, and stays folded at the next start.

### Fixed

- A mod whose version is not a whole number - "(7a) VP Events Overhaul" at version 4.1 - was
  missing from the list of your mods, though the game's Mods menu had it. It is listed now, at
  the version the game itself files it under (4).
- Without internet, nothing could be installed, not even one more mod built into your
  modpack: the launcher waited for GitHub to say which release is newest. Now it uses the
  releases downloaded before - they install without GitHub - and the 64-bit patch's releases
  it saw last time. The version list says so ("GitHub cannot be reached, so only the releases
  downloaded before are offered."), with **Try again** for when it is back.
- Sounds that mods add now play in a modpack - Vox Populi's own too: the Great Writers'
  quotes, the wonder speeches, the event-choice sound. A modpack holds them in the game's
  audio files now, where the game looks for them; before, they were silent. Build your
  modpack again to get them.
- A part of a mod that cannot be left out says what needs it, by name ("Lua/New.lua uses
  UNIT_NEW, which this part adds"), instead of "uses what it adds".
- A modpack is never rebuilt under a running game, from a checkout either: the game holds
  the pack's DLL, so on Windows the rebuild stopped halfway, and elsewhere the game went on
  with the old pack. The button says to close the game first.
- Changing a choice no longer makes the page tremble: what it changes glides one way, in
  whole pixels, and everything below moves together. Before, a box's edge jumped by a few
  pixels as a line in it came or went, against the glide, and boxes and their words moved a
  pixel apart.
- Picking a choice that brings a button in above it, or takes one away - another edition
  bringing "Play what is installed" - no longer shakes the page for a moment: what you
  clicked stays where it was from the first frame.
- The frames of the main button turn smoothly forward while an install runs. They jumped
  ahead, turned back and jumped again, because they followed the install's steps, which do
  not come in order; and an install with choices never timed before had no measure. They now
  turn by time, measured by your earlier installs.
- On Linux, launch options that turn on `PROTON_USE_WOW64=1` without the `msimg32.dll` fix
  beside the game, or without its `WINEDLLOVERRIDES`, crash the game at startup. The Proton
  section now says so before the game is started, not only "Not set up", and Set up Proton
  mends it.
- Opening a shared modpack when you already have one of its mods under another folder name
  built a different pack from your copy. The launcher now says which folder to move out.
- The 64-bit patch could be downloaded twice at once, by its options and by an install, and
  the two wrote the same file. The second now waits for the first.
- Install, Uninstall and Play wait while a shared modpack is being opened or shared: a build
  started meanwhile could read its mods half copied.
- Closing the launcher's window while it installed, uninstalled or updated itself stopped
  the work wherever it was, which could leave the game half written. Now the window waits:
  a run that can still be cancelled is cancelled, one that cannot is finished, and then the
  window closes by itself.
- On Linux, **Undo** of the Proton setup lost the `msimg32.dll` that was in the game folder
  before, if **Clear stored data** had been pressed in between. What Undo puts back is now
  kept with the other backups, which clearing leaves alone.
- On Linux, the Proton setup no longer writes over launch options that changed in Steam a
  moment before, as Steam closed: it asks to look at them again.
- A modpack of only your own mods, built before the list of Vox Populi versions had loaded,
  was taken for not installed right after it was built, and could not be shared.
- One of your mods with a database file cut off in the middle of a line (`INSERT INTO Units (`)
  stopped the parts of every mod from being listed. Such a file is now read as far as it goes.
- A modpack with one of your mods using `<InsertOrAbort>` (as the game's own Brave New World
  files do) failed to build, blaming the mod. It is now read as the game reads it.
- After switching from the 64-bit patch to a modpack of only your own mods, the launcher
  could turn the old patch's settings back on at the next start, though the game no longer
  ran the patch: the game then drew no forests and no fog of war, and the page asked to
  apply changes for good.
- A player who installed the newest Vox Populi release was never offered the next one: the
  launcher remembered the release by its name, and reopened as if that release had been
  chosen on purpose. It now remembers that the player follows the newest release, and offers
  "Update to …" beside Play when a newer one is out. A release chosen by name stays put.
- On Windows the launcher draws through Direct3D 12, and no longer through Vulkan: on a laptop
  with an older Intel graphics driver, its Vulkan driver crashed the launcher at every start,
  before the window showed.
- On Windows the launcher no longer opens a console window beside its own. A start that fails
  before the window is up says why in a message box, with where the log is, instead of closing
  without a trace; and the log is written even when nothing else has been, its folder made on
  its first line. Every crash goes into the log with where it happened.
- On Linux, **Linux: set up Proton** stays on the page when the setup cannot be made here -
  Steam's settings not found, or a Documents folder outside Steam's Proton prefix - and says
  why, instead of being hidden.
- A shared modpack opened over a pack of the same choices showed **Play**, or "Update to …"
  over "Play what is installed", with no way to build it: the main button now reads **Build
  the modpack** until the pack in the game has the shared pack's code. Once it has, the note
  saying to press it goes away.
- A modpack with Vox Populi leaves out the Explorer's Map Pack, as Vox Populi does when it is
  played as mods: two players who differ only in owning it now build the same modpack, with
  the same code, and opening a shared modpack no longer names that DLC as a difference. The
  map pack's maps and its reworked map scripts are still there, from Vox Populi.
- On Linux the downloaded launcher would not start on a click, because a browser saves it
  without the permission to run. Each release now also has
  `civ5vp-installer-linux-x86_64.tar.gz`, whose file runs once extracted, and the release
  page and the README say how to start either one.

### Changed

- The list of **Mods to download** now comes from a repository of its own,
  [civ5vp-mods-catalogue](https://github.com/Alpakinator/civ5vp-mods-catalogue), so it can be
  kept by more people than the launcher's author. Older launchers get the same list.
- A new heading in **Mods to download**, Map, with Accurate Earth for VP.
- What **Multiplayer** shares is called what it is, a recipe: **Share this modpack's recipe**
  and **Open a modpack recipe**. It holds how the modpack is built and your own mods; each
  friend's launcher builds the same modpack from it. Recipes saved before open as they did.
- A built modpack opened where a recipe goes is refused at once, and called what it is: "This
  is a built modpack, not a recipe." Before, all of it was unpacked first - hundreds of
  megabytes - to say it had no modpack.txt.
- The modpack code says whether the game runs in 32 or 64-bit ("Modpack code: 7F3A-9C21 ·
  64-bit"): players on each desync, and their codes differ. A friend whose recipe differs in
  that is told so in words, not by the 64-bit patch's file names. A 64-bit patch that switched
  itself off at a start counts as 32-bit, and the code is worked out again when the game
  closes.
- The rays of the big button start at the inner edge of its inner circle once the two circles
  have turned into line, not in its middle: the picture and the words stay clear.
- While the game runs, a ray that the page makes room for - a line that goes as the game
  starts - grows into the new room from where it ended, with its pattern, instead of
  appearing there at once.
- Every text that names a button, section or option quotes it and says what to do with it:
  "press 'Play'", "open 'More options'", "untick 'Compile the DLL myself'", and the game's
  own: "press 'Mods', then 'Next'", "press 'Single Player'". "Play" the button no longer
  reads as playing.
- What used to be said only on hover is now in sight where it matters: why the main
  button is greyed out and what to do (close the game, wait for the lookup, try again under
  More options), that a game in progress may not load after an update, and, while LuaJIT is
  ticked, that some older Lua mods do not work with it.
- With "Community Patch only", 64-bit is locked, and the line under it says why: the 64-bit
  patch is made and tested only for Vox Populi.
- Installed from a checkout, the page notices when a file of it the install reads changes
  afterwards - a mod folder's file edited, added or deleted, or the DLL's sources: "Your
  checkout has changed since it was installed.", and the button offers to install the
  changes. Before, it said the checkout was installed as long as the folder was the same.
- "Local is installed; Your checkout is chosen." and its like now say what is in the game:
  "Another checkout is installed.", "Release-5.4 is installed, not your checkout."
- The chosen one of every row of choices - the Mods menu or a modpack, the editions, 32 or
  64 bits - stands out the same way: a gold rim and short plain rays out from its whole edge,
  fading within half its height, growing out as you choose it. The little gold diamonds the
  plain buttons wore are gone.
- After a click on Play, the button says "Starting…", then "Playing" while the game runs.
- While the game starts, the lines either side of the Play button say what it starts with
  and what to do in the game: "Starting with the modpack · In the game: Single Player", or
  "Starting with 12 mods ticked · In the game: Mods, then Next". While it runs, what it runs
  with. This replaces a line under the button that hid many of the rays.
- Under "Through the Mods menu" and "As a modpack", a line always says what to do in the game.
  The Mods menu is for single player only: the game has no multiplayer there, so multiplayer
  needs a modpack, and the line says so.
  With a modpack: choose Single Player, not Mods, since mods ticked in Mods as well load twice
  and break new games (a player's new games ended on the first turn this way).
- While the game runs, the Play button fades evenly: every part at the same half strength,
  instead of each part going its own darker shade.
- The rays grow out from the very centre of the Play button, across its two rings and on over
  the card, and run back into it; they are drawn over the rings' gold pieces. The rings'
  sections the rays run through are lighter, even at rest.
- The rays round the Play button while the game runs are filled more warmly: strongest at the
  button, fading as they spread. They now run through the button's two rings to its centre,
  fill and pattern alike, as one gradient.
- On Linux the launcher updates itself from the release's `.tar.gz`, taking only the
  program out of it. It still takes the plain file from releases that have no archive.
- One **Mods** section on the card for everything that goes into the game. Vox Populi comes
  first, in a frame of its own: its four editions side by side instead of a dropdown, then 32
  or 64 bits. Then your other mods, then the mods to download, which moved into the card. How
  it all reaches the game (through the Mods menu or as a modpack) sits on the section's
  heading. The main button is now at the top of the card.
- The list of your own mods says, right under its heading, that the mods come from your MODS
  folder and what ticking one does: built into the modpack, or switched on in the game's Mods
  menu at Play. Its heading is "Your mods" in both modes; "In the modpack" read as if every
  listed mod were in it.
- Vox Populi's new names: its repository is now `VoxPopuliTeam/Vox-Populi` (it was
  `LoneGazebo/Community-Patch-DLL`) and its CivFanatics forum is "Vox Populi". The launcher
  downloads from the new address, links to the new pages, and Dev mode asks for your
  "Vox Populi checkout". Nothing is downloaded again: it is the same repository.
- Community Patch on its own is "CP" on the header's tile and in the choice of what to
  install, where it was "CBP", the Community Balance Patch's old name. Under the pointer the
  letters say what they stand for (CP, VP, EUI), and each choice in the open list says what it
  is, in the words of Vox Populi's own README. The first choice reads "Community Patch + Vox
  Populi + Enhanced User Interface".
- On Linux, **Linux: set up Proton** says whether the setup took effect, not only that it is
  in place. While the game runs, the launcher looks at its process: Wine outside the game's 4 GB,
  and the top of them kept free by `msimg32.dll`. It says the setup works only once a run showed
  both, and otherwise which half the game went without and why - the launch options did not
  reach it, its Proton ignored them, or Wine did not load the file. A game that crashes at
  startup, gone within a second, is caught too, and the card says it did. Until the game has
  run with the launcher open, the setup is "not yet seen working".
- A modpack recipe names the DLC of the game it was built in. Opened in a game with other DLC,
  the launcher says which, and that the codes cannot match however often one builds: the pack
  carries the game's database, and every DLC adds to it.
- **Multiplayer** says it plainly: "Modpack code: 7F3A-9C21", "It matches the recipe's code.",
  and after opening a recipe, what was set up and what to press next.

- The main button's two frames rest much further out of line - 79 degrees each, where they
  were 20 - and an install turns them into line as it goes: by the share of the time the same
  install took last time, or step by step the first time. Once it is done they stay in line,
  and Play lights them.

## 1.1.0 - 2026-12-02

### Added

- Choosing 64-bit before the patch is installed says it has optional extras - visual
  additions and gameplay changes, all off - and opens its options, as the patch's own installer
  walks every player through them; **Show the 64-bit options** goes to them.
- **Multiplayer**: your modpack's code - the same code, the same pack, byte for byte - and
  **Share this modpack**, one file with your choices and your own mods in it. A friend opens it
  in the launcher, or drags it onto its window, builds, and gets the same code (ADR-0038).
- **Report a bug**: one click packs what Vox Populi's bug reports ask for - the logs, the
  newest saves and crash files, what is installed, in the template's own words - into one zip
  to attach. A switch turns on the logging the developers ask for. When the game has crashed,
  the page says so under the card, with the report a click away (ADR-0037).
- Mods to download are listed under the kinds the Vox Populi mods forum uses: UI, Visual,
  Custom Civ, Extension, New Feature.
- The list of mods to download is fetched from the installer's repository at start and every
  half hour: a mod added there is offered at once, with no new installer to download. Without
  a connection the last list fetched is offered, or the one the installer came with
  (ADR-0036).
- Two of your mods changing the same value - the same unit's strength, the same building's
  cost - is said after the install, with whose value the game gets in a modpack (ADR-0034).
- Through the Mods menu, ticked mods sharing a file get the same note as in a modpack, and an
  install checks your ticked mods' data the way the game would (ADR-0034).
- Uninstall is offered in the error that asks for it.
- **Remove**, beside each of your mods. On Linux, after a question, its folder goes from the
  MODS folder to the desktop's trash - the trash of the disk the folder is on, where that is
  not the home folder's. On Windows, it shows the folder
  selected in Explorer, to delete there to the Recycle Bin. The installer never deletes a mod
  outright; its own mods are Uninstall's (ADR-0031).
- Three more mods to download: InGame Editor+, UI - Promotion Tree for VP and Nuclear Gandhi
  icons, from their repositories on GitHub.
- **Update the installer**, beside the news of a newer version: one click downloads the new
  version from its release, checks it against what the release recorded, and puts it in the
  place of the one that is running; **Restart the installer** then starts it. Never by itself,
  and no older program file is kept. What the installer says of new versions is asked at the
  start and every half hour, and is one of three things: a newer version whose file is there
  to download; "This is the newest version", in About; or that it could not be asked, in
  About, with "Ask again" (ADR-0030).
- "Mods to download", under the links: a short list of well-made mods for Vox Populi - More
  Wonders, Enlightenment Era, Unit Scaling and Formation to begin with - that the installer
  downloads from where their authors keep them and puts in your MODS folder, where each is
  listed with your mods to tick, and goes into a modpack like any other. A mod downloaded this
  way has **Update** beside its name: the newest version takes the place of the one there,
  which is kept, and the installer then says what that means for your saved games - nothing,
  for a mod that does not affect them; that saves made with the old version will not load, when
  the version changed. **Revert** puts the version before back. A mod you put in MODS yourself
  is never replaced (ADR-0028). Misc Tweaks for VP joins the list, from its author's GitHub.
  **Update** shows only when the author has a newer version: for a mod kept on GitHub the
  installer asks, without downloading anything, at the start and every half hour. A mod kept
  on Dropbox, which does not say, has **Check for update** instead, which downloads it to
  see. From GitHub a mod is taken at its latest release; at its newest tag when it has no
  releases; and at the head of its repository only when it has neither.
- **Parts** of a mod: a mod made of several database files - Misc Tweaks for VP is eighteen -
  has "Parts" beside its name, and under it a tick for each file. Untick what you do not want,
  as you would delete the file by hand; the installer takes its line out of the mod's
  .modinfo and keeps the files, and ticking it again puts the mod back exactly as it was. A
  part can be left out when nothing else in the mod uses what it adds: one that another part
  uses takes that part with it, and one the mod's Lua needs stays. Worked out from the mod's
  files, the same way for every mod (ADR-0029).
- A compile says which compiler and which C++ it is, among the steps of the run: "The compiler is
  Clang 18.1.8, building as C++14." for the DLL of Vox Populi, Clang 19.1.7 for the 64-bit one.

- "Reset to defaults" under the 64-bit patch's options: every option back to what the
  release of the patch ships it with.
- For mod developers: "Compare the game's cache with the start before". The game builds
  Civ5CoreDatabase.db and Civ5DebugDatabase.db at every start; the installer notes what each
  start left, and this says whether the last start built the same two as the one before -
  byte for byte, or the same data in another layout - and names the tables that differ. Off
  until the game has started twice since the last install.

### Removed

- The Vox Populi intro: the option, its download and its files. A game that has it gets
  Brave New World's own movie back at the next install or Uninstall (ADR-0032).

### Fixed

- A modpack build stopped by a database file says whose file it was. One of Vox Populi's own -
  as `WorkerPlanner.sql` was for a player on 1.0.0 - no longer says to remove "that mod": it says
  it is not one of yours, and hovering the message shows the steps that take a new copy of the
  game's data the pack is built on.
- A 43-civ modpack offers 43 civilizations: Advanced Setup no longer stops at 22 players,
  and map scripts no longer take civs 23 to 43 for city states. A pack now holds what the
  game's DLL does to the data when it loads - its constants, its renumbered IDs - which Lua had
  read from the pack before the DLL ran (ADR-0035).
- The button says Play the moment an install or a modpack build finishes, not what it said
  before it for up to two seconds.
- On Linux, the main button turned back for a moment just after Play, as if the game had
  closed, and then on again. Steam runs the game's install scripts first - the small Steam
  window - and the installer took their end for the game's. They are told apart now.
- "64-bit patch options" took most of a second to open, and several under load: the options
  are read out of the patch installer's compiled script, and the search for its text decoded up
  to 200 KB at every one of its 440,000 bytes before looking at the first character. It now
  gives up at the first character that is no text: 600 ms down to 7, the whole read under a
  fifth of a second.
- The rays of the card and their tracery ran over the fans in the card's top corners. The fans
  lie over them now.
- Unpacking the compiler took over two minutes of a first "Compile the DLL myself" - the
  second longest step after the link. Its archive is decoded on up to eight threads now: 130
  seconds down to 14 on a ten-thread machine, for the same files and, from them, the same DLL
  byte for byte. Where the rest of a first install goes was measured with it
  (`crates/installer/tests/install_time.rs`): the downloads, at the speed of the line - several
  connections at once are no faster - and for 64-bit the one link of the patch's DLL, four
  minutes, which is the patch's to set.
- The page stuttered as it scrolled, worst on Windows. Every two or three seconds it listed
  the machine's processes (is the game running, is Steam) and walked the whole MODS folder and
  the modpack, a question to the disk for every file, on the thread that draws: 20 to 100 ms
  at a time on a fast Linux machine, several times that on Windows. All of that is now read
  on threads of their own, the walk asks once a folder and not once a file, and what the
  page asked the disk at every frame it asks four times a second. Measured over a real game
  for ten seconds: the slowest frame went from 98 ms to under 5, and an ordinary one from 1.9
  ms to 0.9.
- The geometry of the card's rays was worked out at every frame while no rays were shown.

### Changed

- The main button's face is Stonehenge, the next wonder of the tree after the Pyramids.
- "What to install" lists Vox Populi with EUI first - still the choice made for you - then
  Vox Populi, then the Community Patch alone, then only your own mods.
- The program's icon is the top bar's hex with VP on it, in place of the old VP logo: the
  window, the Windows program and its shortcut, and the Linux menu entry, which is given the
  new icon at the next start.
- A new release of Vox Populi or of the 64-bit patch no longer takes the big button: it
  still reads **Play** and starts what is installed, and **Update to …** is the smaller button
  under it. The big button installs only what you changed on the page.
- Same-named database files (`.sql`, `.xml` of game data) are no longer noted as a clash:
  each mod's runs (ADR-0034).
- The program is called **Vox Populi Launcher** now (it was Civ 5 VP Installer). An app-menu
  entry or Start-menu shortcut of the old name is renamed at start, and updates, downloads
  and the data folder are unchanged (ADR-0033).
- The top bar: the tile is a large hexagon whose two upright sides are as tall as the band
  between the bar's two lines, so the lines run into its corners and its sloping sides carry
  them on, up over the band and down under it - one gold line, the same two rows of it all
  the way round. Its letters are half as large again, and "CIVILIZATION 5" and "INSTALLER"
  are in the headings' gold and glow.
- The links to Vox Populi's and the 64-bit patch's repositories and to the Discord are in the
  top bar, right of the wordmark, and no longer under the card, and before them a new one: Vox
  Populi's forum on CivFanatics - the forum, the Discord, Vox Populi's repository, the 64-bit
  patch's. The installer's version is at the bar's left end. Where the
  bar has not the room for all four, the row scrolls sideways:
  by the wheel, by dragging it, or by its knob, which rides the bar's lower gold line.
- What scrolls under the top bar goes under at its lower line: the strip of the painting that
  showed between the line and the page while scrolling is gone.
- About and licences opens with the installer's own repository, as a card like the top bar's
  links, in place of the small "Source code and releases on GitHub" line.
- The steps of a run are part of the card now, under the bar, and folded until asked for:
  "Details", at the right end of the row with "Installing…" and Cancel, and under the result
  afterwards. The Activity section at the foot of the page is gone. What Set up Proton, the
  menu entry and Clear stored data did is said in their own sections only.
- Compiling the 64-bit DLL looks for the build tools of the patch in a second place when the
  release's own tag does not hold them: the tag `export/x64-...` that the release's manifest
  leads to. 0.1b5h3 keeps them there, and now compiles. When neither tag holds them, the result
  says which tag is missing, where it used to say the source could not be unpacked.

## 1.0.0 - 2026-11-30

### Added

- **Play.** Once something is installed the main button starts the game, and stays off
  while the game is running. Nothing is installed or uninstalled under a running game.
- **Cancel**, under the bar while an install runs. It stops the download, the compile or the
  modpack build at once, and your game is unchanged: nothing is written to the game before
  all of that is done. What was already downloaded is kept for the next time. Once the files
  are going into the game - a few seconds - it can no longer be cancelled.
- **Your mods, ticked from the installer.** The page lists the mods in your MODS folder; the
  ones you tick are ticked in the Mods menu of the game at Play, with what they need. What
  you tick or untick in the game is taken over at the next start of the installer. Clearing
  the cache of the game never unticks anything here. A mod that cannot run with what is
  installed says why, and its tooltip says what the Mods menu would.
- **Open the MODS folder**, beside the list, and links to the mods on CivFanatics (the Vox
  Populi section, or all of Civilization V with "Neither"), to Vox Populi and the 64-bit patch
  on GitHub, and to the Vox Populi Discord.
- **The 64-bit patch** (VP64), as a choice beside 32-bit wherever a release of it exists for
  the chosen Vox Populi version. It runs the game logic and draws the map in a separate 64-bit
  program: long games stop running out of memory and turns are quicker. It is a beta by
  separate developers and not part of Vox Populi, so 32-bit is pre-selected, and a settings
  file from an older installer stays on 32-bit. Its options are on the page, also before it
  is installed. Uninstall, or an install without it, switches it off first.
- **Compile the DLL myself, with 64-bit**: the 64-bit DLL is compiled from the source of the
  patch, with the compiler of the patch (LLVM 19.1.7) and the optimisation profile its release
  publishes, which makes it as fast as the DLL of the release (measured on the same seeded
  game). The first build downloads about 1.6 GB of build tools (0.8 GB on Windows). If the
  DLL cannot be compiled - the patch has not published its source or build tools, or the
  compile fails - the DLL of the release is installed and the result says why.
- **As a modpack**, a choice on the card beside "Through the Mods menu", with its folder a
  click away. "Neither" builds a modpack of only your own mods. Another modpack already in the
  DLC folder of the game is said on the card.
- **Linux: set up Proton.** One button writes the two launch options the game needs to keep
  its 4 GB to itself and puts a small `msimg32.dll` beside the game; Undo takes both out. The
  page says what each does and what the setup gains, and warns when the game last ran under
  a Proton older than 10, which ignores the setup.
- **Add to the app menu** (Linux) / **Add to the Start menu** (Windows), under More options
  and offered on a first run: the installer keeps a copy of itself in its data folder and puts
  that in your menu, so the file you downloaded can go once you have seen the new entry work.
  A newer installer you run later replaces the kept copy. **Remove** takes both out. On the
  first run, "Nah" puts the offer away for good.
- **Check this checkout**, in Dev mode: the data check of the game (what
  `ValidateGameDatabase` would report) and each `.modinfo` against its `.civ5proj`, without
  installing. An install from a checkout shows the same findings under its result.
- **About and licences**, at the foot of the page: the installer's licence, what it installs
  and under which licence, and the licences of the libraries it is built from. A first run
  opens with three sentences on what the installer is and what it changes. There is no
  agreement to accept; the one question asked is before the first download of build tools,
  since Microsoft's come under Microsoft's terms.
- The main button is a medallion with this release's wonder on its face - the Pyramids - read
  from your own copy of the game, so a face with the painting on it also shows the game folder
  was found. Its two frames turn into line when Play starts the game.

### Fixed

- The LuaJIT engine is rebuilt once after each installer update instead of reused, so an
  engine an older installer built differently can never stay in place. About a minute, once.

- Old versions install. Upstream packaged its releases three ways over the years, and the
  installer only knew today's: 1.0 to 1.4.6 failed with "missing the (1) Community Patch
  folder", and Vox Populi from any release before 4.9 failed on VPUI or Squads. Each now
  installs what its own installer did:
  - 1.x: the eight mods of the day - City-State Diplomacy, Civ IV Diplomatic Features, More
    Luxuries and the rest - with a `.modinfo` written as ModBuddy would have, where 1.0 to
    1.1.4 never committed one;
  - 2.0 to 4.8.1: VPUI and EUI from where those releases kept them, and the Promotion mods
    while they were separate.

  1.3.1 and 1.3.2 install with 1.3's DLL, which is theirs: no game code changed in between.
  1.0.1, 1.0.3, 1.1, 1.1.1 and 1.1.2 are no longer listed: the DLL they were released with was
  never committed, so the installer has none to give them. 1.0 to 1.1 never committed EUI's three package files, so the installer adds them; without
  them EUI's art fails to load. 43 Civs is not offered for 1.x, and versions before 2.6 can't be compiled, only installed
  with the DLL they ship. A failed compile with "Compile the DLL myself" ticked now says when
  unticking it would work.
- Installing removes every mod an old official install left behind, as upstream's own
  installer does: the old City-State Diplomacy, More Luxuries, Promotion Icons, Community
  Balance Overhaul folders and the like no longer stay active beside a newer Vox Populi.

### Changed

- **One page, in the look of the Vox Populi Civilopedia.** One card holds what to install,
  how, the main button and the mod list; versions, options, storage and Dev mode fold away
  under it. The typeface is Populi, the checks are round, and tooltips show at once. When Play
  starts the game, rays grow out of the main button with gold lines drawn over them and over
  the button; they run back when the game closes.
- The installer is about half the size: 27 MB on Linux instead of 50, and smaller by more
  still on Windows, which carried the larger intro. Whole-program optimisation for the
  published builds, no symbol table on Linux, one HTTP client instead of two (git now runs
  on the one every other download uses), and the Vox Populi intro moved out of the binary.
- The Vox Populi intro is downloaded when "Swap the intro" is ticked, once per machine, from
  this project's repository at a pinned commit and checked by SHA-256; putting the original
  back never needs the internet.
- Setting up the build tools takes half the time - 3 min 9 s instead of 7 min 5 s, measured
  back to back: the Windows SDK's pieces download four at a time instead of one after
  another, while the compiler downloads alongside, and each is unpacked as soon as it has
  arrived. The activity log says how long each download took.
- Compiling the DLL is faster: the biggest sources start first, the link uses every thread,
  and lld keeps its ThinLTO work between builds. A full build took 1:50 instead of 2:08
  (5.4.8.177); a rebuild after a few edited sources in Dev mode links in a second instead of a
  minute.

### Fixed

- The Windows build no longer needs the Visual C++ runtime installed: it links it in. Before,
  a Windows without the Visual C++ 2015+ redistributable could not start the installer.

## 0.1.11 - 2026-11-19

### Added

- Community Patch and Vox Populi mods get what their `.civ5proj` lists but their `.modinfo`
  forgot - a database update, a UI entry point, a file - written in as ModBuddy's build would
  have. Upstream's `.modinfo` files sometimes fall behind the project: on some commits a
  modpack failed to build for it, and today's `master` misses `GamecoreInit.lua` and two icon
  atlases. Only additions, nothing changed or removed, and your own checkout in Dev mode is
  never written to.

### Changed

- The installer looks like part of Civilization V, in the Vox Populi Civilopedia's style:
  see-through navy panels over the game's main-menu painting, gold rims lit from above, the
  Wonder popup's corner fans, hex radio buttons. The painting and the fans are read from your
  own game at runtime; nothing of the game's is shipped.
- "What to install" is a dropdown of cards, as in the Civilopedia's search: each with an
  emblem (CBP, VP, VP over EUI, MOD) on the glass of the game's round buttons, in its icon
  ring. The header's hex tile wears the same emblem.
- Section headings have no glow and are a little larger; other text is a touch dimmer, so they
  stand apart.

### Fixed

- Modpack: a mod whose `.modinfo` lists files it doesn't have is no longer refused. The game
  skips those files, and so does the modpack now, naming them in the log. This refused
  Enlightenment Era, Semper Fidelis and Hokath's Proposals, among others. Dev mode no longer
  stops on such files either.

## 0.1.10 - 2026-11-02

### Fixed

- Modpack: values in a mod's XML are now stored exactly as the game stores them when it
  activates the mod, checked against the game's own loader. `NULL` and empty values mean no
  value, `true`/`false` become 1/0 on any column, and text between tags loses its outer
  spaces and keeps its line endings. Before, a `default="NULL"` column held the text "NULL"
  during the build and SQL testing it gave the wrong answer: Vox Populi's Scientific
  Revolution policy got Great Person rate rows for Generals, Admirals and Prophets it should
  not have. 277 text strings were also off, and 21 landmarks had `True` where the game has 1.

## 0.1.9 - 2026-11-02

### Added

- **A modpack of only your own mods**: "Neither - only your own mods, as a modpack" builds a
  modpack from the mods you tick in your MODS folder, with neither Community Patch nor Vox
  Populi. Nothing is downloaded or compiled for it. "Install from" and the Vox Populi intro are
  greyed out while it is selected, and an intro already swapped in goes back.
  Picking it switches the install to a modpack.
- Modpack: with Neither selected, a mod that brings its own `CvGameCore_Expansion2.dll` can be
  baked in, one at a time: ticking it greys out the others that have one, and the file goes into
  the pack with the mod. Whether the game really loads a DLL from there for such a mod has not
  been tried in game yet. Without one, the game runs its own DLL. Beside Community Patch or Vox
  Populi these mods stay refused.

### Changed

- Modpack: ticked mods that carry a file of the same name get a note saying which copy wins,
  in the list and in the log. It is only a note: mods often replace files on purpose, so
  nothing is unticked and the build goes ahead.
- LuaJIT in a modpack with Community Patch or Vox Populi now carries a note under the
  checkbox. That setup has caused Lua errors, such as the tech panel not loading, and the cause
  is not known. If you see them, untick LuaJIT and install again.
- The header's hex tile names what you are installing, and changes the moment you choose:
  "VP" for Vox Populi, "CBP" for Community Patch alone, "MOD" for a pack of your own mods.

### Fixed

- Modpack: minimap overlays and map-generation hooks (`MiniMapOverlayAddin`,
  `PreMapGenScript`) can be baked in whenever something in the pack brings the file they plug
  into - the Community Patch, or another mod you tick. They were refused unless they carried
  that file themselves. The list follows your ticks: untick the mod a hook needs and the hook
  is unticked and listed among the mods that cannot be baked in, with the missing file named.
- Modpack: a UI addin hooked into a plain UI file - the game's own, in a pack of only your own
  mods, or a mod's copy of one - now gets a line that loads it, not a list entry nothing reads.
  Packs with the Community Patch's own UI files are unchanged.
- Modpack: a `MiniMapPanel.lua` or `MapGenerator.lua` counts as somewhere to hook into only if
  it really takes hooks, not because of its name.
- Modpack: a mod that depends on another can no longer be ticked without it. A mod made for
  Vox Populi could be baked into a pack that did not have Vox Populi; it is now refused with
  what is missing, for instance "It needs Vox Populi", until the selection holds it. Your own
  ticked mods count, and so do the managed mods your choices install.
- Modpack: game data changed by a mod other than the Community Patch is no longer saved as
  the clean copy every later modpack is built from. Mods would otherwise be applied twice,
  without any error. If you see this after an update, start the game once without mods.
- Modpack: mods the game would refuse to run together can no longer go into one pack. The game
  enforces a mod's `<Blocks>` in its Mods menu, and a pack activates nothing, so nothing did.
  Ticking one greys the other out with the reason, and unticking brings it back. A block
  involving a mod your choices install always goes against your own mod.
- Windows: compiled builds failed to link, because the `/DEF` path was split on the spaces in
  the installer's data folder (issue #1). Releases were unaffected.

## 0.1.8 - 2026-10-22

### Added

- **"Swap the intro for the Vox Populi one"**: replaces Brave New World's opening movie with a
  short Vox Populi intro ending on the Civilization V logo, in either install mode. Your
  original movie is saved, and put back if you clear the box or uninstall. The game's own
  setting for skipping the intro is left alone.

### Fixed

- Modpack: map scripts that only Vox Populi or a baked-in mod brings - Communitu, Continental
  Drift, Tectonic - are listed in game setup again, with their proper names. They go to
  `Documents/…/Maps/VP_MODPACK`, the names they look up to `Text/VP_MODPACK_MapScripts.xml`;
  both are removed with the Modpack.
- Modpack: a mod with its own map scripts (Tectonic) can be baked in.
- Modpack: building a pack with Giant Earth no longer stops at `DeleteMissingReferences`.
- Modpack: your own mods unpacked one folder deep (`Trade_Scanner_v25/Trade Scanner (v 25)/`)
  are offered for baking in - the game finds them, so the installer does too.
- Modpack: only mods the pack can carry whole can be ticked. One whose setup screen only the
  Mods menu can reach, that names a file it does not have, or that brings its own game DLL
  is listed greyed out after the others, with the reason under it, so a ticked mod is always
  entirely in your Modpack. A ticked mod that has changed since stops the install, with the
  reason, before the game is touched.
- Linux: the Vox Populi intro plays under Proton instead of colour bars. The Linux build
  writes it as WebM under the game's file name; Windows keeps the WMV.
- Buttons no longer shrink by a pixel a side, and move their label, when the pointer is over
  them or presses them.
- The activity log no longer says "Building the DLL" when nothing is compiled. The DLL's
  stage is "Preparing the DLL" - a Release's DLL is taken as shipped - and assembling a
  Modpack is "Building the modpack".

### Changed

- A new header: "VP" in a hex tile at the centre of the window, between two plates reading
  "Civilization 5" and "Installer", with the rule running out from their points.
- Radio buttons are hex tiles, the way the game's map tiles stand.
- Every frame is a single lit gold rim after Civilization V's own, instead of a double line,
  all lit from the top-left: panels and buttons are raised, text boxes, checkboxes, radio
  hexes and the progress bar sunken. The divider is a groove, the progress fill has a bevel,
  and dropdown and browser shadows fall down and to the right.

## 0.1.7 - 2026-10-16

### Added

- A clock beside "Installing…" counts how long the install has run, and the DLL's link step
  says up front that it can take minutes with nothing to report - so a long quiet step no
  longer looks like a hang.
- Every line of the log ("Open log") starts with a readable UTC time, to the millisecond,
  instead of seconds since 1970 - so a bug report shows when each step happened.

### Fixed

- **The installer's window could freeze for good part-way through an install** on a laptop with
  two graphics chips. It drew on the discrete GPU, which powers down whenever the window stops
  drawing; when that GPU failed to wake, the window kept showing its last frame while the
  install carried on unseen behind it. The installer now draws on the GPU that drives the
  screen.
- **The installer kept a whole CPU core busy** while it installed, and on Linux whenever its
  window sat on a workspace you were not looking at - even with nothing to do. It now uses next
  to none: it looks for progress ten times a second instead of redrawing every frame, and
  egui 0.36.2 no longer busy-waits for a hidden window.
- **With LuaJIT on, a new game could start with no civilizations and end at once in defeat.**
  The map script died part-way on a missing `Map`, `YieldTypes` or `DirectionTypes`. Vox
  Populi's Lua setup code drops the first game API field it is handed, and which field comes
  first depends on table order, which Lua leaves unspecified. The game's own Lua always hands
  over the same harmless field, but LuaJIT 2.1 shuffles that order on every launch. The LuaJIT
  the installer builds now orders string keys as the game's Lua does in tables filled one key
  at a time, as the game's API tables are - measured against the game's own engine. Tables
  written out whole in a constructor still often differ. Install again with LuaJIT ticked to
  get the fixed engine.
- Modpack assembly ignores commented-out manifest actions and actions outside
  `OnModActivated`, and excludes commented-out UI entry points.
- UI overrides use consistent filenames on Linux so differently cased source names
  receive the correct addin hooks without leaving duplicate files in the Modpack.
- Localization dumps find language tables regardless of ASCII capitalization.
- Invalid or duplicate extra-mod folder names are rejected before assembly, avoiding
  paths outside staging and repeated database updates.
- Non-XML asset names containing multibyte characters no longer crash Modpack assembly.
- **A DLL built from a Local Repo names the commit it was built from** in the game's logs and
  crash reports, the way upstream's own build does: `Release-5.4.7-3-gd4ff625ef Dirty
  Installer`. Before, it said `Local`, or worse, whatever an earlier build had left in the
  checkout's `commit_id.inc`, which could name a commit weeks old. The checkout is only read,
  never written.

## 0.1.6 - 2026-09-15

### Fixed

- **Distributed Modpacks could show raw text keys for loading tips and EUI options.**
  Modpack builds now merge the selected Version's `VPUI_tips_en_us.xml` into their
  localization dump, including when reusing a saved base from an older install.
  Rebuild and redistribute affected packs to include the missing text.
  See [upstream issue #13364](https://github.com/LoneGazebo/Community-Patch-DLL/issues/13364).

## 0.1.5 - 2026-08-25

### Fixed

- **Your original Lua engine could be overwritten in the backup by LuaJIT itself**, so
  restoring would have handed back the wrong file. The installer now refuses to save a
  replacement as an original, and throws away a bad backup if it finds one.

- **"Clear stored data" deleted the backups folder**, which held the only copy of your
  original engine. It is kept now.

- **The DLL is built with inlining for the first time.** A mistake in how the installer passed
  the compiler its headers had made every inlined build crash while loading the mod. It passed
  Microsoft's include directories with `-external:I`, which put them ahead of clang's own and
  hid the `vadefs.h` correction clang ships to make `va_start` survive inlining. `/imsvc` puts
  them where they belong. See `compiler_args` in `flags.rs` for the full account.

### Changed

- **AI turns are about 40% faster.** On a 43-civ save the AI phase went from 138 s to 81 s,
  and the whole load-and-turn cycle from 194 s to 133 s. That comes from inlining and
  link-time optimisation - both of which upstream already used and this installer did not.

  Against the official 5.4.5 release DLL, on the same save and the same 43-civ variant, the AI
  phase is roughly 10% faster. One machine, one save; the source differs only by four
  accessors off the hot path, so it is a compilation difference rather than a code one, but it
  is not attributed to a particular flag.

  The twelve optimisation flags 0.1.4 measured are gone. Re-measured with inlining on, they
  were worth nothing beyond upstream's own `/Ox /Ob2`, and `-msse3` restores the SSE3 floor
  0.1.4 had raised - 98.02% of Steam hardware against 97.88%.

- **The build always says which compiler flags it used**, instead of only speaking up when
  `dll-flags.txt` overrides something. Silence used to mean "the defaults", which only helped
  people who already knew that.

- **`Browse` is now `Choose`.** It sat beside `Open` and the two read as the same offer;
  `Choose` says what happens to the box.

- **The Activity log keeps the mouse wheel.** Reaching either end no longer scrolls the page
  behind it.

- **The wheel works over the page's left margin.** That strip sat outside the scrolling area,
  so scrolling there did nothing and the page only responded over its content or the bar.

### Added

- **Replace the main menu music with silence.** A checkbox; your file is restored when you
  untick it or uninstall.

- **A note beside the version picker** when the version you are switching to will not load
  your saves. Vox Populi breaks save compatibility whenever the first or second number
  changes, so 5.4.4 to 5.4.5 is safe and 5.4.5 to 5.5.0 is not. It says so and nothing else -
  no dialog, no click.

- **The MODS folder is re-listed while the modpack's mod list is on screen**, every three
  seconds. Before, it was read at startup and when a folder path changed, and nowhere else: a
  mod added while the installer was open never appeared, and one deleted stayed on screen and
  stayed ticked - which then failed the modpack build on a folder that was no longer there.

- **Dev mode shows which branch your checkout is on.**

- **An `[after-predefs]` heading in `dll-flags.txt`**, the only place a `/U` can switch a
  predef off. Written anywhere else it was accepted, echoed back, and silently undone by the
  `/D` that followed.

## 0.1.4 - 2026-08-21

### Added

- **An `Open` button beside each folder box.** It opens that folder in your computer's own
  file manager, so you can drag files in, copy something out, or step down into the MODS
  folder - none of which the installer's own browser does, because it only picks a path. It is
  greyed out until the box names a folder that is really there. On Linux this saves retyping a
  path nine levels inside a Proton prefix.
- **A maintainer's `dll-flags.txt`, beside the installer executable.** It replaces the
  optimisation flags the DLL is compiled with, and nothing else, so a run measures the flags
  rather than a different build. Whitespace separates flags, `#` starts a comment, and a line
  reading `[linker]` sends what follows to the linker instead of the compiler. The installer
  says which flags it read before it builds, refuses to build on a flag the compiler would
  have ignored, and treats the flags as part of what identifies a build - so changing them
  rebuilds, and removing the file rebuilds back to the default. Not shown in the window: it is
  for measuring, and players get one default that has been measured for them.
- **A `Browse` button beside each of the three folder boxes.** If the installer did not find
  your game, or found the wrong copy of it, you can now click through to the folder instead of
  having to type or paste its path. The browser is drawn inside the installer window, so it
  works the same on every machine and needs nothing installed.
- **The browser opens near the answer rather than at the top of the disk.** It starts at
  whatever is in the box if that folder is there; failing that, at whatever the installer can
  detect, which it also fills in for you - so cancelling still leaves you better off than you
  started. For the Documents folder there is one more step: if nothing can be detected, it
  works out where the folder would be relative to the game folder you named and opens as deep
  into that as the folders actually go. On Linux that matters, because the Documents folder
  sits nine levels inside a Proton prefix.

### Changed

- **The DLL is compiled about 30% faster.** Turn times with many AI players are the part
  people feel, and that is what was measured - the same save, the same number of turns, one
  flag at a time, against the real game. The flags the build had inherited were chosen for
  size; the new ones are chosen for speed. Nothing about *why* the old ones were cautious has
  changed: the one setting that crashes the game is still switched off, and was confirmed to
  crash in three separate forms before anything else was touched.
- **The compiled DLL now needs SSE4.2, a 2008 instruction set.** It needed SSE3 (2004) before.
  Steam's July 2026 survey puts those at 97.88% and 98.02% of players, so this asks for
  fourteen-hundredths of a percentage point more than it already did, and the compiler can use
  twenty years of newer instructions in return. A wider target was tested and measured no
  faster, so it was not taken - it would have cost nearly three points for nothing. This only
  affects people who compile: installing a release deploys the DLL the release ships.
- **Multiplayer arithmetic is pinned down explicitly.** Letting the compiler use newer
  instructions also lets it fuse a multiply and an add into one instruction, which rounds
  differently. That is how multiplayer games drift apart and saves stop agreeing, so it is now
  switched off by name rather than by accident. If you play multiplayer, everyone should still
  be running the same DLL - which is what installing a release gives you.
- **The MODS, Text and DLC lines are shortened to one line each.** A Proton path is nine
  levels deep, so all three used to wrap, and the wrap landed in the middle of a folder name -
  three facts took six lines and read as damage. They now show the two ends that matter,
  `/home/you/…/Sid Meier's Civilization 5/MODS`, with the whole path on hover and in what a
  screen reader announces.
- **Radio buttons are diamonds.** They were the last round things left in a window where every
  other corner is square or cut at 45°.
- **Nothing in the window is rounded any more.** Buttons, the path boxes and the version box
  now have their corners cut at 45°, the same angle the panels around them have always had;
  checkboxes and everything else are square. The one part still drawn as plain rectangles is
  the file browser, which comes from a library and offers no way to cut them.
- **Installing an official release no longer builds anything, or downloads the build tools.**
  Vox Populi's releases carry the mod DLL they were built from - both the ordinary one and the
  43-civ one - so the installer now deploys that file instead of spending a first run
  downloading about 1.1 GB of Windows SDK and clang to reproduce it. A first install of a
  release is now a download of the mod files and nothing else. The build tools are fetched the
  first time something actually has to be compiled: an unofficial version, a branch or commit
  typed in by hand, your own checkout, or the LuaJIT engine.
- **Which releases get that is checked, not assumed.** Before deploying a checked-in DLL the
  installer asks the repository whether the version being installed is the one that last
  changed that file. That is true at a release and false one commit later, so an unofficial
  build a day after a release is still compiled - its DLL is older than the sources beside it -
  and a release tag typed into the custom-ref box gets the same treatment as picking it from
  the list. A release that ships no DLL for what you asked for is built rather than refused.
- **The unofficial-versions list now reaches back a release further.** It listed only the
  changes made *since* the newest release - so right after a release it was empty, and the
  changes that release had just shipped, which are exactly the ones people go looking for,
  were nowhere. It now starts at the release before last: `5.4.3.01…` are the changes that
  became `Release-5.4.4`, `5.4.4.01…` the ones since. Release commits themselves stay out of
  the list; they are offered as releases.
- **The version box never says "latest development version" any more.** It was not a version
  the picker offers - the unofficial-versions list names that same commit for what it is - but
  it could still end up *shown* as your selection, with no row in the list to change it back
  to. A settings file that still names it now opens on the newest release, which is also what
  a first run has always started from.
- **"Latest release - Release-5.4.4" now reads "Latest Release-5.4.4", and the newest release
  only ever goes by that name.** Picking it wrote its tag down, and the next run restored it as
  a plain `Release-5.4.4` - so the same install appeared under two names at once, one in the
  closed box and the other in the list below it. Whichever way you got there, the newest
  release now reads "Latest", and there is one row for it.
- **"Compile the DLL myself" is offered wherever a release would supply one.** It is off by
  default and costs the build-tools download, which the sentence by the Install button says
  again the moment you tick it.

## 0.1.3

### Changed

- **The first install downloads 102 MB of the Windows SDK instead of 1.4 GB.** The build needs
  eleven files out of that disc image - the rest is samples, documentation, debuggers and the
  64-bit halves, none of which is ever used. Each of the eleven is now fetched on its own,
  checked against its own checksum, so a first install pulls about 1.1 GB in total rather than
  2.4 GB, and the slowest part of it - the archive server that holds the SDK - is asked for a
  fourteenth of what it used to be.
- **The LuaJIT engine is built once, not once per install.** Nothing about it depends on which
  Vox Populi version you install, so installing a new one reused the engine already built
  instead of spending a minute rebuilding an identical file. It is rebuilt when something it is
  actually made of changes - the pinned LuaJIT source or the build tools.
- **Upgrading reclaims about 1.4 GB of disk.** If an earlier installer left the whole SDK
  image behind, this one takes the eleven files it needs out of it - off your own disk,
  downloading nothing - and then deletes the image. The remains of a failed image download go
  too: they were a resumable download of a file nothing asks for any more. This happens on the
  next install even if nothing needs building, and the Activity log says how much came back.

### Fixed

- **The LuaJIT engine no longer breaks the top panel's resource icons.** With the engine turned
  on, the strategic resources across the top of the screen showed horses and nothing else -
  iron, coal, oil, aluminium, uranium and paper all vanished. Vox Populi builds that row with
  `table.insert` at each resource's own priority, which depends on how the engine measures a
  table with a gap in it; Lua 5.1 and LuaJIT answer that differently, and LuaJIT's answer left a
  gap that stopped the row after the first icon. The engine is now built to answer the way the
  game's own Lua does, so the row is identical either way.
- **A dropped connection no longer ends the SDK download.** The Windows SDK image comes from
  the Wayback Machine, which drops ranged requests routinely; one drop used to abandon the
  whole 1.4 GB download and hand the player a failure. Each piece is now asked for again with
  a widening pause, the download as a whole is picked up twice more after that, and every
  request carries a deadline - before this, a wedged connection could hold one of the four
  download threads open indefinitely. Pieces are 8 MB rather than 32 MB, so a failure costs
  seconds, and the progress lines name the transfer rate.
- **A failed install no longer signs off with "Finished".** The last line of the Activity log
  read "Finished in 4 min 50 s" whatever had happened, which read as success even though the
  failure was on screen above it. A run that did not finish now says it stopped.
- **A download that ends early is treated as interrupted, not as complete.** On the fallback
  single-connection path a truncated response was hashed as if it were the whole file, which
  discarded every byte that had arrived. It is now resumed from.

## 0.1.2

### Added

- **The LuaJIT engine, opt-in.** A new checkbox replaces the game's Lua engine
  (`lua51_Win32.dll`) with LuaJIT 2.1, built from source by the same toolchain that builds
  the mod's DLL. Map generation and interface scripts get faster; AI turn times do not
  change, because those are the mod's C++ code and no Lua engine touches them. Your original
  engine is saved before the first replacement and put back when you clear the box or
  uninstall. Some older Lua mods do not work under it. See
  [ADR-0006](docs/adr/0006-replaced-files-and-the-luajit-engine.md).

### Fixed

- **Clearing the LuaJIT checkbox now restores the game's own engine.** Previously the choice
  was one-way: turning it on replaced the engine, turning it off did nothing, and the only
  route back was uninstalling everything. The restore is driven by the saved original rather
  than by the remembered settings, so it works even if an older installer rewrote those.
- **The Activity log no longer collapses to a single line.** The whole page scrolls, so on a
  full window there was no height left by the time the log was drawn, and it shrank to one
  line exactly when an install had the most to report. It now always shows at least five
  lines and grows into whatever space is free.
- **Settings written by another version of the installer survive.** The settings file is
  rewritten whole on every save, so running an older build once silently discarded every
  choice only a newer build understood. Unrecognised keys are now carried across untouched.

### Changed

- CI runs the test suite and Clippy on Windows, not only on Linux. Windows-only code - game
  folder detection, the native LuaJIT host, the executable's resources - had never been
  executed by anything before.
- CI runs on every branch push and pull request, not only on release tags.

## 0.1.1

- The Vox Populi logo as the window and executable icon.

## 0.1.0

First release. Picks a version, downloads it, compiles the mod's DLL with its own
bootstrapped toolchain, and installs it as ordinary mods or as a baked modpack.
