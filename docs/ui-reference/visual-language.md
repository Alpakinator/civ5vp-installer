# Visual Language - the installer's Civ V skin

**This document is the source the skin is generated from.** Every colour, line and proportion in
`crates/installer/src/theme.rs` and `crates/installer/src/deco.rs` must trace to a sentence
here; when the skin changes, this file changes in the same commit.

The skin is the Vox Populi Civilopedia's Civ V style (`web/src/civ5.css` in that project),
carried over to egui, so the installer and the Civilopedia read as one family. It replaced the
installer's own art-deco skin (chamfered frames lit at 45°, a centred hex crest), which the
Civilopedia had first copied and then left.

## Intent

The Civilopedia lays the game's own paintings behind see-through navy panels framed in a thin
gold rim lit from straight above. Ornament is the game's: a gold fan in each panel's top
corners, warm gold headings. The page is calm and dark, the painting gives it depth, and
gold is a line colour, not a fill.

## Game art

Five pieces of the skin are the game's, read at runtime from the player's own installation and
never shipped (`game_art.rs`, ADR-0012):

- **The backdrop**: the base game's main-menu painting, `CivilzationVAtlas.dds` in
  `Resource/DX9/UITextures.fpk` - the one behind the Civilopedia's home page. It covers the
  window: scaled to fill it, centred, cropped at the edges, fixed while the page scrolls.
- **The fans**: the Wonder popup's `TopLeftCorner.dds` and `TopRightCorner.dds`, Brave New
  World's copies first. Each is lit as the rim it lies under, as the Civilopedia's build does:
  every row scaled by a factor passing from the rim's top tone to its side tone over the first
  10 px, so the fan's gold meets the rim at the rim's brightness.
- **The ring**: `IconFrame64.dds`, the game's gold frame for its 64 px icons, which the
  Civilopedia's cards draw their icons in (its `frame-64.png`).
- **The glass**: `45x45BaseFrame.dds`, the main menu's round button with nothing on it, whose
  glass disc the Civilopedia's link buttons engrave their logos on.
- **The torch**: `ideology_freedom_80.dds`, the Freedom ideology's icon, with
  `ideology_order_80.dds` and `ideology_autocracy_80.dds`, whose disc is the same, to tell the
  torch from the disc it lies on - the Civilopedia's Forum button, and the CivFanatics link's
  mark here (Link card).
- **The round check**: the Mods menu's enable toggle (`InstalledPanel.xml`),
  `IconFrame32CheckOff.dds` and `IconFrame32Check.dds`, each four 32 px rows - normal,
  highlighted, pressed, disabled - with the normal ones from the 64 px copies
  (`IconFrame64CheckOff.dds`, `IconFrame64Check.dds`). Every state is cut to its circle, as the
  Civilopedia's `check.png` is.

The ring, the glass and the round check come from the latest layer that has them (Brave New World's, then Gods &
Kings', then the base game's), and only at their own size: their geometry is measured once, below.

Without a readable game (no game folder yet, a damaged archive), the page is plain Page navy,
panels have no fans, and the emblem's ring and glass and the round check are drawn in code to
the same measure.
Everything else is unchanged, so the skin never depends on the art.

## Palette

### Navy grounds

| Name         | Hex       | Role |
| ------------ | --------- | ---- |
| Page navy    | `#0E1A28` | Under the backdrop; the page when there is none. The top bar, at 92%. |
| Panel navy   | `#152638` | Panels, at 92%: see-through to the painting. Opaque for what floats over the page - dropdown lists, the file browser. |
| Raised navy  | `#1C3350` | Buttons at rest. |
| Raised hover | `#234068` | A button hovered, pressed or open. |
| Well navy    | `#0A1420` | Sunken: text fields, the progress trough. |

The 92% is the Civilopedia owner's, chosen from 80 to 95 in steps of one.

### Parchment inks

| Name             | Hex       | Role |
| ---------------- | --------- | ---- |
| Parchment        | `#D6C9A4` | Body text. |
| Parchment bright | `#E3DABE` | Button labels, the wordmark. |
| Parchment dim    | `#C4BAA1` | Secondary text, the version, fine print. The Civilopedia's, lightened from `#AC9F7C` (2026-11-25) to be easier on the eyes at small sizes. |
| Heading          | `#F8E7B0` | Section headings. |

Parchment and Parchment bright are the Civilopedia's `#E6D8B0` and `#F4EACC` at 93% (owner,
2026-11-19): a touch less bright, so that a section heading, which no longer glows, is still the
brightest text on the page and stands apart from what it heads.

### Gold

| Name        | Hex       | Role |
| ----------- | --------- | ---- |
| Gold bright | `#E7C565` | The choice made, the progress fill's top, the chosen dropdown line. |
| Gold        | `#C3963C` | The hatched stripes; a choice made that cannot be changed. |
| Gold dark   | `#7E6226` | The progress fill's foot; text selection. |

