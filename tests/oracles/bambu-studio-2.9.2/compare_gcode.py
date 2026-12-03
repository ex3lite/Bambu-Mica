#!/usr/bin/env python3
"""Compare a single-filament cube sliced by Studio and Mica. Writes a JSON report.

Source for preview modes and role/layer markers: BambuStudio 23a3375893,
src/libslic3r/GCode/GCodeProcessor.cpp and ExtrusionEntity.cpp. Mica's additional
role names come from crates/mica-core/src/toolpath.rs. This reads the same
motion commands for the cube without executing vendor firmware branches. The XYZ
bounds describe deposited centerlines in machine coordinates. Summed E covers
those moves only; declared_filament_mm is the slicer's own whole-file statistic.
timelapse_return_z compares commanded Z at block entry, block exit, return travel
and first model deposition. It reads once with every listed move in the tagged
region included and once with the whole region bypassed.
"""
import argparse
import hashlib
import json
import math
import re
from collections import Counter
from dataclasses import dataclass
from decimal import Decimal
from itertools import zip_longest
from pathlib import Path

ROLES = {
    "Outer wall": "wall.outer", "External perimeter": "wall.outer",
    "Inner wall": "wall.inner", "Perimeter": "wall.inner",
    "Overhang wall": "wall.overhang", "Overhang perimeter": "wall.overhang",
    "Sparse infill": "fill.sparse", "Internal infill": "fill.sparse",
    "Internal solid infill": "fill.solid", "Solid infill": "fill.solid",
    "Top surface": "fill.top", "Top solid infill": "fill.top",
    "Floating vertical shell": "fill.floating_shell", "Bottom surface": "fill.bottom", "Gap infill": "fill.gap", "Gap fill": "fill.gap",
    "Bridge": "fill.bridge", "Bridge infill": "fill.bridge", "Ironing": "ironing",
}
NON_MODEL = {"", "Custom", "Skirt", "Brim", "Skirt/Brim", "Prime tower", "Wipe tower",
             "Support", "Support interface", "Support material", "Support material interface"}
REPORTED_LENGTH = re.compile(r"(?:total filament length|filament used) \[mm\]\s*[:=]\s*(\d+(?:\.\d+)?)$")
ARG = re.compile(r"([XYZEFIJR])([-+]?(?:\d+(?:\.\d*)?|\.\d+))")
FEATURE = re.compile(r"(?:FEATURE|TYPE):\s*(.+)")
XYZ = "XYZ"
NUMERIC_ARG = re.compile(r"([A-Z])([-+]?(?:\d+(?:\.\d*)?|\.\d+))")
NUMERIC_COMMANDS = set("G0 G1 G2 G3 G20 G21 G28 G90 G91 G92 M73 M82 M83 M104 M106 "
                       "M107 M109 M140 M190 M201 M203 M204 M205 M220 M221 M400 M900".split())


def command_key(op, args):
    """Normalize numeric spelling on ordinary commands; preserve opaque vendor payloads."""
    if op not in NUMERIC_COMMANDS:
        return (op, args)
    tokens = [op]
    for arg in args.split():
        if match := NUMERIC_ARG.fullmatch(arg):
            number = Decimal(match[2])
            arg = match[1] + (format(number.normalize(), "f") if number else "0")
        tokens.append(arg)
    return tuple(tokens)



def arc_bounds_points(start, end, values, clockwise):
    """Include extrema *on* a G17 arc, using offsets from its start as in Studio."""
    if "R" in values or not ("I" in values or "J" in values):
        raise ValueError("the cube oracle supports center-offset XY arcs only")
    i, j = values.get("I", 0.0), values.get("J", 0.0)
    cx, cy = start[0] + i, start[1] + j
    radius = math.hypot(i, j)
    direction = -1 if clockwise else 1
    angle0 = math.atan2(start[1] - cy, start[0] - cx)
    angle1 = math.atan2(end[1] - cy, end[0] - cx)
    sweep = (direction * (angle1 - angle0)) % math.tau
    if start[:2] == end[:2]:
        sweep = math.tau
    for angle in (0, math.pi / 2, math.pi, 3 * math.pi / 2):
        if (direction * (angle - angle0)) % math.tau <= sweep:
            yield (cx + radius * math.cos(angle), cy + radius * math.sin(angle), start[2])


@dataclass
class Entry:
    line: int
    text: str
    value: object


def record(entry):
    return vars(entry) if entry else None


def first_difference(left, right):
    for index, (a, b) in enumerate(zip_longest(left, right), 1):
        if a is None or b is None or a.value != b.value:
            return {"index": index, "studio": record(a), "mica": record(b)}
    return None


