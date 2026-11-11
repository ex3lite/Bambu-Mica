# Assembly

Bambu Studio and OrcaSlicer projects keep two placements for every object: where it lies on
its plate to print, and where it sits in the assembled model (their assembly view). A model
split into pieces for gluing (one colour per piece, for printers without a filament changer)
therefore knows how the pieces go together. Mica reads that placement, keeps it, saves it, and
**Assemble** puts the pieces together as one object, each piece a part with its own tool: the
whole model in one print on a tool changer.

Code: `crates/mica-gui/src/assembly.rs` (placement, groups, Assemble), the reader and writer in
`crates/mica-core/src/threemf/metadata.rs` and `write.rs`. Assemble is adapted from Orca's
(`ObjectList::merge`); the rest is original.

## In the file

`Metadata/model_settings.config` of an Orca / Bambu 3MF ends with

```xml
<assemble>
 <assemble_item object_id="10" instance_id="0" transform="1 0 0 0 1 0 0 0 1 -1.59 -4.65 62.34" offset="-1.59 -4.65 -2.58" />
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
shows ("15 pieces can be assembled"). One undo step.

- **Which pieces**: two or more selected pieces: those. Otherwise the pieces that touch in the
  assembly (their boxes within 0.5 mm, chained), across every plate: the right-clicked piece's
  group, or, from the notice, every group. A piece that touches nothing stays as it is.
- **The result**, per group: one object named after its biggest piece ("Dale R01 assembly"),
  standing as the assembly has it, on the bed where the biggest piece was (on that piece's
  plate). Every model part of every piece becomes a part of it with the piece's tool (its
  `extruder`, kept when the part had its own); the pieces' painting, modifiers, negative and
  support volumes come along; object settings are merged, the biggest piece's first (Orca's
  merge). Height ranges, a variable layer height and brim ears were the pieces' own and do not
  carry over (the status line says so).
- The 3D view draws a part that prints with a tool of its own in that tool's colour
  (`Object::part_tools`, under any painting), so the assembled model looks as it prints.

Orca's own Assemble (right-click two objects) merges the objects where they lie on the plate;
putting the pieces where its assembly view has them takes its Assemble tool, face by face.
Mica's takes the file's placement directly. Face-to-face snapping for pieces without one is not
built yet.

## Headless screenshot

```sh
B=./target/release/mica-gui
$B --screenshot out/work/assembled.png project.3mf --printer 'Snapmaker U1 (0.4 nozzle)' --command assemble
```

`--command assemble` runs Assemble on the selection (nothing selected after opening: every group, as the notice does).
