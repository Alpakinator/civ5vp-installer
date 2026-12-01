# The program is named Vox Populi Launcher

Up to 1.0.0 it was "Civ 5 VP Installer". Beside its VP icon a title bar read "VP Civ 5 VP
Installer", and the name said less than the program does: it also plays the game, keeps the
player's mods, builds modpacks of them. The owner chose "VP Launcher" (2026-12-01), spelled
out as **Vox Populi Launcher** so the icon reads as its abbreviation, not a repeat.

## The decision

- **The name players see changes:** the window's title, the header's tile ("Civilization 5 /
  VP / Launcher", the middle word still following the Flavor), About, the app-menu entry and
  the Start-menu shortcut, the command line's help, the README.
- **Every name a machine reads stays:** the repository and its release downloads
  (`civ5vp-installer-linux-x86_64`, `civ5vp-installer-windows-x86_64.exe`), which the
  self-update looks for (ADR-0030); the App Data Store (`%LOCALAPPDATA%\Civ 5 VP Installer`,
  `~/.local/share/civ5vp-installer`); the binary's and the desktop entry's file names and the
  app id Wayland matches them by; the marks written into the game's files. Renaming any of
  them would strand what players already have.
- **An entry of the old name is replaced, not left beside the new.** At start, the installer's
  own menu entry is written again under the new name: the Linux desktop entry in place (its
  file name is unchanged), the Windows shortcut `Civ 5 VP Installer.lnk` replaced by
  `Vox Populi Launcher.lnk`. Removing the entry removes either.