def timelapse_blocks(lines):
    """Match complete SKIPPABLE regions which contain the exact timelapse tag."""
    blocks = {}
    start = None
    has_camera = False
    for number, line in enumerate(lines, 1):
        comment = line.strip()
        if not comment.startswith(";"):
            continue
        tag = comment[1:].strip()
        if tag == "SKIPPABLE_START":
            start, has_camera = number, False
        elif tag == "SKIPTYPE: timelapse":
            has_camera = True
        elif tag == "SKIPPABLE_END":
            if start is not None and has_camera:
                blocks[start] = number
            start = None
        elif tag in ("CHANGE_LAYER", "LAYER_CHANGE", "MACHINE_END_GCODE_START"):
            start = None
    return blocks


def measure(path, *, skip_timelapse_blocks=False):
    data = path.read_bytes()
    lines = data.decode("utf-8-sig").splitlines()
    blocks = timelapse_blocks(lines)
    camera_returns = []
    camera = None
    block_end = 0
    block_on_layer = 0
    commands, moves, heights = [], [], []
    roles = Counter()
    xyz = dict.fromkeys(XYZ, 0.0)
    origin = xyz.copy()
    extrusion = feed = total_e = 0.0
    scale = 1.0
    relative_xyz = relative_e = wiping = absolute_arc_center = False
    plane = "G17"
    printed_arcs = 0
    layer = 0
    feature = ""
    bounds = [[float("inf"), float("-inf")] for _ in XYZ]
    first_layer_at = last_move_at = None
    machine_start = machine_end = None
    last_custom_at = 0
    output = {"sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data)}
    for number, line in enumerate(lines, 1):
        code, _, comment = line.partition(";")
        code, comment = code.strip(), comment.strip()
        if number in blocks and layer:
            block_end = blocks[number]
            block_on_layer += 1
            camera = {"layer": layer, "block_on_layer": block_on_layer,
                      "before_block_z_mm": round(xyz["Z"], 6), "block_exit_z_mm": None,
                      "return_z_changes_mm": [], "travel_z_spans_mm": [], "first_deposition_z_mm": None}
            camera_returns.append(Entry(number, line.strip(), camera))
        elif number == block_end and camera is not None:
            camera["block_exit_z_mm"] = round(xyz["Z"], 6)
        elif skip_timelapse_blocks and number < block_end:
            continue
        if not code:
            if match := re.fullmatch(r"model printing time: ([^;]+); total estimated time: (.+)", comment):
                output["declared_model_time"] = match[1]
                output["declared_total_time"] = match[2]
            if match := re.fullmatch(r"total filament weight \[g\]\s*:\s*(\d+(?:\.\d+)?)", comment):
                output["declared_filament_g"] = float(match[1])
            if match := REPORTED_LENGTH.fullmatch(comment):
                output["declared_filament_mm"] = float(match[1])
            if comment in ("CHANGE_LAYER", "LAYER_CHANGE"):
                layer += 1
                camera = None
                block_on_layer = 0
                feature = ""
                if first_layer_at is None:
                    first_layer_at = len(commands)
            elif match := FEATURE.fullmatch(comment):
                feature = match[1]
                if feature == "Custom":
                    last_custom_at = len(commands)
            elif comment == "MACHINE_START_GCODE_END":
                machine_start = commands[last_custom_at:].copy()
            elif comment == "MACHINE_END_GCODE_START":
                machine_end = len(commands)
                feature = ""
                camera = None
            elif comment == "CUSTOM_GCODE":
                feature = ""
            elif comment in ("WIPE_START", "WIPE_END"):
                wiping = comment == "WIPE_START"
            continue

        op, *rest = code.split(maxsplit=1)
        args = rest[0] if rest else ""
        commands.append(Entry(number, code, command_key(op, args)))
        values = {k: float(v) * scale for k, v in ARG.findall(args)}
        if op in ("G20", "G21"):
            scale = 25.4 if op == "G20" else 1.0
        elif op in ("G90", "G91"):
            relative_xyz = op == "G91"
        elif op in ("G17", "G18", "G19"):
            plane = op
        elif op in ("G90.1", "G91.1"):
            absolute_arc_center = op == "G90.1"
        elif op in ("M82", "M83"):
            relative_e = op == "M83"
        elif op == "G92":
            if not args:
                origin = xyz.copy()
                extrusion = 0.0
            for axis in XYZ:
                if axis in values:
                    origin[axis] = xyz[axis] - values[axis]
            if "E" in values:
                extrusion = values["E"]
        elif op in ("G0", "G1", "G2", "G3", "G28"):
            if op == "G28":
                axes = [a for a in XYZ if a in args] or list(XYZ)
                values = {a: 0.0 for a in axes}
            start = tuple(xyz.values())
            for axis in XYZ:
                if axis in values:
                    xyz[axis] = values[axis] + (xyz[axis] if relative_xyz else origin[axis])
            end = tuple(xyz.values())
            feed = values.get("F", feed)
            amount = 0.0
            if "E" in values:
                amount = values["E"] if relative_e or relative_xyz else values["E"] - extrusion
                extrusion += amount
            on_return = camera is not None and number > block_end
            arc = op in ("G2", "G3")
            if on_return:
                z0, z1 = round(start[2], 6), round(end[2], 6)
                if z0 != z1:
                    camera["return_z_changes_mm"].append(z1)
                if amount <= 0 and (start[:2] != end[:2] or arc):
                    spans = camera["travel_z_spans_mm"]
                    if not spans or spans[-1] != [z0, z1]:
                        spans.append([z0, z1])
            if not layer or wiping or amount <= 0 or feature in NON_MODEL:
                continue
            if feature not in ROLES:
                raise ValueError(f"{path}:{number}: unknown deposition role {feature!r}")
            if start[:2] == end[:2] and not arc:
                continue
            if end[2] != start[2]:
                raise ValueError(f"{path}:{number}: non-planar deposition")
            role = ROLES[feature]
            z = round(end[2], 6)
            if on_return:
                camera["first_deposition_z_mm"] = z
                camera = None
            if not heights or heights[-1].value != z:
                heights.append(Entry(number, code, z))
            if arc and (plane != "G17" or absolute_arc_center):
                raise ValueError(f"{path}:{number}: unsupported model arc plane or center mode")
            points = [start, end]
            if arc:
                points.extend(arc_bounds_points(start, end, values, op == "G2"))
                printed_arcs += 1
            for point in points:
                for extent, value in zip(bounds, point):
                    extent[0] = min(extent[0], value)
                    extent[1] = max(extent[1], value)
            # Round only the derived physical values for comparisons (XYZ and E mm, F mm/min).
            # All literal command text, vendor operations and its source line remain available.
            physical = {"role": role, "start_xyz_mm": [round(x, 6) for x in start],
                        "end_xyz_mm": [round(x, 6) for x in end], "e_mm": round(amount, 6),
                        "f_mm_min": round(feed, 6)}
            if arc:
                physical["arc"] = {"direction": op, "ij_mm": [values.get("I", 0), values.get("J", 0)]}
            moves.append(Entry(number, code, physical))
            roles[role] += 1
            total_e += amount
            last_move_at = len(commands)
    if not moves:
        raise ValueError(f"{path}: no tagged cube deposition found")
    output.update(command_count=len(commands), marked_layers=layer, printed_z_count=len(heights),
                  first_z_mm=heights[0].value, last_z_mm=heights[-1].value,
                  deposition_axes_minmax_mm=[[round(n, 6) for n in pair] for pair in bounds],
                  extrusion_moves=len(moves), arc_extrusion_moves=printed_arcs, summed_deposition_e_mm=round(total_e, 5),
                  first_deposition=record(moves[0]), moves_by_role=dict(sorted(roles.items())))
    literal = [Entry(c.line, c.text, c.text) for c in commands]
    sections = {"literal_commands": literal, "executable_commands": commands,
                "commands_except_display_progress": [c for c in commands if c.value[0] != "M73"],
                "reported_layer_numbers": [c for c in commands if c.value[0] == "M73"
                                           and any(t.startswith("L") for t in c.value[1:])],
                "before_first_layer": commands[:first_layer_at],
                "after_last_model_move": commands[last_move_at:], "printed_z": heights,
                "model_moves": moves, "timelapse_returns": camera_returns}
    heaters = {"M104", "M109", "M140", "M190"}
    for phase in ("before_first_layer", "after_last_model_move"):
        sections[phase + "_heaters"] = [c for c in sections[phase] if c.value[0] in heaters]
    # Studio marks the end of startup and beginning of shutdown with explicit comments;
    # if another export omits the markers, retain that fact instead of guessing boundaries.
    sections["tagged_machine_start"] = machine_start
    sections["tagged_machine_end_through_trailer"] = None if machine_end is None else commands[machine_end:]
    for name in ("tagged_machine_start", "tagged_machine_end_through_trailer"):
        block = sections[name]
        sections[name + "_except_display_progress"] = (
            [c for c in block if c.value[0] != "M73"] if block is not None else None
        )
    return output, sections


def compare_walls(studio_moves, mica_moves):
    """Align the role, order and direction of wall moves at the exported precision."""
    reports = {}
    for role in ("wall.inner", "wall.outer", "wall.overhang"):
        left = [e.value for e in studio_moves if e.value["role"] == role]
        right = [e.value for e in mica_moves if e.value["role"] == role]
        if not (left or right):
            continue
        matching = [(a, b) for a, b in zip(left, right) if all(
            a.get(key) == b.get(key) for key in ("start_xyz_mm", "end_xyz_mm", "arc")
        )]
        reports[role] = {
            "studio_count": len(left), "mica_count": len(right),
            "same_ordered_geometry": len(matching),
            "max_abs_e_diff_mm_on_matching_segments": round(max(
                (abs(a["e_mm"] - b["e_mm"]) for a, b in matching), default=0.0), 6)
                if matching else None,
        }
    return reports


def final_top_lines(studio_moves, mica_moves):
    """Linear top-surface depositions on the last printed layer, in file order."""
    def face(moves):
        top = max((entry.value['end_xyz_mm'][2] for entry in moves), default=None)
        return [entry.value for entry in moves if entry.value['role'] == 'fill.top'
                and entry.value['end_xyz_mm'][2] == top and 'arc' not in entry.value]

    def endpoints(line):
        return tuple(line['start_xyz_mm']), tuple(line['end_xyz_mm'])

    left, right = face(studio_moves), face(mica_moves)
    a, b = [endpoints(line) for line in left], [endpoints(line) for line in right]
    undirected_a = Counter(tuple(sorted(segment)) for segment in a)
    undirected_b = Counter(tuple(sorted(segment)) for segment in b)
    # Endpoints are rounded to the source file's mm precision. Compare the
    # corresponding start and end separately, preserving order and direction.
    axis_errors = [
        round(max(abs(x - y) for p, q in zip(first, second)
                  for x, y in zip(p, q)), 6)
        for first, second in zip(a, b)
    ]
    return {
        'studio_lines': len(left), 'mica_lines': len(right),
        'same_endpoints_either_direction': sum((undirected_a & undirected_b).values()),
        'same_direction_and_position_in_sequence': sum(x == y for x, y in zip(a, b)),
        'ordered_endpoints_within_0_001_mm_per_axis': sum(error <= 0.001 for error in axis_errors),
        'max_ordered_endpoint_axis_error_mm': max(axis_errors, default=None),
        'studio_feedrates_mm_min': sorted({line['f_mm_min'] for line in left}),
        'mica_feedrates_mm_min': sorted({line['f_mm_min'] for line in right}),
    }


def compare_timelapse_returns(studio, mica):
    """Compare commanded Z in mm, pairing each complete return by layer and occurrence."""
    def by_layer(entries):
        return {(e.value["layer"], e.value["block_on_layer"]): e for e in entries}

    left, right = by_layer(studio), by_layer(mica)
    result = {"studio_blocks": len(left), "mica_blocks": len(right), "paired_complete_returns": 0,
              "identical_z_returns": 0, "same_before_block_z": 0, "same_block_exit_z": 0,
              "same_first_deposition_z": 0, "first_difference": None}
    for key in sorted(left.keys() | right.keys()):
        a, b = left.get(key), right.get(key)
        if (a and b and a.value["first_deposition_z_mm"] is not None
                and b.value["first_deposition_z_mm"] is not None):
            result["paired_complete_returns"] += 1
            for name in ("before_block_z", "block_exit_z", "first_deposition_z"):
                result["same_" + name] += a.value[name + "_mm"] == b.value[name + "_mm"]
            if a.value == b.value:
                result["identical_z_returns"] += 1
                continue
        if result["first_difference"] is None:
            result["first_difference"] = {"studio": record(a), "mica": record(b)}
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("studio", type=Path)
    parser.add_argument("mica", type=Path)
    args = parser.parse_args()
    studio, a = measure(args.studio)
    mica, b = measure(args.mica)
    # These are two static traces: all listed commands in the marked region, or
    # the whole marked region bypassed. A1 mini also tags head_wrap_detect in it.
    # Firmware flag choices, implicit vendor moves and bed compensation are unknown.
    included = compare_timelapse_returns(a.pop("timelapse_returns"), b.pop("timelapse_returns"))

    def skipped_returns(path):
        _, sections = measure(path, skip_timelapse_blocks=True)
        return sections["timelapse_returns"]

    skipped = compare_timelapse_returns(skipped_returns(args.studio), skipped_returns(args.mica))
    comparisons = {}
    for name in a:
        left, right = a[name], b[name]
        result = {"studio_count": len(left) if left is not None else None,
                  "mica_count": len(right) if right is not None else None}
        if left is not None and right is not None:
            result["first_difference"] = first_difference(left, right)
        comparisons[name] = result
    print(json.dumps({"studio": studio, "mica": mica, "walls": compare_walls(a["model_moves"], b["model_moves"]),
                      "final_layer_top_lines": final_top_lines(a["model_moves"], b["model_moves"]),
                      "sections": comparisons, "timelapse_return_z": {
                          "tagged_block_included": included, "tagged_block_skipped": skipped}}, indent=2))


if __name__ == "__main__":
    main()
