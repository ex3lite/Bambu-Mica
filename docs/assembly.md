# Assembly

Bambu Studio and OrcaSlicer projects keep two placements for every object: where it lies on
its plate to print, and where it sits in the assembled model (their assembly view). A model
split into pieces for gluing (one colour per piece, for printers without a filament changer)
therefore knows how the pieces go together. Mica reads that placement, keeps it, saves it, and
**Assemble** puts the pieces together as one object, each piece a part with its own tool: the
whole model in one print on a tool changer. The result comes as a card with *Undo* ("Assembled
15 pieces into 2 objects"); when something is not carried over (painted supports) the card
says so and stays until closed.

Code: `crates/mica-gui/src/assembly.rs` (placement, groups, Assemble), the reader and writer in
`crates/mica-core/src/threemf/metadata.rs` and `write.rs`. Assemble is adapted from Orca's
(`ObjectList::merge`); the rest is original.

## In the file

`Metadata/model_settings.config` of an Orca / Bambu 3MF ends with

```xml
<assemble>
 <assemble_item object_id="2" instance_id="0" transform="1 0 0 0 1 0 0 0 1 0 0 25" offset="0 0 25" />
 …
</assemble>
```

`transform` places the object's own coordinates (the same ones the build item's transform
places on the bed) in the assembly, as 3MF writes a matrix (column by column). `offset` is
Orca's offset to the assembly, used for its explode slider; Mica writes the transform's
translation there. PrusaSlicer's 3MF has no assembly.

- **Reading** (`threemf::Instance::assembly`): every item that names a known object and
  instance; an item that does not, or a broken one, is skipped (Orca refuses the file; the
  assembly is only a view).
- **In the editor** (`scene::Object::assembly`): the transform from the object's mesh to the
  assembly, `A · B⁻¹` (`A` the assembly transform, `B` the build transform the mesh was placed
  with). Moving, turning or scaling the object on its plate does not change it; a cut or split
  makes new objects without one.
- **Saving** as an OrcaSlicer project writes an item for every instance that has one, in the
  saved file's object coordinates (`assembly · G⁻¹ · T(−plate origin) · saved transform`). A
  PrusaSlicer project drops it.

## Assemble

Right-click a piece › **Assemble**, or **Assemble** on the notice that opening such a project
shows ("N pieces can be assembled"). One undo step.

- **Which pieces**: two or more selected pieces: those. Otherwise the pieces that touch in the
  assembly (their boxes within 0.5 mm, chained), across every plate: the right-clicked piece's
  group, or, from the notice, every group. A piece that touches nothing stays as it is.
- **The result**, per group: one object named after its biggest piece ("base assembly" for a `base.stl`),
  standing as the assembly has it, on the bed where the biggest piece was (on that piece's
  plate). The biggest piece is its body, as it was (its parts, tools and painting); every model
  part of every other piece becomes a **part** of it (a model volume) printing with that piece's
  tool (its `extruder`, kept when the part had its own). The parts can be selected (in the
  object list, or a click on them with the object selected) and moved, turned or snapped like
  any part, so a piece the file placed wrong is put right afterwards. The pieces' modifiers,
  negative and support volumes come along; object settings are merged, the biggest piece's
  first (Orca's merge). Height ranges, a variable layer height, brim ears and the other pieces'
  painting (painted supports for printing a piece flat, say) do not carry over (the
  status line says which).
- Once the pieces are assembled the import's notice goes.

An object's size, footprint (arrange) and lowest point (drop to bed, the bed checks) include
its model parts (`Object::model_parts`), not only its body: they print.

The 3D view draws a part that prints with a tool of its own solid, in that tool's colour: a
movable part (`assembly::volume_tool`) like an object, a model part of a 3MF object
(`Object::part_tools`) as a layer under any painting. So a multi-part model looks as it prints.

Orca's own Assemble (right-click two objects) merges the objects where they lie on the plate;
putting the pieces where its assembly view has them takes its Assemble tool, face by face.
Mica's takes the file's placement directly.

## Depth in the 3D view

An assembled model is tall, and zoomed in the eye is often inside its box, where the near plane
cannot follow the content. The renderer therefore draws with reversed depth
(`Camera::gpu_matrix`: near → 1, far → 0, tests `GreaterEqual`, cleared to 0, positive depth
bias for paint), which keeps the bed's layers 0.02 mm apart distinct at any zoom; CPU picking
and projection keep the ordinary matrix.

## Snap to face

For pieces without an assembly placement (a set of STLs), or a piece the file placed wrong.
The **Snap to face** toolbar button (next to Lay on face), **J**, right-click › **Snap to
face…** or Edit › Snap to face starts it; no selection is needed. Every flat face that can be
picked is tinted (those of at least 5 mm²: on a sculpted surface each triangle is its own tiny
"face", and snapping one of those turns the piece at random, so they are not offered; the hint
line says "Not a flat face" over them). Click a tinted face of the piece to move (it lights up
teal), then the flat face it goes against. The piece turns so the faces meet, opposite each
other, the first face's centre on the second's. A card in place of the Move card shows the two
steps, *Pick again* for the first face and *Snap here* for the suggested match; the mode's
instructions stay in the hint line (no status message covers them). Esc drops the first face,
again leaves; J or another tool leaves too. One undo step.

- **A face** is the flat region around the clicked triangle: neighbours within 1° of its
  normal and 0.02 mm of its plane (`snap::flat_region`, over an edge adjacency cached per
  mesh). Its centre is the area-weighted centroid, so a cut face with a socket in it centres on
  its outline. The face under the pointer is highlighted before the click.
- **Its match**: after the first click Mica looks for the face it most likely goes against
  (`snap::find_mate`): a flat face of another piece on the plate, of a similar area (half to
  twice), not already taken (no other piece's face lies on it, opposite), whose outline
  matches within 0.5 mm on average at the best turn; a smaller area difference breaks ties.
  The two sides of a cut share their outline, so on a split model this is the socket the
  piece came out of; on a sculpted figure, the small glue tabs, not the large visible flats.
  It is lit magenta and **Enter** snaps there; clicking any other face still works. The
  regions are found once per mesh and cached (about 0.1 s for a 400k-triangle figure).
- **What moves**: a part onto its own object (body or another part) moves. A whole object, or
  a part of another object, becomes a **part** of the object it snaps to, keeping its tool:
  an object on its own always rests on the bed, a part can sit anywhere. The object's body
  cannot move against its own parts (pick the part first).
- Two faces leave one thing open: the turn about the shared axis. Snap picks the turn where
  the two outlines match best (`snap::fitted_transform`): the outlines' open edges, about 200
  points each, compared at every 2° and refined to 0.1° by the mean distance to the nearest
  point. The two sides of a cut have the same outline, so they land on each other. When the
  faces differ (a round face, a different shape) the notice after a snap has **Turn 90° left /
  right** (each an undo step); finer adjustments with the part's rotate gizmo.
- The 3D view shows each plate shifted by its place in the plate grid; the picked faces are
  taken back into the plate's frame before the snap.

The idea is Orca's Assemble tool ("Face and face assembly", `GLGizmoAssembly`); the code is
Mica's own (`crates/mica-gui/src/snap.rs`).

## Headless screenshot

```sh
B=./target/release/mica-gui
$B --screenshot out/work/assembled.png project.3mf --printer 'Snapmaker U1 (0.4 nozzle)' --command assemble
```

`--command assemble` runs Assemble on the selection (nothing selected after opening: every group, as the notice does); `--command snap` starts Snap to face (then `--click X,Y` twice).
