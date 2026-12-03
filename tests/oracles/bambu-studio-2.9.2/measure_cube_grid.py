#!/usr/bin/env python3
"""Compare sparse grid geometry on the upright cube20 with a 45-degree infill angle."""
import argparse
import json
import math
from collections import Counter, defaultdict
from pathlib import Path

from compare_gcode import measure


def sparse_layers(path):
    summary, sections = measure(path)
    layers = defaultdict(list)
    for entry in sections["model_moves"]:
        move = entry.value
        if move["role"] != "fill.sparse":
            continue
        start, end = move["start_xyz_mm"], move["end_xyz_mm"]
        if "arc" in move or start[2] != end[2]:
            raise ValueError(f"{path}:{entry.line}: expected planar grid lines")
        layers[end[2]].append((tuple(start[:2]), tuple(end[:2])))
    if not layers:
        raise ValueError(f"{path}: no sparse infill")
    return summary["sha256"], layers


def geometry(segments):
    diagonals, boundary_lengths = Counter(), Counter()
    previous_end = None
    chains = 0
    for start, end in segments:
        chains += start != previous_end
        previous_end = end
        dx, dy = abs(start[0] - end[0]), abs(start[1] - end[1])
        if dx == 0 or dy == 0:
            boundary_lengths[round(math.dist(start, end), 3)] += 1
        elif math.isclose(dx, dy, abs_tol=0.002001):  # XY endpoints are printed to 0.001 mm.
            diagonals[start, end] += 1
        else:
            raise ValueError(f"unexpected grid segment {start} to {end}")
    points = [point for segment in segments for point in segment]
    return diagonals, {
        "moves": len(segments), "xy_contiguous_chains": chains,
        "diagonals": sum(diagonals.values()),
        "xy_bounds_mm": [[min(axis), max(axis)] for axis in zip(*points)],
        "axis_aligned_length_mm_counts": dict(sorted(boundary_lengths.items())),
        "first_xy_mm": points[0] if points else None,
        "last_xy_mm": points[-1] if points else None,
    }


def undirected(directed):
    counts = Counter()
    for endpoints, count in directed.items():
        counts[tuple(sorted(endpoints))] += count
    return counts


def direction_changes(previous, current):
    if undirected(previous) != undirected(current):
        return "diagonal_geometry_changed"
    if previous == current:
        return "same"
    if Counter({(b, a): n for (a, b), n in previous.items()}) == current:
        return "all_reversed"
    return "partly_reversed"


def compare(studio, mica):
    studio_sha, left = sparse_layers(studio)
    mica_sha, right = sparse_layers(mica)
    groups = Counter()
    diagonal_mismatches = []
    matching_paths = 0
    previous = {}
    transitions = {"studio": Counter(), "mica": Counter()}
    shared = same_direction = 0
    first = None
    for z in sorted(left.keys() | right.keys()):
        ref_diagonals, ref = geometry(left.get(z, []))
        new_diagonals, new = geometry(right.get(z, []))
        groups[ref["moves"], new["moves"]] += 1
        ref_geometry, new_geometry = undirected(ref_diagonals), undirected(new_diagonals)
        if ref_geometry != new_geometry:
            diagonal_mismatches.append(z)
        shared += sum((ref_geometry & new_geometry).values())
        same_direction += sum((ref_diagonals & new_diagonals).values())
        for name, diagonals in (("studio", ref_diagonals), ("mica", new_diagonals)):
            if name in previous and previous[name] and diagonals:
                transitions[name][direction_changes(previous[name], diagonals)] += 1
            previous[name] = diagonals
        if Counter(tuple(sorted(s)) for s in left.get(z, [])) == Counter(
            tuple(sorted(s)) for s in right.get(z, [])
        ):
            matching_paths += 1
        if first is None:
            first = {"z_mm": z, "studio": ref, "mica": new}
    return {
        "studio_sha256": studio_sha, "mica_sha256": mica_sha,
        "sparse_layers": len(left.keys() | right.keys()),
        "different_undirected_diagonals_at_z_mm": diagonal_mismatches,
        "shared_diagonals": {"same_direction": same_direction, "opposite_direction": shared - same_direction},
        "direction_between_sparse_heights": transitions,
        "layers_with_identical_undirected_segments_including_boundary": matching_paths,
        "moves_per_layer": [{"studio": a, "mica": b, "layers": count}
                            for (a, b), count in sorted(groups.items())],
        "first_sparse_layer": first,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("studio", type=Path)
    parser.add_argument("mica", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.studio, args.mica), indent=2))