### Rims

A rim has three tones, top, side, bottom. It holds its top tone along the top, passes into the
side tone over 10 px down the sides, and into the bottom tone along the bottom: lit from
straight above. A box under 20 px tall passes over half its height instead.

| Strength | Top       | Side      | Bottom    | Used for |
| -------- | --------- | --------- | --------- | -------- |
| Panel    | `#C2A66B` | `#8A6F42` | `#5A4422` | Panels, buttons and fields at rest, the hex tile, the progress trough. |
| Quiet    | `#857350` | `#64553A` | `#463A28` | Anything disabled. |
| Lit      | `#D9BF84` | as Panel  | as Panel  | Hovered, pressed or open. |
| Focus    | `#EAD29A` | `#B4955A` | as Panel  | Keyboard focus, in place of an outline; round a checkbox, a 2 px ring 2 px out in its top tone. |

Two strengths, so the eye lands on the content and on what is active rather than on a grid of
equal outlines.

### Outcome accents

| Name   | Hex       | Role |
| ------ | --------- | ---- |
| Laurel | `#9DBB61` | Success - text only. |
| Ember  | `#C96A45` | Failure and refusal - a notice's rim and text. |

A notice's rim is its accent down the sides, 25% toward Parchment bright along the top and 45%
toward black along the bottom.

## Typography

One face, **Populi** (embedded, ADR-0003, OFL): the Civilopedia's own, Jost adapted towards the game's Twentieth Century. No italics, no synthetic bold.

| Style    | Size  | Colour           | Use |
| -------- | ----- | ---------------- | --- |
| Heading  | 19 px | Heading          | Section headings ("More options", "About and licences"). |
| Wordmark | 17 px, 2.5 px tracking, capitals | Parchment bright | The top bar's words. |
| Emblem   | as fits | Engraved       | The letters on the hex tile and on the dropdown's emblems (The emblem, below). |
| Body     | 16 px | Parchment        | Everything conversational. |
| Button   | 17 px | Parchment bright | Button labels; the primary action's too. |
| Small    | 13 px | Parchment dim    | Fine print, the activity log, the version. |

