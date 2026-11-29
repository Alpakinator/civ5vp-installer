# Embed the Jost typeface (OFL)

Full fidelity with Civilization V's UI would require its actual typeface, Tw Cen MT - a
commercial Monotype font. Development originally embedded it with the redistribution risk
accepted; preparing the public release, the project owner reversed that: publishing the
repository *redistributes* the font file, which its license forbids.

The installer now embeds **Jost** (`assets/fonts/Jost-400-Book.ttf`), an OFL-1.1-licensed
geometric sans in the same Futura lineage Tw Cen MT descends from - the closest freely
redistributable match in feel. The OFL text accompanies the font at
`assets/fonts/OFL.txt`, as the license requires. No game asset is shipped. The skin's
backdrop painting and corner fans are the game's own, read from the player's installation at
runtime (ADR-0012); everything else is painted in code.

## 2026-11-29: Populi

The face is now **Populi**, the Vox Populi Civilopedia's own (its `tools/populi_font.py`): Jost's
outlines adapted towards the game's Twentieth Century - shorter ascenders, a single-storey a, the
game's widths and spacing - from measurements of the game's rendered glyphs, with no outline of
the game's font in it. Same licence (OFL, its authors added to `assets/fonts/OFL.txt`), same
characters, so nothing falls back; the installer reads as the Civilopedia does.
