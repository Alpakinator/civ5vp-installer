# A player's mod is removed to the trash, never deleted

The installer lists every mod in the MODS Folder, to tick for playing, and could add, update,
take back and trim them, but not take one out: a player opened the MODS folder and deleted it
by hand. The owner asked for a way to uninstall mods from the installer, by moving them to the
trash, on Windows and Linux alike (2026-12-01).

## The decision

**Remove, beside each of the player's mods.** A small button on the row. Off, with the reason
under the pointer, while the game runs or is starting (it has the mods open), while an install
runs, and while the game's folders are not found - as Update is.

**A mod goes by its folder, whole.** What is removed is the mod's top-level folder in MODS -
the unit a player sees there, and the one a Modpack bakes in. Where other mods share that
folder, they go with it, and the question names them. Refused, with the reason under the row:
the installer's own mods and the Claimed Folders (Uninstall's), and a mod whose files lie loose
in MODS itself, which has no folder to take - MODS is never moved.

**To the trash or not at all** (owner, 2026-12-01). The installer never deletes a mod, and
never lets one be deleted outright in its place.

- **Linux and the other free desktops:** Remove asks under the row which folder goes to the
  trash - no more than that: players know what a trash is (owner) - **Keep it** on the left, **Move to the trash** on the
  right - and nothing moves before the second click. The folder goes to the trash of the
  freedesktop.org Trash specification, which every file manager there shares. A folder on the
  home folder's disk goes to the home trash; one on another disk - the game's Steam library
  often is - to that disk's own trash at its top, `.Trash/<uid>` where the administrator made
  one, else `.Trash-<uid>`, made if need be. The `.trashinfo` (where it was, and when) is
  written first under a name no other has, and the move is a rename: nothing is copied across
  disks, and a move that fails takes the info back. A trash that will not take it leaves the
  folder where it was, and says so. Checked on the owner's machine: a folder on the games disk
  went to that disk's `.Trash-1000`, and the desktop's trash listing showed it with its place.
- **Windows:** Remove shows the mod's folder selected in Explorer, and the player deletes it
  there - to the Recycle Bin, or, where the bin cannot take it, after Explorer's own question.
  The installer moves nothing. Sending it to the bin from the installer would delete it
  outright where the bin cannot take it - too large for it, or off for the drive - and telling
  that in advance takes the shell's COM interfaces written by hand (`IFileOperation` with a
  progress sink that stops a delete not marked `TSF_DELETE_RECYCLE_IF_POSSIBLE`, as Electron
  does): two hundred lines of `unsafe` that no machine here can run, for what Explorer does
  already. The list follows when the folder is gone, as it follows any change in MODS.

**Everything that knew it follows.** On a removal to the trash the removed mods' ticks are
dropped, the list is read again, and a mod the installer downloaded is forgotten: its record goes, and the version an
update had kept of it (ADR-0028) with it - downloaded again, it is a first download.

**Tests never reach the player's trash.** The page is given what moves a folder to the trash;
only the real program is given the real one. Tests and previews have a stand-in that moves
into a folder of the test's own.

## What was left out

- **Deleting outright**, as a choice or a fallback: a mod cannot be got back from that.
- **The Recycle Bin from the installer on Windows**: see above. If it is wanted later, the way
  is the progress sink, not the older `SHFileOperationW`, whose only guard is a question to
  the player.
- **Putting a mod back from the installer.** The trash is the file manager's, and it does that
  already; the note after a removal says the mod is there.
- **Removing one mod of a folder that holds several.** The folder is the mod's unit in MODS;
  taking files out of it would be editing the author's package.