**The title glow.** A section heading glows warm gold, as the Civilopedia's section headings
and the game's titles do: the Civilopedia's text-shadow, top first - a 6 px blur of `#E7B450`
at 75%, a 14 px blur of `#E7AA3C` at 35%, and a 2 px blur of black 1 px down. A blur radius
is twice the Gaussian's sigma, as a browser reads one. The heading's glyphs are copied out of
egui's font atlas at the screen's density, blurred so, and kept as a texture per heading.
(Taken out on 2026-11-19 for a larger 21 px heading; back on 2026-11-27, owner: "it was a bad
idea", and the heading back at the Civilopedia's 19 px.) Only titles glow: what can be clicked
brightens instead.

**Page note.** The strap line under the top bar is Small in Parchment bright on a plate of black
at 59% (alpha 150), shrink-wrapped to the text with 8 × 3 px of air and 4 px corners, so it
reads over the brightest part of the painting.

**Text on the painting.** Other lettering laid straight on the page rather than in a panel - the
status line, the first-run note - carries the game's text shadow: a soft dark haze
behind the line (black at 65%, 14 px blur) and a black drop 1 px down. Only while a painting is
behind it; on plain navy it needs none.

## Shapes

- **Corners**: every box is rounded to 6 px - panels, buttons, fields, the progress trough, and
  the boxes egui draws itself (dropdown rows, the file browser). A checkbox is round.
- **Rim**: 2 px, lying just inside the shape's outline, with a one-physical-pixel feather either
  side. Each point is the tone its height gives it, so the rim is the same at any size.
- **Fill**: inside the rim and no further, so a see-through fill never darkens the rim.
- **The hex tile**: a pointy-top hexagon, the game's map tile. The one shape not rounded: the
  top bar's emblem sits on one, 19 px from centre to point.

## Components

**Top bar.** The Civilopedia's masthead: 46 px across the window's top edge, Page navy at 92%,
staying put while the page scrolls under it. A rule (below) runs whole across it at the top and
at the foot, the top one turned over so each has its bright row toward the bar, and its
contents sit centred between them (the Civilopedia, 2026-11-24 and 25: the rule no longer fades
out, and the bar has a rule at its top too). The tile on the window's centre, the wordmark set out from it either side:
"CIVILIZATION 5", the hex tile with the emblem, "LAUNCHER", 7 px between word and tile - set
the way the Civilopedia's logo sets its VP inside the word. The tile is the Civilopedia logo's
badge (`civpedia-logo.svg`, owner, 2026-11-27), flat as it is, scaled from its 52.464 units
centre to point:

- *Frame*: two bands round the hexagon, each 2.4 units across the flat sides, every side's two
  facets flat colours - a triangular bevel lit from the upper left. From the top point
  clockwise, outer then inner: `#C9AC76` `#9B7E49`, `#70511B` `#E3CFA3`, `#624310` `#ECD7AB`,
  `#9B7E49` `#C9AC76`, `#E3CFA3` `#70511B`, `#ECD7AB` `#624310`; along each ridge between them
  a line of `#ECD7AB` at 55%, 0.18 units wide.
- *Enamel*: inside the frame, a gradient corner to corner of the badge's box, `#000000`,
  `#000720` at 40%, `#001043` at 75%, `#001964`; over it a reflection, a radial light from 26,
  13 of the box (10.565, -0.464 to 101.435, 104.464), radius 85, turned 35° anticlockwise and
  squashed to 0.78 across: `#A8A8A8` at 52%, `#868686` at 51% by 0.18, `#565656` at 44% by
  0.42, `#2A2D33` at 32% by 0.64, `#121622` at 5.5% by 0.87, clear at the edge.

The letters are the emblem's (The emblem, below), sized to the circle the enamel's flat sides
touch so a three-letter one clears the frame. They name what is being installed (VP, CP,
MOD). The version sits at the right,
20 px in, in Small.

**Panel.** Panel navy at 92% in the Panel rim, 10 px padding, full content width. A fan in each
top corner, 36 px square (the Civilopedia's `--civ5-fan`; 24 px before 2026-11-30) from the rim's outer corner, cut to the panel's rounded inner box, so
the rim lies over its outer edge. An optional section heading at the top.

**Section heading.** The name in Heading style, then a rule running on from it, 0.6 em after the
name, to the panel's inner edge, its top 0.3 em above the name's baseline.

**Folding panel.** A panel whose section heading opens and closes it, as the Civilopedia's
folding sections (its home page's categories): a triangle 0.8 em wide before the name, pointing
right while folded and down while open, in the heading's ink over the same dark drop. Folded,
the panel is only its heading. The whole heading row is the button, and under the pointer the
heading brightens by a quarter, as everything clickable in the Civilopedia brightens (the warm
glow belongs to titles). To a screen reader it is a collapsing header, expanded or not.

**Rule.** Two 1 px rows: the Panel rim's top tone over its side tone. The heading's rule, the
divider inside a panel, and the top bar's foot.

**The program's icon** is the top bar's hex with VP engraved on it (owner, 2026-12-02), in place
of the old VP logo: the same drawing (`deco::hex_emblem`), rendered at 512 px with its outside
clear into `assets/icon/VP_logo.png` by `crates/installer/tests/icon.rs` (run with `--ignored`),
and from that into the Windows `.ico` by `scripts/icon.py`. The window, the Windows program and
the Linux menu entry all show it.

**The centre line.** The page has one axis (owner, 2026-11-30): the top bar's tile stands on the
window's centre - the tile, not the middle of the whole wordmark - and under it the
card's dropdown, its choice rows and their short notes (centred lines, wrapping at 660 px), and
the main button. Lists, folds and their contents stay left-aligned.

**Main button.** Install, Update or Play: a medallion on the card's centre line, 168 px across,
after the round crest of the game's new-technology screen (owner, 2026-11-30; earlier the same
day it was a plaque). **Two frames of one make, one inside the other and against it**, nothing
between them: each a 9 px band, sunk (black at 38%), under the Panel rim's 2 px gold line, and a
1 px gold line round the face. Across each band stand **the rays' outlines as marks** - one 2 px
gold mark for each edge of each ray, forty round, 9 degrees apart - from the frame's outer line to
its inner edge, so that with the frames in line a mark on one and a mark on the other are one
line. Between the two marks of each ray its **channel** across the band is lighter: the rays'
colour at 16% (a touch more under the pointer, half while off), turning with its frame, so at
rest the frames already say where the rays will run (owner, 2026-12-05). Inside the inner frame the face, 132 px across, in the buttons' shaded fill, and on it the
label in spaced capitals over a dark drop: in one to three centred lines, at the largest of 20,
18, 16, 15, 14 and 13 px at which every line lies inside the face.

**The two pieces.** After the owner's sketch (2026-11-30; before it diamonds, catches that
fitted like a puzzle, a handshake, and praying hands). At each end of one diameter a box as tall
as the two frames together (18 px) and as wide as the gap between two of their marks (9 degrees,
about 12 px), in four columns, filled by two pieces of three gold strips each, in the rim's
tones, a 0.8 px line of black at 84% round each strip. **The outer frame's piece hangs from its
edge**: three strips side by side in the first three columns, each shorter than the one before
(18, 12.5 and 7 px), each ending in a quarter-round, 3 px, that sweeps down to its left. **The
inner frame's piece stands on the face's edge** in the last three columns and is what the other
leaves: each strip rises to the round end of the strip above it - the last, with none above, to
the top - and its foot sweeps under its neighbour the same way. Together they are the whole box
with nothing over, and nothing of either reaches outside the frames.
**At rest the frames stand out of line**: the outer one turned 78.75 degrees anticlockwise, the
inner one as far the other way (owner, 2026-12-02: a much longer way to travel than the 20.25
before), their marks half a step apart, the two pieces 157.5 degrees from each other - less than
a quarter turn each, or a piece would pass through the other frame's. Each piece is fixed to its own frame and lies across both, so the turning frames
carry them towards each other, and they fit from that side only: side meets side in all three
steps at once, and neither frame can turn further.
**An install turns them too** (owner, 2026-12-02): into line in proportion to how far it has
come - the share of the time the same install took last time, every choice on the page the same,
waiting at 95% past it; with nothing remembered, a share for each step it reaches - each change
followed in 0.6 s. Finished, they stay in line, and Play then only lights them; once the game has
them in line the install lets go, so closing the game turns them back to rest as before. A
failed or cancelled install, or an uninstall, turns them back to rest.

**The face is this release's wonder** (owner, 2026-11-30): a circle cut from the painting of
the game's Wonder Completed popup at the painting's whole height, at 82% of its light (100%
under the pointer, 60% pressed, 30% off). Each release shows the next wonder in the order of Vox
Populi's technology tree, column by column from the oldest and within a column from the bottom
technology up: the Pyramids, then Stonehenge, the Statue of Zeus, and so on - the game's own
wonders only, Vox Populi's left out - their paintings are generally worse than the game's
(owner, 2026-12-02) - 45 of them (the list, and where the
paintings are, is at `game_art::RELEASE_WONDER`). The painting is read from the player's
game like the rest of the game's art and never shipped, so it also shows that the game folder
was found; without a game the face is the buttons' shaded fill. Over a painting the label's drop
is a black shadow three pixels down and to the right with a black edge on its other sides: a
painting can be as light as the label.

While the game is starting or running the medallion reads Play, whichever button started it -
this one, the quieter "Play what is installed" under it, or Steam - and gives its own offer
again when the game has closed (from a developer's checkout it keeps its offer: nothing holds an
install back there). It is round to the pointer: the corners of the square it stands in are not
it. **A rule runs out from it either side**, at the middle of its height - the Art Deco
separator - starting 16 px from it and ending 22 px short of the panel's edge, touching neither,
plain at both ends. What is installed and what the last run said come under it.
**While the game starts and runs, the rules carry a caption** (owner, 2026-12-05: a broad line
under the button blocked a lot of the rays): set into the rules in the gap between the two level
rays, 14 px, its halves either side by the button and the rule going on beyond each, 8 px
from it. While the game starts, in Laurel, what it starts with on the left and what to do in the
game on the right - "Starting with 12 mods ticked" / "In the game: Mods, then Next", "Starting
with the modpack" / "In the game: Single Player" - the moment it is needed; while it runs, in
Parchment dim, "The game is running" / "12 mods ticked in Mods" or "with the modpack". It hides no ray. A screen reader hears it as one sentence; in a window too narrow for a
half it goes under the button, whole. Failures and anything long stay under the button.

**The rays are not there while the game is off** (owner, 2026-11-30: so that the drawing of them
is a surprise). At rest the card holds the medallion and its rule, nothing else. When Play starts
the game, once the two frames have turned into line, each ray grows out from the inner frame's
inner edge (owner, 2026-12-06: not from the middle, over the picture and the label; 2026-12-05:
not out of the frames, in and out) behind the lines along its edges, at their speed, across
both frames and on over the card, so rays and tracery arrive as one drawing; when the game
closes they run back to that edge with those lines and are gone. They are always in the quiet tone - the same while the game is on and
while they run back under a button that is lit again - never gold, and no brighter under the
pointer. When the page changes under them while they are out - a line that goes as the game
starts - a ray given more room grows into it from where it ended, at the same speed, its
tracery with it, rather than appearing there; one that something now stands in front of stops
at it at once, as light does (owner, 2026-12-06). Each thin slice of a ray keeps how far it
reached the frame before. What follows is the rays as they are once grown.

**The rays.** The button is the sun of its card, after the sunburst over the door of the Eastern
Columbia Building (owner, 2026-11-30). Twenty gold rays on lines from the very centre of the
button, each drawn from the medallion's outer frame outward - the button is see-through while it cannot be
pressed, and no ray shows through it - all the way round: 18 degrees from one to the next, the first 9 degrees off straight
up. Each is as wide as the gap to the next (4.5 degrees either side of its line), so it widens as
it goes, and at the panel's rim, where the rays end, gold and navy are one to one. Halfway
between the Quiet tone and Gold, at 22.5% at the button's centre, falling to 22% of that 560 px
out - the same whatever the pointer does (owner, 2026-12-05: strong at the button, weakening as
it spreads; halfway between the faint field before and a mock-up's 55% gold, then a quarter
weaker). While the game is on the fill goes on inside the button too, across both frames and
the face to the centre, one gradient with the rays outside, under the tracery. They lie under
everything on
the card and **stop at what is on it, as light does**: a ray ends flat against the thing's own
edge, and what lies behind it from the button is in its shadow; a ray half met goes on half as
wide. The edge is the thing's **own shape**, not the rectangle it was laid out in: a button's
rounded box, an emblem card's ring as a disc with its box rounded at the right, a round check
as a disc, text one line at a time with 4 px either side. Buttons, cards and checks say their
own shapes where they are drawn; only what is on the card's own layer counts, so a tooltip or an
open dropdown casts no shadow. Something that reaches both sides of the panel (a progress bar,
a notice) is a wall the field ends at. The rays are geometry worked out anew every frame - each a
fan of slices under a pixel wide, as long as its direction is clear, soft over one pixel along
its sides and its shadows - so they follow the layout in the frame it changes, sharp at any
scale. The two rays that leave the button level leave a gap between them, and the button's rules
lie in it. 44 px are left clear above the button. Drawn in code, so it is the same without the
game's art.

**The tracery.** From the moment Play starts the game, and for as long as the game is on, thin
gold lines are drawn over the rays (owner, 2026-11-30, after the leading of an Art Deco
skylight): Gold bright at 62%, only where a ray shows; 2 px along a ray's edges and 0.5 px
within it, a frame round finer leading.
0. **The medallion's two frames turn into line**, each its own way by the same 78.75 degrees,
   in 0.7 s, from rest, gathering speed, to a dead stop as their two pieces fit: their marks
   come to stand on the rays' edges, one line across both frames, and marks and pieces light in
   the tracery's gold as they arrive. Nothing else is drawn until they have.
1. A line along each edge of each ray, out from the button's centre, all at one speed (370 px a
   second), across the face, along the marks on the frames, and on.
