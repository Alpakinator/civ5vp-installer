# Mods that change the game's DLL are merged in their source and compiled as one

The game loads one `CvGameCore_Expansion2.dll`. A mod that changes it is a changed copy of the
whole game core, so two such mods never ran together, and one ran only until the next Vox
Populi release. Two DLLs loaded at once would be two simulations of one game with nothing
between them to join. The source can be joined: the launcher already compiles the DLL on the
player's computer (ADR-0001, ADR-0023).

## The decision

- **A DLL mod is an ordinary mod folder in MODS with `DllSource` beside its `.modinfo`.** In it:
  whole copies of the source files the mod changed or added, at their paths in the source, and
  `dll-mod.txt`:

  ```text
  format = 1
  made-for = 0.1b9h3
  commit = 27ff3693a29a572ec31d1f96c1fa042b9eacd459
  needs-64-bit = yes
  delete = CvGameCoreDLL_Expansion2/CvGone.cpp
  part = VP64Server.exe <sha256>
  dll = 22 <tag> <source digest> <sha256>
  ```

  `made-for` is the 64-bit patch release the source was taken from and `commit` its commit.
  `delete`, `part` and `dll` may repeat. A line with an unknown key is refused: a rule this launcher
  does not know could be the one that matters. Copies and not a diff, because the author has the
  files anyway, a diff cannot be read without its base, and git merges files.
- **64-bit only, for now.** The mods go into the 64-bit patch's DLL. The 32-bit DLL kept beside
  it as the fallback stays plain Vox Populi. With 32-bit chosen a DLL mod cannot be ticked, and
  the page says why.
- **Merged as git merges.** What each mod changed is told by comparing it with the source it was
  made from - the source at hand when that is the release being installed, otherwise the files of
  its `commit`, fetched. The merge is git's own algorithm (`gix-merge`), and nothing is resolved
  beyond it: code nobody reviewed must not run in a game where every player has to run the same.
- **What does not merge is refused by name**: the mods, the files, and in the log the lines. So
  is one that merges and does not compile. The release's DLL is no fallback here, as it is for
  "Compile the DLL myself": the mods would silently be missing. Every refusal comes before the
  game is touched.
- **The order is the mods' own**: by mod ID, then version. Not the order they were ticked in, nor
  their folder names, so the same mods make the same source on every computer.
- **The DLL's version says so.** `+mods.<8 digits>` is added to it, a hash over the merged files.
  The game writes the version into its logs and saved games.
- **The programs of the 64-bit patch come from the mod's author.** A mod that changes how the DLL
  talks to the patch's own programs (`CvGameCoreDLLUtil/` and the other folders they are built
  from) needs those programs built from the same source. Players cannot build them: part of what
  their build needs is not published. The mod brings them in `DllSource/parts`, each named with
  its SHA-256 in `dll-mod.txt`. They replace those of one release only, so such a mod installs
  only with the release it is made for, and only one such mod at a time.
- **"Latest" is then the release that mod is made for.** The patch has a new release every week
  or two, and each would otherwise lock the mod until its author built it again. The page says
  which release goes in and for which mod, offers no newer one over it, and goes back to the
  latest once the mod is unticked or updated. Only a release for the Vox Populi version being
  installed is taken: for another one the page says which version to pick. A release picked by
  name is never changed, and the page says what to pick instead.
- **A mod can bring its DLL ready-made** (2026-12-30), so that nobody compiles for 10 minutes and
  downloads 1 GB of build tools to play with one DLL mod. `DllSource/ready` holds the DLL with
  that mod alone, for 22 civilizations and, if made, for 43. It goes in only when it is the DLL
  the install would compile: the mod is the only DLL mod ticked, the release is the one it is
  made for, the number of civilizations is the DLL's, and the source beside it has the digest it
  was compiled from. In every other case the source is merged and compiled as above, and the page
  says beforehand which of the two it will be. "Compile the DLL myself" compiles always. The
  author makes it with the launcher's own build (`a_mod_gets_its_ready_made_dll` in
  `crates/installer/tests/real_dll_mods.rs`), so its version carries the same tag as a DLL
  compiled by a player, and saved games name the same one. It must be made last: any later change
  of the source, another commit included, leaves it unused.
- **The table of audited functions is emptied.** The patch's 32-bit proxy treats the functions
  listed in `purity.tsv` as ones that change nothing, which was checked for the release's source
  and not for a merged one. Beside a merged DLL the table lists none: slower at worst. What the
  proxy remembers otherwise are answers the DLL itself gave.
- **Installed in both ways to play.** Through the Mods menu an ordinary mod needs no install, only
  a tick at Play. A DLL mod does. The deployed record names each with a hash of its folder, and
  ticking, unticking or updating one makes the main button install.

## What it does not do

- Two mods that merge and compile can still work against each other: each changing one behaviour
  in a different function, or each adding to the saved game. Nothing here can see that.
- A clash between two mods is found by the install, not while ticking: the source is not at hand
  before.
- A game saved with a merged DLL is meant for the same mods. Every player of a multiplayer game
  needs the same mods in the same versions.
- The mods list names such a mod with `dll-mod = ` in place of `download = `. Launchers before 2.3
  leave out a mod without `download`, so they do not offer what they could not install. The
  address may be a file of a GitHub repository's latest release
  (`.../releases/latest/download/<file>`), since the repository holds the source and not the mod.
