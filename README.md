# Vox Populi Launcher

*Formerly Civ 5 VP Installer.*

One small program that installs, updates and plays [Vox Populi](https://github.com/VoxPopuliTeam/Vox-Populi)
and your mods for Sid Meier's Civilization V. Download it, run it, click **Install**, then **Play** -
that's the whole process.

## What it does for you

- **Install, then Play.** Once something is installed the main button starts the game. The
  page lists the mods in your MODS folder; the ones you tick are ticked in the Mods menu
  of the game for you, and a mod that cannot run with what is installed says why.
- **Any version, one click.** The newest release is pre-picked; older releases are one
  dropdown away. An *unofficial versions* switch even lets you install any single change
  made since the newest release.
- **Builds the real thing - when it has to.** An official release brings a built copy of
  Vox Populi's engine (a DLL), so installing one is just a download. Anything else - an
  unofficial version, a branch, your own checkout - is compiled on your machine by the
  installer itself. Either way you never install a compiler.
- **Modpack mode.** Instead of ordinary mods, it can bake everything into a *modpack* the
  game loads at startup. More pleasant: no Mods menu to go through and wait in every
  time. Works in multiplayer. Your own mods from the MODS folder can be baked in too,
  with a checkbox each - or on their own, without Vox Populi at all. Making a modpack by
  hand was long and complicated; here it's not, and you can rebuild it whenever you
  change your mods.
- **The 64-bit patch, if you want it.** Where a release of the
  [64-bit patch](https://github.com/artemigkh/Community-Patch-DLL) exists for the chosen
  version, it is a choice beside 32-bit: the game logic runs in a separate 64-bit program,
  so long games stop running out of memory and turns are quicker. It is a beta by separate
  developers, not part of Vox Populi, so 32-bit is pre-selected.
- **Linux: Proton set up for you.** One button writes the two Steam launch options the game
  needs to keep its 4 GB of memory to itself, and one small file beside the game; Undo
  takes both out. The page says what each does, and warns when the game runs under a
  Proton older than 10, which ignores them.
- **Clean installs, clean exits.** Every install replaces the mod folders completely, so
  leftovers from an old version can never corrupt a new one. **Cancel** stops an install
  while it downloads or compiles, with your game unchanged. The **Uninstall** button puts
  your game back exactly the way it was.
- **Remembers everything.** Your folders, your choices, your own checkout path - the next
  run starts where you left off. Repeat installs of an unchanged version take under a
  second.
- **For modders.** *Dev mode* points at your own Vox Populi checkout and installs
  your working tree as-is - edit a file, click Install, see it in the game moments later.

## Install

1. Grab the file for your system from the
   [releases page](https://github.com/Alpakinator/civ5vp-installer/releases). One file,
   nothing else. What changed in each one is in the [changelog](CHANGELOG.md).
2. Run it. It finds your Civilization V folders by itself (you can correct it if it
   guesses wrong).
3. Click **Install**.

**Starting it on Linux.** Extract `civ5vp-installer-linux-x86_64.tar.gz`: the file inside
runs. GNOME Files does not start programs on a click at all; there, run it from a terminal:

```
~/Downloads/civ5vp-installer-linux-x86_64
```

That is needed once. On the first run, **Add to the app menu** keeps a copy of the
launcher with an entry in your app menu, and from then on the launcher brings its own new
versions at a click.

**Windows**: the Steam version of Civilization V.
**Linux**: the *Windows* version of the game running under Proton. (The native Linux port
can't load the mod's engine - the installer will tell you, not break your game.)

## The first run

Installing a release downloads the mod and nothing else - no build tools, because the
release brings a built DLL.

The build tools arrive the first time something actually has to be compiled: an unofficial
version, a branch or commit you type in, or your own checkout (and LuaJIT, only in a launcher you built yourself). That is
about **1.1 GB** once (**1.6 GB** more for compiling the 64-bit DLL yourself, 0.8 GB on
Windows), and the page says so before you click.

Everything is kept in the data folder of the installer (**≈5 GB** once the build tools are
in it) and reused forever after. The **Storage** panel shows where that folder is and can
delete it in one click - your game is never touched by that.

## Where things go

| What | Where |
| --- | --- |
| The mods | your game's `MODS`, `DLC` and `Text` folders - and nowhere else |
| Installer data (downloads, build tools, settings, log) | `%LOCALAPPDATA%\Civ 5 VP Installer` on Windows, `~/.local/share/civ5vp-installer` on Linux |

If anything goes wrong, the failure message has buttons that copy a ready-to-paste report
and open the log file.

Bots post fake fixes on GitHub issues that install malware. Nobody from this project will ever
ask you to run a command, or to download a fix from anywhere but the
[Releases page](https://github.com/Alpakinator/civ5vp-installer/releases).

## Building from source

```bash
cargo build --release -p civ5vp-installer
```

One self-contained binary per OS, built by CI on every version tag
(`.github/workflows/release.yml`). Developer documentation lives in
[`docs/spec.md`](docs/spec.md), [`CONTEXT.md`](CONTEXT.md) and
[`CODING_STANDARDS.md`](CODING_STANDARDS.md).

## Keeping it

The installer is one file. **More options - Add to the app menu** (the Start menu on Windows)
keeps a copy in the data folder of the installer and puts it in your menu; after that the
downloaded file can be deleted - open the installer from the menu once first, to check that
it works.

## License

[Apache-2.0](LICENSE). Provided as is, without warranty of any kind - see the license for
the full disclaimer. A fan project: not made or endorsed by Firaxis Games or 2K. Vox Populi and
the 64-bit patch are the work of their authors under the GPL, downloaded when you install them.
GitHub's and Discord's marks are theirs, and only mark the links to them.

The installer writes to the mod folders it manages and the game's cache, and - only when you
choose them - a few files in the game folder (the 64-bit patch, the LuaJIT engine)
and, on Linux, the game's Steam launch options. **Uninstall** removes what it installed, and
**Undo** removes the Proton setup. The
page's **About and licences** lists every licence, those of the libraries the installer is
built from included ([`assets/THIRD-PARTY-LICENSES.txt`](assets/THIRD-PARTY-LICENSES.txt)).

## Privacy

At launch, and every half hour while it is open, the installer asks GitHub whether a newer
installer exists, and says so if there is one, with an **Update the installer** button. It
never updates by itself: the new version is downloaded only when you press that button, is
checked against what its release recorded, and takes the place of the old file - no older
copy is kept. The same asking is done for the mods you downloaded through it. That is all
it sends: no telemetry. Offline it works normally; About says that it could not ask.