2. When the longest has arrived - at the panel's rim, or at what stops it - and 0.12 s more: a line up the middle of each ray (370 px a
   second). As it passes each ring - 24 px from the button's centre, then each 9% further and no
   less than 7 px, the same on every ray - a chevron is drawn back from it. From 70 px out, where
   a ray is wide enough, the whole pattern: two arms sweep back at 35 degrees to halfway to the
   ray's edges, then run back along that halfway line to the arms before; from each arm's turn a
   quarter arch springs, leaving along the halfway line and meeting the ray's edge square on,
   80% of the way to the next ring. Nearer, the arms run straight to the ray's edges.
3. **The same pattern runs through the frames**: everything above is measured from the button's
   centre (owner, 2026-12-05), so the same lines on the same rays and rings start at the inner
   frame's inner edge and run across both frames onto the card unbroken. The face - its picture
   and its label - is clear of rays and lines (owner, 2026-12-06; they covered it from
   2026-11-30). The rays, their fill and their lines lie over the frames' lit pieces.

The tracery stays while the game is on - also when the installer is opened beside a running
game. When the game is closed, all of it is played in reverse at the speed it was drawn (owner,
2026-11-30): the pattern in the button and the insides of the rays run back, chevron by chevron,
to their middle lines, and those into the button; after the 0.12 s, the lines along the rays'
edges run back into the centre; and last the two frames turn back out of line, to a rest,
their gold going out as they part. It runs back from where the drawing stood, so a game closed
before the tracery was whole undoes only what was drawn; a game started again meanwhile draws on
from there. The button itself is dimmed while the game is on, as it cannot be pressed: drawn as
at rest, then all of it - face, painting, frames, channels, pieces, label - at half its opacity,
one share for every part (owner, 2026-12-06: each part had its own dimmer tone, and the whole
looked inconsistent). Its tracery is not dimmed, nor the caption on its rules.

