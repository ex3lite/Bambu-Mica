# My filaments

The filaments the user owns, kept across projects: brand, name, material, colour (or colours),
translucency, TD, the filament profile it prints with, and notes. One click in a project
filament's colour square then sets that filament's profile and colour.

Code: `crates/mica-profiles/src/filament_library.rs` (the entries, the file, the catalogue and its
search, the profile suggestion), `crates/mica-gui/src/panels/my_filaments.rs` (the window, using a
filament, saving one), the colour popup in `crates/mica-gui/src/panels/colour.rs`. All original.

## Where it shows

- **Printer › My filaments…**: the window. The list on the left (search, a row per filament: its
  colours, brand and name, material and profile); on the right the selected filament's details,
  each change saved at once, or **+ Add filament**.
- **The filament's profile list** (the arrow next to its profile): one search at the top,
  focused when the list opens, filters both parts: a My filaments section with a row per
  filament (colours, name; muted when its profile is not for this printer, then only its colour
  is set), then the profiles. My filaments lists only the material of the filament's current
  profile; **All materials** shows the rest, for switching to another material. Recently used
  ones come first. A click sets the filament's profile and colour. The system profiles are
  grouped by material: the current material's group is open, the others wait as a row of
  links under the list ("ABS (21) · ASA (13) · …") that open them. A search lists every match
  of every material, also filaments the visible-filament list leaves out. The list never runs
  past the bottom of the window, so the footer links stay in reach.
- **The colour square**: a short row of at most 8 of the same material's filaments ("My PETG
  filaments"): the ones whose colour the linked printer reports as loaded, then the most
  recently used, then library order. **All N…** opens the profile list on its My filaments
  search. The entry the filament already is gets a ring; when it is none of them, **Save as my
  filament** keeps its profile, material, vendor and colour as a new entry and opens it for
  naming. **Manage…** opens the window.

Materials match by family (`filament_library::material_family`): variants are their base
material ("PLA+", "PLA Silk", "Silk PLA", "PLA-HS", "PLA Matte" are PLA; "PETG HF" is PETG;
"TPU-95A" is TPU; "PA12" and "Nylon" are PA), while filled ones are their own family ("PETG-CF",
"PETG Carbon Fiber" and "PETG CF" are PETG CF, not PETG: they need a hardened nozzle and other
settings). Picking a filament records when (`used`), for the ordering.

## Adding

**+ Add filament** searches the catalogue, an offline copy of
[SpoolmanDB](https://github.com/Donkie/SpoolmanDB) (MIT): 6112 filaments of 1.75 mm with their
manufacturer, name, material, colours (several for multi-colour ones), finish, pattern,
translucency and density. Every word must match the manufacturer, name, material, finish or
pattern; names starting with a word come first, then manufacturers that do. A click adds the
filament with a profile suggested from the ones this printer has
(`filament_library::suggest_profile`): of the same material family, one naming the brand, else a
generic one, else any; within those the one naming most of the material's words ("PLA Silk"
takes "Generic PLA Silk" over "Generic PLA"), then the shortest name. **Type one in** adds a blank entry.

SpoolmanDB has a field for TD but no entry fills it; TD is typed in (from a TD meter or
HueForge's list). Colour mixing (Dual wall, phase 2) will use it.

`scripts/update-spoolmandb.py` rebuilds the snapshot (keeps the 1.75 mm entries, drops the spool
fields and the duplicates that leaves, gzips it reproducibly); update the date in
`THIRD_PARTY.md` after.

## The file

`filaments.toml` next to the preferences, one `[[filament]]` table per entry, written atomically
under the shared-file lock like `recipes.toml`. A missing file is an empty library; a broken one
is a startup notice and is not saved over (the library then has no path). Entries without an id
or with a duplicate one get a fresh id when loaded.

```toml
[[filament]]
id = "f63f1a2b4c5d6"
brand = "Prusament"
name = "Prusa Galaxy Black"
material = "PLA"
colours = ["#3D3E3D"]
td = 0.6
profile = "Prusament PLA"
catalog_id = "prusament_pla_prusagalaxyblack_1000_175_n"
```

## Not yet

Spools (remaining weight) and reading a Spoolman server (read only first: its filaments and
spools, and a warning when a plate needs more than a spool has); the printer's loaded filaments
matched to library entries; TD in colour mixing.

## Headless screenshots

```sh
B=./target/release/mica-gui; P="--printer 'Snapmaker U1 (0.4 nozzle)'"
F="--my-filament 'prusament galaxy black pla' --my-filament 'polymaker panchroma red'"
eval $B --screenshot out/work/mf-list.png $P $F --my-filaments 1
eval $B --screenshot out/work/mf-add.png $P $F --my-filaments add:galaxy
eval $B --screenshot out/work/mf-popup.png tests/models/3DBenchy.stl $P $F --colour-popup 1
eval $B --screenshot out/work/mf-menu.png tests/models/3DBenchy.stl $P --filament "'2=Generic PETG'" $F --filament-menu 2
```

`--my-filament QUERY` adds the catalogue's best match (in memory, repeatable);
`--my-filaments list|add[:QUERY]|N` opens the window; `--colour-popup N` opens filament N's
colour popup, `--filament-menu N` its profile list.
