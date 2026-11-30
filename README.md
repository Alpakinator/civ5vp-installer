# Civ 5 VP Installer

One small program that installs [Vox Populi / Community Patch](https://github.com/LoneGazebo/Community-Patch-DLL)
for Sid Meier's Civilization V. Download it, run it, pick a version, click **Install** -
that's the whole process.

## What it does for you

- **Any version, one click.** The newest release is pre-picked; older releases are one
  dropdown away. An *unofficial versions* switch even lets you install any single change
  made since the newest release.
- **Builds the real thing - when it has to.** An official release brings its own copy of
  Vox Populi's engine (a DLL), so installing one is just a download. Anything else - an
  unofficial version, a branch, your own checkout - is compiled on your machine by the
  installer itself. Either way you never install a compiler.
- **Modpack mode.** Instead of ordinary mods, it can bake everything into a *modpack* the
  game loads automatically. It is more pleasant to play with - no Mods menu to go through
  and wait in at every start - and it works in multiplayer. Your own mods from the MODS
  folder can be baked in too, with a checkbox each - or on their own, without Vox Populi
  at all. Making a modpack by hand was long and complicated; here it is one button, and
  you can rebuild it whenever you change your mods.
- **Clean installs, clean exits.** Every install replaces the mod folders completely, so
  leftovers from an old version can never corrupt a new one. The **Uninstall** button puts
  your game back exactly the way it was.
- **Remembers everything.** Your folders, your choices, your own checkout path - the next
  run starts where you left off. Repeat installs of an unchanged version take under a
  second.
- **For modders.** *Dev mode* points at your own Community-Patch-DLL checkout and installs
  your working tree as-is - edit a file, click Install, see it in the game moments later.

## Install

1. Grab the file for your system from the
   [releases page](https://github.com/Alpakinator/civ5vp-installer/releases). One file,
   nothing else. What changed in each one is in the [changelog](CHANGELOG.md).
2. Run it. It finds your Civilization V folders by itself (you can correct it if it
   guesses wrong).
3. Click **Install**.

**Windows**: the Steam version of Civilization V.
**Linux**: the *Windows* version of the game running under Proton. (The native Linux port
can't load the mod's engine - the installer will tell you, not break your game.)

## The first run

Installing a release downloads the mod and nothing else - no build tools, because the
release brings its own DLL.

The build tools arrive the first time something actually has to be compiled: an unofficial
version, a branch or commit you type in, your own checkout, or the LuaJIT engine. That is
about **1.1 GB** once, and the sentence above the Install button says so before you click.

Everything is kept in the installer's own data folder (**≈5 GB** once the build tools are
in it) and reused forever after. The **Storage** panel shows where that folder is and can
delete it in one click - your game is never touched by that.

## Where things go

| What | Where |
| --- | --- |
| The mods | your game's `MODS`, `DLC` and `Text` folders - and nowhere else |
| Installer data (downloads, build tools, settings, log) | `%LOCALAPPDATA%\Civ 5 VP Installer` on Windows, `~/.local/share/civ5vp-installer` on Linux |

If anything goes wrong, the failure message has buttons that copy a ready-to-paste report
and open the log file.

## Building from source

```bash
cargo build --release -p civ5vp-installer
```

One self-contained binary per OS, built by CI on every version tag
(`.github/workflows/release.yml`). Developer documentation lives in
[`docs/spec.md`](docs/spec.md), [`CONTEXT.md`](CONTEXT.md) and
[`CODING_STANDARDS.md`](CODING_STANDARDS.md).

## Keeping it

The installer is one file, and with **Play** you open it every time you play. **More options -
Add to the app menu** (the Start menu on Windows) keeps a copy in the installer's own folder and
puts it in your menu; after that the downloaded file can be deleted - open the installer from
the menu once first, to check that it works.

## License

[Apache-2.0](LICENSE). Provided as is, without warranty of any kind - see the license for
the full disclaimer. A fan project: not made or endorsed by Firaxis Games or 2K. Vox Populi and
the 64-bit patch are their own authors' work under the GPL, downloaded when you install them.
GitHub's and Discord's marks are theirs, and only mark the links to them.

The installer writes to the mod folders it manages and the game's cache, and - only when you
choose them - a few files in the game folder (the 64-bit patch, the LuaJIT engine, the intro)
and, on Linux, the game's Steam launch options. **Uninstall** removes what it installed, and
**Undo** removes the Proton setup. The
page's **About and licences** lists every licence, those of the libraries the installer is
built from included ([`assets/THIRD-PARTY-LICENSES.txt`](assets/THIRD-PARTY-LICENSES.txt)).

## Privacy

At launch the installer asks GitHub once whether a newer installer exists, and shows a
link if so. That is its only phone-home: no telemetry, no auto-update, nothing running in
the background. Offline it works normally and says nothing.