**A mod's tooltip.** Over one of the player's mods, what its `.modinfo` says of it, as the
game's Mods menu shows beside its list (owner, 2026-11-30): its name in Gold bright with its
version small beside it; its teaser in Parchment bright; its description small, the game's text
markup laid out - `[NEWLINE]` a line break, `[COLOR_GREEN]` and the like in the installer's own
Laurel, Gold bright, Ember and a light blue, icons it has no picture for left out - and ended
with an ellipsis at 700 characters, since a tooltip cannot be scrolled; then a line each, where
the mod says it: By, Thanks to, Needs, Works with, Cannot run beside, Saved games, Folder.

**Words on the card.** What a choice means is said by its tooltip, not under it: the card holds
only what is the case - why a choice is not the player's, what is installed, what a run said.

**Button.** Raised navy in the Panel rim, Button-style label. Hovered or pressed: Raised hover in
the Lit rim. Keyboard focus: the Focus rim. Disabled: Panel navy in the Quiet rim, label
Parchment dim. In every state it wears the game's box shading (the emblem dropdown's
*Shading*, below), as every raised box in the Civilopedia does since 2026-11-26: buttons and
dropdowns are raised; panels, wells and fields stay flat.

**Text field.** Well navy in the Panel rim. While typed in, the fill lifts to Panel navy.

