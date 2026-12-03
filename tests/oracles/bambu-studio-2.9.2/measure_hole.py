#!/usr/bin/env python3
"""Measure the circular outer-wall centerline in the 20 × 20 × 10 mm hole_block fixture."""
import argparse
import json
import math
from collections import defaultdict
from pathlib import Path

from compare_gcode import arc_bounds_points, measure


def hole_bounds(path):
    summary, sections = measure(path)
    x, y, _ = summary["deposition_axes_minmax_mm"]
    center = ((x[0] + x[1]) / 2, (y[0] + y[1]) / 2)
    if not all(18 < high - low <= 20.1 for low, high in (x, y)):
        raise ValueError(f"{path}: expected the centered 20 mm square fixture")

    points = defaultdict(list)
    for entry in sections["model_moves"]:
        move = entry.value
        if move["role"] != "wall.outer":
            continue
        start, end = move["start_xyz_mm"], move["end_xyz_mm"]
        xy_points = [start, end]
        if arc := move.get("arc"):
            i, j = arc["ij_mm"]
            xy_points.extend(arc_bounds_points(start, end, {"I": i, "J": j}, arc["direction"] == "G2"))
        # The nominal bore radius is 4 mm; even the nearest square edge is almost 10 mm out.
        if all(math.dist(p[:2], center) < 7 for p in xy_points):
            points[end[2]].extend(xy_points)

    layers = {}
    for entry in sections["printed_z"]:
        z = entry.value
        if z not in points:
            raise ValueError(f"{path}: no hole wall at Z={z}")
        x0, x1 = min(p[0] for p in points[z]), max(p[0] for p in points[z])
        y0, y1 = min(p[1] for p in points[z]), max(p[1] for p in points[z])
        layers[z] = {"span_x_mm": x1 - x0, "span_y_mm": y1 - y0,
                     "center_x_mm": (x1 + x0) / 2, "center_y_mm": (y1 + y0) / 2}
    return summary, layers


def compare(studio, mica):
    reference, left = hole_bounds(studio)
    candidate, right = hole_bounds(mica)
    if left.keys() != right.keys():
        raise ValueError("the two files have different printed Z positions")
    result = {"checked_layers": len(left), "studio_sha256": reference["sha256"],
              "mica_sha256": candidate["sha256"]}
    for key in next(iter(left.values())):
        at = max(left, key=lambda z: abs(left[z][key] - right[z][key]))
        result[key] = {"max_absolute_difference_mm": round(abs(left[at][key] - right[at][key]), 6),
                       "at_z_mm": at, "studio_mm": round(left[at][key], 6),
                       "mica_mm": round(right[at][key], 6)}
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("studio", type=Path)
    parser.add_argument("mica", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.studio, args.mica), indent=2))
