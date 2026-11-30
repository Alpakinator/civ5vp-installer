# No agreement page: a notice once, and the licences on the page

Many installers open on a licence a player must accept. The owner asked what that page is for
and whether this installer needs one, with Vox Populi's installer and the 64-bit patch's as the
two to compare (2026-11-30).

## What the two do

- **Vox Populi's installer** (Inno Setup) has a must-accept page: one paragraph of its own
  ("CPP EULA": as it is, at the player's risk, never for resale, not to be passed off as one's
  own), then the GPLv3. Unchanged since 2020. A second page is information only.
- **The 64-bit patch's installer** has no page to accept: one information page, the same text
  as the `VP64-NOTICE.txt` it ships (GPL-3.0-or-later, no warranty, where the source is,
  third-party licences).

Neither says anything of other installers, and neither licence asks whoever installs the work
to show it.

## The decision

No page to accept. A must-accept page is how a commercial program makes a contract - a licence
granted on conditions, liability limited, consent taken. This is free software: its licence
asks nothing of someone who only runs it, and the GPL of what it installs says the same of
itself. A wall of text nobody reads would cost the first impression and add nothing.

What a player is owed is said plainly instead, in three places:

1. **"Before you start"**, heading the page on a first run, three sentences and one button - "OK, now go away",
   the owner's wording, since a short notice need not be solemn: that
   this is a fan project, not Firaxis's or 2K's, and that Vox Populi and the 64-bit patch are
   their authors'; what it changes, and that Uninstall removes what it installed and Undo the Proton setup; that it is free
   software under Apache-2.0 without warranty, and where the licences are. It takes nothing off
   the page - the page works under it - and OK is remembered (`notice-read` in the settings).
2. **"About and licences"**, the last fold of the page, always there: the version, the
   installer's licence, what it installs and under which licence, what comes with it, and the
   licences of the Rust libraries it is built from, which is what distributing a binary built
   from them requires.
3. **One question, where a click means something**: before the first install that compiles,
   since that downloads build tools and Microsoft's are under Microsoft's terms - downloading
   them is accepting those on the player's behalf. "Download the tools and install" is
   remembered (`build-tools-agreed`); "Not now" leaves everything as it was. A player taking a
   release as it comes compiles nothing and never meets it.

## The installer's own licence

Stays Apache-2.0. Nothing of the GPL is in it - Vox Populi and the patch are downloaded at run
time, which does not make the installer a derivative of them - and its libraries are compatible
with it. Apache-2.0 code can be taken into a GPLv3 project, so Vox Populi or the patch could
adopt any of this; code of theirs could not be copied in here, which would be the reason to
change. Moving to the GPL later stays possible; moving back would not be, once others have
contributed.

## The libraries' licences

`assets/THIRD-PARTY-LICENSES.txt`, written by `scripts/third-party-licenses.py` from
`cargo metadata`: every library the binary links on the two platforms a release is built for,
with its licence, then the licence files those packages carry. There are 474 libraries, and
most carry the same few licences, each copy with its own copyright line: printed whole, 44
copies of the Apache licence and 176 of the MIT one made a text of 16,756 lines. So texts that
are the same but for their copyright lines, their white space, `http`/`https`, the blank for a
name, or the Apache licence's appendix are one text, printed once, with each library's
copyright lines above it; a text only one library carries, or that differs in any other word,
is printed whole. That is 63 texts in 6,369 lines, with every copyright line of the long form
still in it (the owner found the long form too long to scroll, 2026-11-30).

It is compiled into the binary and shown in a box that scrolls, as tall as the window lets it
be: the longer its scroll bar, the finer it moves through so long a text. Its first line
records a checksum of `Cargo.lock`, and a test fails when that is not this `Cargo.lock`'s: a
changed dependency means running the script again.

## Not settled here

The intro video in `assets/intro` has no recorded origin or licence, so "About and licences"
does not name it; it must, once the owner has said where it is from.