**Checkbox.** The game's round check from its Mods menu (Game art), 30 px across - an entry
chip's ring in the Civilopedia (2026-11-26). Unticked, dark glass with a faint grey tick;
ticked, bright green glass with a cream-white tick; each lighter under the pointer, darker
pressed, and darkest when it cannot be used, in the game's own art for each. The label follows
it as any choice's does.

- *Drawn in code*, without the game's art: the emblem's drawn ring, its hole 0.84 of its
  radius, round glass shaded top to foot in the art's own tones at -0.79, -0.48, -0.16, 0.48
  and 0.79 radii from the centre - unticked `#748E71` `#476544` `#274425` `#12312A` `#092D4A`;
  lit or pressed `#8CC981` `#519D49` `#2D8020` `#176023` `#1B5721`; disabled `#8DA487`
  `#4B6A48` `#244520` `#092C27` `#112821`; ticked `#BAFFAB` `#78FF69` `#5CED43` `#5FD74E`
  `#2B9B4E`, lit `#BFFF92` `#72F554` `#45E61A` `#43CC1D` `#3FCC26` - and a tick a fifth of the
  radius thick, `#303737` unticked, `#798266` lit, `#F5FFC7` ticked, `#F7FDBE` ticked and lit.
  The game's own art shares states: pressed ticked is lit unticked, and disabled is the same
  ticked or not.

**Choice button.** One of a few choices - Through the Mods menu or As a modpack - as the
Civilopedia's settings make one, which has no radio buttons: each a button (above), side by
side 6 px apart, 30 px tall to sit level with a checkbox. The one made is lit, Raised hover,
its name in Gold bright, as a dropdown's chosen line; while the choice cannot be changed, every
one sinks as a disabled button does and the one made keeps its name in Gold. To a screen reader
each is a radio button, checked or not.

The chosen one of any row of choices - choice buttons, emblem choices and the editions' cards
alike, one look for all (owner, 2026-12-06) - wears a gold rim (top `#F4DC92`, sides `#CFA44A`,
bottom `#866628`; keyboard focus still shows over it) and plain rays: out from every point of
its edge, square to it - straight off the sides, fanning round the corners and a card's round
end - one every 7 px along the edge, half that wide, from the middle of the top, so the two
halves mirror. They are the main button's ray colour at 35% at the edge, falling with the square
of the way out to nothing half the button's height out: no tracery, no brighter corners. They
grow out over 0.35 s as a choice is made and run back as it is unmade. On the card they are
painted under all its contents, with the main button's rays, so a neighbour neither covers them
nor lies under them. A choice that cannot be changed has neither rim nor rays. (The gold
diamonds where the rim crossed the middle are gone: only the plain buttons had them.)

**Emblem choice.** A choice button with a picture - 32-bit with the Community Patch badge of
Vox Populi's own release installers, then 64-bit with the patch's logo: the pre-selected one on
the left - is a **card** (Emblem dropdown,
below), never a button with an icon inside it: the picture in the emblem's ring as the card's
left edge, the box from under the ring's centre, the name 7 px after the ring, 10 px of box
after it. Side by side 6 px apart, as choice buttons. States as a choice button's: the one made
Raised hover, its name Gold bright and its ring at full brightness; the others Raised navy, name
in Parchment, ring at 68%, lit to Raised hover in the Lit rim, Parchment bright and 85% under the
pointer; while it cannot be taken, Panel navy in the Quiet rim, the name Parchment dim (Gold if
made) and the ring at 45%. The picture is drawn after the ring, on top of it, dimmed with it:
the patch logo whole, its big hexagon's corners on the ring's inner edge and its leaves and small
"64" hexagon reaching over the gold; the Community Patch badge cut to its round picture out to
its own thin gold rim, a disc 1.05 of the hole's radius so no black shows between it and the
ring. To a screen reader each is a radio button, checked or not.

**The rule for every round icon.** Wherever a picture or an emblem goes with words, it sits in
the emblem's ring as a card's left edge, the box running from under the ring's centre, exactly as
the Civilopedia draws its cards. A picture is never put loose on a page or inside a button's
rectangle, and no other frame is drawn round it. The picture lies over the ring, fills it with no
black between, and what of it lies beyond its main outline may reach over the gold.

