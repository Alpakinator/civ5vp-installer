# A release of the 64-bit patch describes itself, and is read from that file

Until now the 64-bit patch was read out of its Inno Setup installer (ADR-0022): the packs, their
hashes, the options from its compiled script, the EXE builds from the source at the tag. It works,
and it follows the shape of a program written for something else, so a change in that program can
break it. ADR-0022 called a zip beside the installer "a good request". The patch's releases now
carry one per pack, and a small `vp64-package.json` that says what is in them and what installing
them means.

## The decision

**The file is read where a release has one.** Listing the releases downloads it - less than 100 KB,
with the other small lookups, and kept: a file whose checksum on GitHub is unchanged is not
downloaded again - so the packs, options and EXE builds of a release are known before anything
large is. An install downloads the one zip it needs, checks its size and SHA-256 and every file
inside against the list, and writes no name that is not in the list. **Releases without the file are read
from their installer as before**, and so is a release whose file cannot be read.

**A file for a newer launcher asks for one.** It says which reader it needs (`needs_reader`). One
this launcher cannot read, or whose switch does something the launcher does not know how to undo,
is not guessed at: "Update the launcher to install the 64-bit patch X." An older release that can
be read is still offered, and nothing installed is taken out. A file can add
`"older_readers": "installer"`: the release's installer is then read as that of a release without
the file, so a release that asks for a newer launcher does not take itself away from the others.
Fields the launcher does not know are ignored: the format adds them without raising the number.

**A release can hold more than this launcher takes.** One made for two Vox Populi versions has a
file for each, the second named `vp64-package-<text>.json`; two about the same version are both
left alone. A package of a variant the page has no choice for is passed over. The patch's helper is
not asked for: this launcher never runs it.

**What the switch sets comes from the release** (`Patch64SwitchKeys`): the section and keys of
`config.ini`, the keys earlier releases set, and those that are 1 in the game's own file. The
built-in list is for the releases without the file. The file is laid in the pack, as
`VP64/vp64-package.json`, so the switch of the patch that is *in the game* is what goes off, also
where the next release sets other keys. Where that copy is gone - another installer has replaced the
folder - a key that only the record of the player's values names goes back by the record.

**The patch's changes to Vox Populi's files are made.** The patch brings fixed copies of some of
Vox Populi's Lua, XML and text files, made for the DLLs it names. They are placed after Sync and
before the switch goes on, by the rules of the patch's own installer:

- a file is replaced only when it is, byte for byte, the one the change was made from;
- a file Vox Populi does not have is added where its folder is;
- one that is already changed is left, and so is any other - the install names it;
- inside a Modpack a file that `UI/` holds a second copy of is changed in both places or in
  neither;
- nothing is touched when the DLL is not one the changes are for, nor outside the Claimed Folders
  and the Claimed File.

No backup is kept: every Sync lays Vox Populi's own files down again, so an install as 32-bit is
without the changes. What was done is added to `vpproxy.ini` as comment lines, which the patch's
developers read in a report.

**The terrain setting is capped, as the patch's installer does.** At the lowest terrain detail the
game takes `Terrain64Chunks` from `GraphicsSettingsDX11.ini`, where every other level holds it at 16;
above that, with the patch drawing the map, it runs out of textures and the icons of its interface
turn black. The install sets 16, records the player's number in
`vp64-graphics-side.ini`, the file of the patch's helper, and puts it back when the patch leaves. A number
changed since is the player's and stays. A file that cannot be edited never stops an install, nor an
install as 32-bit or an Uninstall: the record then stays, and the next one tries again.

A release can name other settings of that file and other highest values (`switch.graphics_ini`), or
none. A cap only ever lowers a number. The side file then says which caps it is about, so taking them off needs
nothing else, and an update to a release with other caps goes by the player's own number.

**Options can be changed while the game runs**, where the release says its server takes them
(`options_live`) and that release is the one in the game. Any other release reads the file at a
start of the game, and its options stay greyed while the game runs.

**An option that cannot be shown is left out alone** - a kind of value this launcher cannot write,
a parent that is not there - with the options under it, and the log says why. The others stay.

**The patch in the game goes by its own description.** Its version and the Vox Populi it is for are
read from the file in the pack, and from the first line of `VP64-NOTICE.txt` only where there is no
such file. "Force close" ends the server the file lists - a program directly in the pack's `VP64`
folder whose name ends in `server.exe`; without the file, one that is there - and only where it runs
from that folder.

**A new `VP64Options.ini` begins with the release's words** (`options_file_head`): comment lines
under the one that names this launcher as the writer. A line that is not a comment is not taken.

**Two small things come from the file too**: the page problems are reported on (`links.issues`),
which has to be the issues of a repository on GitHub and is only ever a link the player presses,
and the number a range of values begins with (`offer`).

**A release can say what it is** (`about`): one line of plain text, no address in it, shown on the
64-bit choice in place of the page's own words, which stay for a release that says nothing. Those
words name numbers and a state of testing that change with the patch, not with this launcher.

**"Compile the DLL myself" goes by the release's build** (`dll_build`): the compiler's version, and
the defines that go on where the source has the header beside them. The list in `flags.rs` is for a
release without it. The names are held to a file name and to the patch's own `VP64_` prefix, so the
file can add no other switch to the compiler. With another LLVM than the pinned one nothing is
compiled and the release's DLL goes in, as after any compile that fails. The same goes for a
`dll_build` this launcher cannot read, which is not the same as none.

**Presets are the release's.** The file can list presets: an id, a title, a line of help and a
value for each option the preset sets (`null` leaves one to the player). The page has a button for
each, in the file's order, and knows nothing else about them - no name, no number of them. Pressing
one writes every option that stands otherwise in one write of `VP64Options.ini`, so a running game
that takes changes sees all or none; so does putting every option back to what the release ships. No
preset is remembered: the file is the truth, as ever. One
that names an option the release does not have, one the switch sets, or a value out of an option's
range is left out whole and the log says why; the release installs all the same.

## Alternatives not taken

- **Applying the changes to Vox Populi's files while a Modpack is assembled.** The merge would
  then see them. The patch's own installer changes the finished folders, which is what its
  developers test, and the two must leave the same game behind.
- **Failing a release whose file is damaged.** Its installer is still there to be read.
- **Reading only releases with the file.** Every release so far is without it.

## Consequences

- The patch's repository is `VoxPopuliTeam/VP64` now, its older releases with it.
- The installer route (the `inno` crate, the option tree from the compiled script) stays as long
  as a release without the file is offered for a Release a player can choose.
- No field of the file can name something to run, a place outside the pack, or an address other
  than the page for reports. One that is not what the format says is left out with a line in the
  log, and the release installs without it.
- Rule 6 gains `GraphicsSettingsDX11.ini` - only the numbers held down - and its side file.
- The options are listed in the file's order, which is not that of the patch's installer pages.

## Taken in with changes

- A Modpack built here has the UI entry files (`CityView.lua`) in `UI` only, with a line at the end
  for each addin of another mod. A change with a `modpack_ui_copy` is made there too, by the
  checksum without those lines, and the lines stay.
- The toolchain's own list of marker defines is the patch's own as of 0.1b10, which has no
  `dll_build`. A change of that list is part of the toolchain's identity, so a DLL compiled with
  another is not used again.
- A description that cannot be downloaded is asked for three times before the release goes in from
  its installer, which brings no changes to Vox Populi's files.
