# Large prints ("Make it big…")

Scale a model past the printer and print it in pieces: Mica cuts it into pieces that each fit,
puts dowel holes in both sides of each cut with printed pins to glue into them, and packs the
pieces over as many plates as they need.

Right-click an object › **Make it big…** (or the command palette). A model that is already larger
than the printer gets **Split to fit** in its "sticks out" warning (next to Scale to fit): the same
card at 100 %, so it is cut into pieces at the size it has (`App::split_to_fit`). Code:
`crates/mica-core/src/large_print.rs` (the planner), `crates/mica-gui/src/large_print.rs` (scaling,
building the pieces, applying), `crates/mica-gui/src/panels/large_print.rs` (the card). All original.

## The card

- **Scale** (100–5000 %) or **Height** (mm): the final size; the line under them shows it in mm.
- **Dowels** on or off.
- What the plan makes: "9 pieces · 21 dowels", "It fits the printer in one piece", or why it can't
  ("it would take more than 300 pieces…"). The plan runs in the background (one at a time; a
  plan for an older choice finishes, then the newest is planned) and its cuts are drawn on the
  model at its current size, so you see where it will be cut.
- **Split into N pieces** (or **Scale** when one piece fits), **Cancel**, Esc.

Split replaces the object with `name (piece N)` objects and one `name (dowels)` object with all the
pins standing in rows, then arranges the current plate, spilling onto new plates (the usual
arrange). Pieces keep the object's settings, tools and overrides; painting, parts and height
ranges are not carried over (the mesh is cut). One undo step, "Make it big".

## The plan (`mica_core::large_print`)

A piece fits when its box fits the printable box less a margin per side and 1 mm under the
printable height. The margin is the object's brim or skirt reach (as the pre-slice brim check
measures it) or the bed margin arrange keeps, whichever is larger, plus 1 mm, and at least 5 mm
(`App::large_print_margin`, worked out when the card opens), straight or turned 90° on the bed (`Piece::turn`; the piece is
then turned when it is made). A piece that doesn't fit is cut in two with an axis plane, and both
halves are split again (a BSP, after Chopper, Luo et al. 2012; this version cuts only along X, Y and
Z and decides each cut on its own):

- **Axis**: the one the piece overflows most, with X and Y taken as the piece lies best.
- **Window**: a piece `s` long with room `L` needs `n = ⌈s / L⌉` pieces along that axis; the cut
  must lie between `s − (n − 1)·L` and `L` from the piece's start (a fitting first piece, a rest
  `n − 1` pieces cover), and at least 10 mm from either end (no slivers).
- **Position**: 32 positions in the window, scored by cross-section area (from `slice_mesh` of
  the piece turned so the axis is Z) normalised to the largest, plus 0.15 × the distance to the
  even split over the window's width. The lowest wins, so cuts land on necks (a stand, a waist, a
  thin bar) and otherwise near the middle.
- A plan of more than 300 pieces stops with an error.

Each cut is recorded with its box (for drawing), its area and the finished pieces on either side.

## Dowels

Placed after all cuts, for every pair of pieces that meet on a cut (lower × upper finished pieces of
that cut):

- Size from the cut's area: about a tenth of its width across, 5–12 mm diameter, 1.5 × that deep
  into each piece (8–20 mm), and never deeper than both pieces allow less 2 mm; skipped when that
  leaves less than the diameter.
- Spots from `Section::auto_place` on the lower piece's face (the cut connectors' automatic
  placement), kept only where both pieces surround the dowel along its whole length: inside their
  sections and at least radius + 1.5 mm from the outline at the face, halfway and at the hole's end.
  The later cuts are edges of these sections, so no dowel crosses another cut, and a wall that
  curves away (a hull) doesn't leave a hole open.
- In the scene: a round negative volume in each piece (`cut_connectors::unit_hole_mesh`, dowel
  style), 0.15 mm wider than the pin (radius) and 0.5 mm deeper on each side; the pins
  (`unit_mesh` scaled to the dowel, 2 × depth long) stand upright in the dowels object.

## Numbers

The 3DBenchy at 1000 % (600 × 310 × 480 mm) on a CORE One: 9 pieces, 21 dowels over 5 plates,
planned in about 0.3 s; the first plate alone slices to about 27 h and 1.5 kg.

## Not yet

Tilted cuts, a search over whole plans, laying pieces on their cut faces, avoid / prefer zones
(painted or set through the Mica MCP), large-print settings (nozzle, walls in mm, infill), the
dovetail as a joint between pieces, and labels on the pieces. See the feature note for the plan.

## Headless screenshots

```sh
B=./target/release/mica-gui; M=tests/models/3DBenchy.stl
$B --screenshot out/work/big-card.png $M --select 0 --command make-big --big-scale 1000 --focus
$B --screenshot out/work/big-result.png $M --select 0 --command make-big --big-scale 1000 --command make-big-apply
$B --screenshot out/work/big-slice.png $M --select 0 --command make-big --big-scale 1000 --command make-big-apply --preview --layer 300
```

`--command make-big` opens the card, `--big-scale PERCENT` sets its scale (the plan is made at
once), `--command make-big-apply` splits.