**Link card.** A link out of the installer - to more mods, to where Vox Populi and the 64-bit
patch are made, to the Discord - is a **card** too (Emblem dropdown, below), with its place's
mark engraved on the emblem's glass as the Civilopedia's top bar engraves its link buttons: the
engraving's gradient, cream to gold, over the soft shadow cast down and a little right. The
marks: CivFanatics, the game's Freedom torch (`[ICON_IDEOLOGY_FREEDOM]`), lifted off its disc at
runtime as the Civilopedia traces it at build time, lighter on its lit faces, 1.3 of the glass's
radius long; GitHub's mark, 1.42; Discord's, 1.36 (`assets/icon/link_*.png`, white pictures from
the two brand kits' paths; the marks are their owners', used only to link to them). A mark is
never stretched by the graphics card, which shows steps along its edges (owner, 2026-11-30): it
is made anew at the very screen pixels it covers, each pixel the average of what of the full
picture lies under it, as the Civilopedia shrinks its logos to each width it serves, and laid on
whole pixels. Vox Populi's Mods Repository carries "VP" with its torch, at the torch's lower
right, the torch moved to the upper left; the two repositories both carry GitHub's mark whole,
their words telling them apart - letters under it left the mark too small to be drawn cleanly.
Without the game's art the torch is the letters "CF". States as a line of the open dropdown: Raised navy, name in
Parchment, ring at 85%; under the pointer or the keyboard Raised hover in the Lit rim, name
Parchment bright, ring at full brightness, the pointer a hand. The link's address is its
tooltip. To a screen reader it is a link.

- *Beside the mod list's heading*, after "Open the MODS folder": "Vox Populi mods on
  CivFanatics" while what is chosen has the Community Patch in it, "Civ 5 mods on CivFanatics"
  (the plain torch) with only the player's own mods.
- *Under the card*, one centred row 6 px apart: "Vox Populi on GitHub", "64-bit patch on
  GitHub", "Vox Populi on Discord".

**Emblem dropdown.** The "What to install" choice, after the Civilopedia's dropdown and its search
results. Every line is a **card**: the emblem's ring, 36 px across, as its left edge, and a box
from under the ring's centre to the card's right, as tall as the ring, so the box's top and
bottom run straight into the ring's tangents. The box's left end is square and hidden by the
ring; its right end is rounded to 9 px. The name, in Body, starts 7 px after the ring, centred on
the card's height; an optional note in Small, Parchment dim, follows 7 px after it on its
baseline, spelling out an abbreviation; 10 px of box after the last of them.

- *Closed*: the chosen line's card, shaded as a button is, Raised navy in the Panel rim (Raised hover in the Lit rim
  while hovered or open, the Focus rim under keyboard focus, Panel navy in the Quiet rim while
  it cannot be used), its name in Parchment bright, its ring at full brightness, and a 9 × 6 px
  down arrow in Parchment bright ending 7 px from its right edge.
- *Open*: a list 3 px under it in the dropdown list's frame, padded 8 px across and 6 px down,
  one card per line, 3 px apart. A card at rest is Raised navy in the Quiet rim, its name in
  Parchment and its ring drawn at 68% brightness; hovered or pressed, Raised hover in the Panel
  rim, its name Parchment bright and its ring at 85%; under keyboard focus, the Focus rim. The
  chosen line keeps the Panel rim and the 85% ring, and its name is Gold bright: there is no
  tick, as there is none on the Civilopedia's.
- *Shading*: a card's box in the list wears the game's box shading (`Grid9Black8`), as the
  Civilopedia's cards do, over its fill inside the rim: white at 9.6% along the top fading to 3%
  3 px down and clear by 6 px, clear to 30% of the height, black deepening to 24% by 78% and held
  to 5 px from the bottom, then a blue light, `#468CDC` at 12%, along the bottom edge.

The box is as wide as the list, and every card as wide as the longest line, so the list never
wraps. To a screen reader it is a combo box named for what it picks, its value the chosen line.

**The emblem.** The ring of a Civilopedia card with a category button's glass inside it,
letters engraved on the glass as the Civilopedia engraves its link buttons' logos.

- *Ring*: `IconFrame64` (Game art), placed by the ring the Civilopedia measures in it (centre
  31.84, 31.72 and outer radius 25.73 of its 64 px), so that the ring's outer edge is the card's
  height. Drawn at the card's brightness: a plain multiply of its colours, as the Civilopedia's
  `brightness()` filter.
- *Glass*: `45x45BaseFrame`'s disc (centre 22.56, 22.41; glass out to 17 of its 45 px) laid
  into the ring's black hole (centre 32.01, 31.97; radius 22), with half a pixel's feather at its
  edge. Not dimmed with the ring.
