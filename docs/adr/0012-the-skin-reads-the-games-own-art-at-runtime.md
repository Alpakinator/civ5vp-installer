# The skin reads the game's own art at runtime

The installer takes the Vox Populi Civilopedia's Civ V look, which is drawn partly with the
game's own art: the main-menu painting behind the page and the Wonder popup's corner fans on the
panels. ADR-0003 rules out shipping any game asset, and that still holds. The installer ships
none. It reads both pictures from `Resource/DX9/*.fpk` in the player's own Game Installation,
the folder detection has already found, and decodes them in-process (`game_art.rs`). This is the
Civilopedia's own approach, moved from build time to runtime.

The read only reads, so the Claimed Folders rule (rule 6) is not engaged. It never fails
loudly: art that is missing or unreadable is logged and dropped, and the skin carries on with a
plain navy page and fanless panels. That fallback is also what CI's snapshot baselines show.
`--screenshot --game-art <dir>` renders the screens over a real game's art for checking by eye.

Considered: painting an original backdrop and fans in code (no painting comes close to the
game's own), and shipping the extracted art (redistribution, which ADR-0003 forbids).

## Addition (the emblem dropdown)

The "What to install" dropdown draws its lines as the Civilopedia's cards, so two more textures
are read the same way: `IconFrame64.dds`, the ring the Civilopedia's cards draw their icons in,
and `45x45BaseFrame.dds`, the bare round button whose glass its link buttons engrave. The second
is a plain texture with no block index, which `game_art.rs` now reads too. Without the game's
art, the ring and the glass are drawn in code to the same measure, so the dropdown never depends
on the art either. Both are fixed-size bitmaps: at 2× they are drawn larger than their own pixels
and soften a little, as the Civilopedia's do on such screens; the letters and boxes, drawn in
code, stay sharp at every scale.

## Addition (the wonder on the main button, 2026-11-30)

The main button's face is a circle of one wonder's painting, the next wonder each release
(`game_art::RELEASE_WONDER` has the order and the list). It is read the same way, from the first
of four archives that has it: the two expansions' and the base game's interface archives and
`AncientWondersTextures.fpk`. Unlike the interface textures a painting is a plain DXT1 texture
(a few are DXT5), which `game_art.rs` now decodes. Only the game's own wonders are in the order -
45 of them, the tenth the Great Library - and Vox Populi's are left out: they have paintings, but
generally worse than the game's (owner, 2026-12-02). So
every painting is in the game's archives and none has to be found in the installed mod.
Without the painting the face is the buttons' fill, and a face
with the painting on it tells the player the game folder was found.

A release changes one constant. Nothing of the painting is in the repository or the binary;
screenshots in the repository show it as they show the menu painting.

## Addition (the link cards)

The CivFanatics link carries the torch of the Civilopedia's Forum button, the Freedom ideology's
icon. The Civilopedia traces it when the site is built, so that nothing traced from the game is
tracked; here it is lifted off its disc at runtime, by the same rule - where the Order and
Autocracy icons agree is the bare disc, and what of the Freedom icon stands above it, in its
largest shape, is the torch (`game_art::torch`). Three more textures read, none shipped. Without
them the link's emblem carries the letters "CF". GitHub's and Discord's marks are not the
game's: they are in the binary, from the two brand kits, as the Civilopedia has them.
