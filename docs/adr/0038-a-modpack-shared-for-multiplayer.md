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

## Consequences

- Two builds of the same choices give the same pack on two machines (a test builds one twice,
  apart, and compares every file). What can still make two packs differ is the game itself:
  its own data, read from the player's game into the pack, differs with the DLC a player owns
  and the game's language. The files that differ say so.
- A shared modpack holds other authors' mods, as players already pass them around among
  friends; it is a file for the people one plays with, not for publishing.
