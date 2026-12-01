# The installer updates itself at a click, and never otherwise

The first release told of a newer one in a sentence with a link: the player downloaded the
new file and ran it. The owner asked for the installer to bring its own new version from its
interface - never by itself, only at a button - and for what it says of new versions to be
right both ways: no news of a version that is not there, and no silence about one that is
(2026-12-01). And for no pile of old program files to be left on the machine.

## The decision

**Nothing happens without a click.** The installer asks whether there is a newer version, at
the start and every half hour, and says what it found. Only **Update the installer**
downloads anything; only **Restart the installer** starts what was downloaded. There is no
setting that makes either happen by itself, and none is to be added.

**Three answers, never two.**

- *A newer version, and its file for this system is there to download.* Said above the card,
  with the button.
- *This is the newest.* Said in About.
- *It could not be asked.* Said in About as that, with "Ask again" - never shown as "the
  newest".

A release whose file for this system is still being uploaded - the release workflow makes
the release first and attaches its files after - is a fourth, in About only: it is offered once the
file is there, so the button never leads to nothing.

The question goes to the address of GitHub's own release pages - where `releases/latest`
leads, and whether the file's address answers - and not to GitHub's API. The API allows sixty
questions an hour from one address, the installer needs it for the list of Vox Populi's
versions, and a limit used up would turn "there is one" into "could not ask". "Latest" is
GitHub's own word: drafts and pre-releases are not it, so a pre-release reaches nobody by
this.

**What is downloaded is what was published.** The file comes from the release's own address
over HTTPS. Before it is used its length and SHA-256 must be the ones GitHub recorded for
that file when the release workflow uploaded it - asked of the API, once, at the click - and
it must begin as a program of this system does. Anything else is deleted and refused, and the
installer that is running stays as it is. A release GitHub records no checksum for is refused
too.

This is the trust the player gives today when they follow the link and run what they
downloaded - GitHub, over HTTPS - with a check of the bytes on top. It is not more: the
checksum comes from the same place as the file. A signature made with a key that is kept off
GitHub would be more, and can be put on top of this without changing what the player sees;
it needs a key the owner keeps and a signing step in every release.

**One program file, before and after.** The new file is downloaded beside the running one -
the same disk, so that taking its place is a rename - and given its name. On Linux the old
file ends with the running program. On Windows a running program cannot be removed, only
renamed: it is set aside as `<name>.old`, and removed then if the system allows it and at the
installer's next start if not. A download cut short is removed at the next start too. No
version is ever kept beside another, and nothing is written anywhere else.

Whatever fails - no network, a refused file, a folder that is not the player's to write - the
running installer is still in its place, and the message says where to download the new one
by hand.

**The Menu Entry follows** (ADR-0026). An installer updated where the menu's kept copy is, is
the kept copy; the note of its version beside it is brought up to date at its next start, so
that an old download opened later is not taken for a rebuild and put over it. An installer
updated somewhere else replaces the kept copy at its next start, as any newer one does.

**A system no file is published for** - anything but Linux and Windows on x86-64 - is told of
the newer version with a link to it, and has no button.

**Starting another program.** Restart starts the installer's own file, the one just put in
place. Rule 5 - the player's machine has no tools to run - is about tools; this is the third
permitted start, beside the build tools the installer brought itself and the desktop's opener.

## What was left out

- **Updating by itself**, at the start or in the background, with or without a setting.
- **Keeping the version before** to go back to. It is what the owner asked not to have; an
  older release is a download from the releases page.
- **A signature**, for now: see above.
- **Updating a copy a package manager installed.** Its folder is not the player's to write;
  the update is refused there with the link, and the package's own update is the way.
