# Vox Populi is the first of the mods

Vox Populi is a mod, as the player's others are, yet the page kept them apart: a dropdown at the
card's top chose its edition, the player's mods were a list under the main button, and the mods
to download were a section of their own further down. A player asked whether a modpack takes
the MODS folder at all, and whether all of it (2026-12-05); the owner asked for one place for
everything that goes into the game, with Vox Populi in it in a special way (2026-12-05).

## The decision

The card, top to bottom:

1. **The main button** and what is installed, first: what it does follows from the choices
   under it, and a long list of mods never pushes it off the window. A choice made below it
   discards the frame, so the button never shows the choice before.
2. **Mods**, a heading with how all of it reaches the game at its right end - through the Mods
   menu or as a modpack - since that choice is the whole section's.
3. **Vox Populi**, first and apart: a quiet frame (`deco::group`) holding its four editions as
   cards side by side (`deco::lettered_choice`: the emblem dropdown's line standing alone, ring
   as the card's left edge), the default leftmost, then 32 or 64 bits. No heading: the cards'
   words say what it is. The cards say short words ("Vox Populi + EUI", "Only other mods"); a
   screen reader hears the whole name. Over a ring, what its letters stand for; over the words,
   what the edition is, as the dropdown had it.
4. **Other mods**, the player's, from the MODS folder, with the line saying what a tick does in
   either mode - "Other", not "Your": Vox Populi is the player's mod too.
5. **Mods to download**, a fold inside the card, with their count.

Not a checkbox row among the mods: the editions are one choice of four, with rules (EUI needs
Vox Populi, Vox Populi the Community Patch), and the version, the 64-bit patch and the build
hang off it. Ticks would make half their combinations wrong.

The header's tile, which opened the dropdown, brings the block into view.

## Consequences

- The four cards fit the narrowest window (900 px) on one row; they are not wrapped.
- The page pictures of the tests changed with the layout.
