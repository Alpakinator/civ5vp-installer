# A modpack built by older rules is offered a rebuild

A modpack is built once and played from then on. Several releases changed what a build makes of
the same choices - 2.1.5 and 2.1.6 left out the copies of a file that a later mod replaces, 2.1.8
ordered the mods as the game does, 2.1.10 loads a failing database file as far as the game does
(ADR-0046) - and each fix reached only players who built their pack again. The page said Play
over a pack built before them: the record of an install held the choices, and the choices had
not changed. Players went on reporting what had been fixed: the Optimize buttons missing again,
mods loading "in unexpected orders" (2026-12-20). Only a release note told them to press
'Install again', which sits under More options. The owner first declined a prompt (2026-12-21),
then asked for it the same day.

## The decision

- **The rules are numbered.** `MODPACK_RULES` in `deployed.rs` is raised by every launcher
  release whose build makes another pack of the same choices, and only then: a fix elsewhere
  asks nobody to rebuild. Its doc comment keeps the history. 1 is 2.1.10.
- **A Modpack Deployment records it**: `pack-rules = N` in `deployed.txt`. A record without the
  line is from 2.1.9 or older; no record at all is a pack from before the record. Both count as
  older.
- **A new state, `OlderModpack`**: everything as chosen, a modpack among it, built by older
  rules. It comes after a newer 64-bit patch (whose install builds the pack again too) and
  before a newer LuaJIT (which the rebuild puts in as well).
- **On the page it is news, not a change the player made** - as a new release of Vox Populi, a
  new 64-bit patch and a newer LuaJIT are (owner, 2026-12-02): the big button stays Play, and
  the smaller button under it reads "Rebuild the modpack". The line under it says why, in sight:
  "... is installed as a modpack; an older launcher built it, and this one builds it closer to
  how the game loads the mods: press 'Rebuild the modpack' above." Its hover says a game in
  progress may not load with the new pack, and that players who play a pack together rebuild
  it together, as its code can change.
- Through the Mods menu nothing is built, so nothing is recorded or offered.

## Consequences

- Every pack built before 2.1.10 is offered one rebuild after the update.
- A release that changes how packs are built raises `MODPACK_RULES` in the same commit; a test
  holds the state to the record, not to the launcher version.
- A pack rebuilt for new rules gets a new code where its files change, so players sharing one
  for multiplayer update and rebuild together, as they already must for the same launcher.