- *Drawn in code*, without the game's art, to the same measure: the ring a gold band lit from
  above, `#FFFDF3` at the top, `#D6BE8E` down the sides and `#9A7E48` at the foot, brightest a
  little inside its middle and a fifth darker at either edge, a pixel of black against the hole;
  the glass `45x45BaseFrame`'s own tones down its middle, from grey gloss `#808080` at the top
  through `#0C1222` at the centre to blue `#001866` at the foot, darkening toward its rim, most on
  the left.
- *Letters*: the selection's abbreviation, the header tile's (CP, VP, MOD), with EUI on a second
  line under VP, in Populi at its own weight and spacing. A single line is as large as fits
  1.38 glass radii across and 0.84 down; two lines share 1.12 radii down, the first taking 56%,
  0.12 radii apart. The block is centred on its ink, on the glass's centre. Filled from cream
  `#FEFEEC` at their top, `#EFEED2` halfway and `#DCD9B4` at 85%, to gold `#C8BF94` at their
  foot - each glyph cut at those heights so the gradient is exact - over the Civilopedia's soft
  shadow: black at 80%, cast 0.45 right and 0.9 down and blurred 0.7, in the glass's pixels.

**Tooltip.** The game's and the Civilopedia's (its previews, `--tooltip-alpha`): black at 90%,
so a tenth of the page shows through, inside the Panel rim, 6 px corners, the dropdown's shadow;
the text Bright parchment, 9 px in from the sides and 6 px from top and bottom, wrapping at
380 px. Just under the thing it explains, 4 px clear of it. It shows the frame the pointer is
over its control, enabled or greyed out - as the Civilopedia's do on hover - and goes when the
pointer leaves or a button is held (`deco::Tip`; egui's own tooltips are not used: they wait for
the pointer to rest, hide after a click, and need a second text for a disabled control). What
needs explaining gets one: each choice, and any button whose words do not say all it does; a
greyed-out button says why it cannot be used.

**Dropdown list, file browser.** egui's own: opaque Panel navy, a 2 px border in the rim's side
tone, 6 px corners. Shadows `#0A1420` at 70%, cast down and to the right: 6 px offset and 5 px
blur for a dropdown, 12 px and 16 px for a window.

**Progress bar.** 14 px, a Well navy trough in the Panel rim. Determinate: a fill inset 3 px,
Gold bright at the top shading to Gold dark at the foot - lit from above, as the rims are.
Indeterminate: 45° Gold stripes, 3 px wide and 9 px apart, at 55% opacity. Never animated.

**Notice.** A panel in its accent's rim, no fans, its fill Panel navy warmed very slightly
toward the accent. The text stays parchment - the rim carries the tone.

## Motion

What a click changes glides into place; what was clicked does not move (`motion.rs`).

- **The clicked control holds its pixel.** From the click until the change has settled, the page
  scrolls by exactly as much as the page above the control grows or shrinks, every frame: each
  frame is laid out, the control's new place read, the scroll corrected and laid out again before
  it is shown. Where the page cannot scroll far enough - it shrank above the control at the very
  top, or below it at the very end - it keeps that much empty room above or below its contents,
  given back once scrolled out of sight. Not while a dropdown's list is open: nothing moves
  under it.
- **Heights glide.** A block that comes, goes or is rewritten - a fold's body, a line under a
  choice, the mod list - glides from its old height to its new one in 0.18 s, fast out of the
  start and settling home (cubic ease-out). Opening, its contents are revealed from the top and
  fade in with it; closing, a fold's contents stay drawn while they are covered; a line that is
  gone leaves its room to close. In whole pixels, so a box and its words move at the same frame;
  and the gap before the block glides with it, so a box that ends at the block grows and shrinks
  with it rather than jumping by that gap as the block comes or goes (owner, 2026-12-06: "a
  cascade of tiny little movements").
- **The edge.** While it glides, the block's moving edge carries the headings' Art Deco rule: a
  1 px Gold hairline opening from the centre to the block's width, a 6 px lozenge at its middle,
  brightest halfway and gone once it has settled.
- **Not at the start.** The window's first frames lay the page out without gliding: it is simply
  there when the window opens.

## Proportions

- Window: 900 × 640 points is both the default and the minimum.
- Page margin: 20 px either side and below; 10 px between the top bar and the page.
- Panels: 10 px internal padding; 6 px between panels.
- Buttons: minimum 150 × 30 px for the primary action.
- The activity log is the Details of the card, folded until asked for (owner, 2026-12-01): a
  small "Details" on a plate with a fold's marker, at the right end of the row under the bar
  while a run is on and centred under what it came to afterwards. Unfolded, the lines stand on
  one plate right under that row, eight lines tall, scrolling inside themselves, pinned to the
  newest line. There is no Activity section at the foot of the page.

## Screen composition

Every screen is the top bar, then panels, over the painting: the card, the two folding panels
(More options, For mod developers) and About and licences (ADR-0020). Outside a panel there is only the
newer-installer notice, on its plate. No surface is left in an unthemed colour.
