# The installer puts itself in the menu, from a copy it keeps

The installer is one file a player downloads and may keep anywhere. With Launch it is no longer
run once: it is opened every time they play. A file in Downloads gets lost, deleted or
duplicated, and the README's "download it, run it" says nothing of where it should live. The
owner asked how players should keep it - on the desktop, or by "some sort of magic dynamic
shortcut" in the Start menu that finds the installer wherever it is (2026-11-30).

## The decision

A **Menu Entry**, made when the player asks: one button, "Add to the app menu" on Linux, "Add
to the Start menu" on Windows, under More options and, for a new player, under the first-run
notice. In the notice a "Nah" stands to its right (owner, 2026-11-30): it adds nothing and puts
the offer away for good (`menu-offer-declined` in the settings file); the notice itself stays
until its OK, and the button under More options stays for a change of mind.

A shortcut cannot follow a file: Windows repairs a moved link only sometimes, and a Linux
desktop entry never. So it is the other way round. The installer **copies itself into the App
Data Store** (`app/`, beside its version and, on Linux, its icon) and the menu's entry opens
that copy. The file the player downloaded can then go - the button's hover says so, and says to
open the installer from the menu once first, to check that it works (the owner's wording of the
condition).

- **Linux**: `civ5vp-installer.desktop` in `$XDG_DATA_HOME/applications`. The name is the
  window's app id, which is how Wayland finds a window's icon. `Exec` is the kept copy, quoted;
  `Icon` is the kept PNG by its path, so no icon theme is touched.
- **Windows**: `Civ 5 VP Installer.lnk` in the Start menu's Programs folder. The Core runs no
  tools and has no libraries (rules 1 and 5), so the shortcut's bytes are written here, to the
  Shell Link format: the header, the target as a path on a fixed drive (in both spellings, the
  Unicode one whole), the description and working folder, and the target again as the string
  Windows expands and follows when a shortcut has no item list. An item list is Explorer's own
  private spelling of a path and is left out.

**A newer installer keeps it current.** With the entry in the menu, an installer of a later
version run from anywhere replaces the kept copy at start (the same version with different
bytes too: a rebuild). An older one opened by mistake does not. Nothing is kept until the
player has pressed the button.

**"Remove from the app menu"** deletes the entry and the kept copy. On Windows a program that
is running cannot be deleted, so an installer opened from the menu leaves its own file and says
where it is.

**An entry made another way is left alone.** The installer's own desktop entry carries a line
saying so (`X-Civ5vpInstaller-MenuEntry=true`); one of the same name without it - a packager's,
or `packaging/install-desktop-entry.sh`'s for a developer's own build - is never replaced or
removed, and the button is off and says why.

Clearing the App Data Store (Storage) keeps `app/`, as it keeps the backups: the menu's entry
would otherwise open nothing.

## Not taken

- **A desktop icon.** Many players keep their desktop clear, and the menu's entry is found by
  typing. It can be added as a tick if asked for.
- **A shortcut to the file where it is, rewritten at every start.** It breaks the day the
  downloaded file is tidied away, which is the day the player needs it.
- **Adding the installer to the Steam library.** Another of Steam's files to edit while Steam
  is closed, for little.

## Consequences

- Written outside the Claimed Folders, only at the button: the copy in the App Data Store and
  one entry file in the player's own menu folder. Both are taken out by the other button.
- The Linux half is tested, and its entry passes `desktop-file-validate`.
- **The Windows half has not run on Windows.** Its bytes are tested for where the format says
  each part goes; the `file` tool reads a sample as a shortcut with its target; and Wine's own
  shell (`WScript.Shell.CreateShortcut(...).TargetPath` under Wine 11) reads the target and the
  working folder back from it. Whether the Start menu of a real Windows shows and opens it is
  the thing no check here can say: it needs a Windows machine before a release leans on it.
  `menu_entry::tests::write_a_shortcut_for_checking` writes a sample for that.
