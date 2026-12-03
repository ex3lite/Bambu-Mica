#!/usr/bin/env python3
"""Reconstruct the first sparse layer's wall connections for the two saved cube20 profiles."""
import argparse
import json
import math
import re
import struct
from pathlib import Path

from measure_cube_grid import sparse_layers


def f32(x):
    return struct.unpack('f', struct.pack('f', x))[0]


def round_coord(x):
    return math.floor(x + 0.5) if x >= 0 else math.ceil(x - 0.5)


def model_bounds_xy(stl):
    data = stl.read_bytes()
    triangles = list(struct.iter_unpack('<12fH', data[84:]))
    vertices = {tuple(t[i:i + 3]) for t in triangles for i in (3, 6, 9)}
    if len(vertices) != 8 or any(len(set(axis)) != 2 for axis in zip(*vertices)):
        raise ValueError(f'{stl}: expected an axis-aligned box')
    x, y, _ = zip(*vertices)
    return [(min(x), max(x)), (min(y), max(y))]


def boundary(cfg, box, studio):
    scale = 100_000 if studio else 1_000_000  # Integer coordinates per mm.
    height = f32(float(cfg['layer_height']))

    def spacing(key):
        width = f32(float(cfg[key]))
        reduction = height * f32(1 - math.pi / 4)
        return f32(width - (f32(reduction) if studio else reduction))

    outer = int(f32(float(cfg['outer_wall_line_width'])) * scale)
    inner = int(spacing('inner_wall_line_width') * scale)
    solid = int(spacing('internal_solid_infill_line_width') * scale)
    wall_step = (spacing('outer_wall_line_width') + spacing('inner_wall_line_width')) / 2
    wall_step = int(f32(f32(wall_step) / f32(1 / scale))) if studio else round_coord(wall_step * scale)
    inset = inner // 2
    overlap = float(cfg['infill_wall_overlap'].removesuffix('%')) / 100
    overlap = int(overlap * (inset + (solid // 2 if studio else solid / 2)))
    # The two signed offsets implement opening (removing thin regions) for the inner wall and fill area.
    wall_opening = int(inner * 0.6) / 2 - 1
    fill_opening = int(solid * 0.6) / 2
    offsets = [-outer / 2, -wall_step - wall_opening, wall_opening,
               -inset + overlap - fill_opening, fill_opening]
    sparse_spacing = spacing('sparse_infill_line_width')
    fill_offset = int(-sparse_spacing * scale / 2)
    bounds = []
    for low, high in box:
        low, high = round_coord(low * scale), round_coord(high * scale)
        center = (low + high) // 2
        if studio:
            low, high = low - center, high - center
        for offset in offsets:
            low, high = round_coord(low - offset), round_coord(high + offset)
        if not studio:
            low, high = low - center, high - center
        bounds.append((low - fill_offset, high + fill_offset))
    (left, right), (bottom, top) = bounds
    corners = [(left, bottom), (right, bottom), (right, top), (left, top)]
    return scale, corners, sparse_spacing


def scanlines(corners, cfg, scale, spacing):
    density = f32(float(cfg['sparse_infill_density'].removesuffix('%')) / 100)
    step = int(spacing * scale / (density / 2))
    base = f32(f32(math.radians(float(cfg['infill_direction']))) + f32(math.pi / 2))
    lines = []
    for angle in (base, f32(base + f32(math.pi / 2))):
        sin, cos = math.sin(angle), math.cos(angle)
        ring = [(round_coord(cos * x + sin * y), round_coord(cos * y - sin * x)) for x, y in corners]
        xs = [p[0] for p in ring]
        for k in range(math.ceil(min(xs) / step), math.floor(max(xs) / step) + 1):
            x = k * step
            ys = [round_coord(ay + (by - ay) * (x - ax) / (bx - ax))
                  for (ax, ay), (bx, by) in zip(ring, ring[1:] + ring[:1])
                  if ax != bx and min(ax, bx) <= x <= max(ax, bx)]
            if ys and min(ys) != max(ys):
                lines.append([(round_coord(cos * x - sin * y), round_coord(sin * x + cos * y))
                              for y in (min(ys), max(ys))])
    return lines


def joins(lines, corners):
    ends = [p for line in lines for p in line]
    points = ends + corners
    # The four straight sides permit circular ordering of endpoints without Studio's EdgeGrid.
    ring = sorted(range(len(points)), key=lambda i: math.atan2(points[i][1], points[i][0]))
    position = {}
    length = 0.0
    for i, j in zip(ring, ring[1:] + ring[:1]):
        position[i] = length
        length += math.dist(points[i], points[j])
    ring = [i for i in ring if i < len(ends)]
    arcs = []
    for i, j in zip(ring, ring[1:] + ring[:1]):
        distance = position[j] - position[i]
        arcs.append((distance if distance >= 0 else length + distance, i, j))
    parent = list(range(len(lines)))

    def root(line):
        while line != parent[line]:
            line = parent[line]
        return line

    used, linked = set(), []
    for _, i, j in sorted(arcs):
        a, b = root(i // 2), root(j // 2)
        if a != b and i not in used and j not in used:
            parent[a] = b
            used.update((i, j))
            linked.append((ends[i], ends[j]))
    return linked


def compare_first_layer(path, box, studio):
    cfg = dict(re.findall(r'^; (\w+) = (.*)$', path.read_text(), re.M))
    required = {'sparse_infill_pattern': 'grid', 'wall_generator': 'classic', 'wall_loops': '2',
                'detect_thin_wall': '0', 'precise_outer_wall': '0', 'fill_multiline': '1', 'infill_direction': '45'}
    if any(cfg.get(k) != v for k, v in required.items()):
        raise ValueError(f'{path}: expected the saved two-wall cube profile')
    scale, corners, spacing = boundary(cfg, box, studio)
    lines = scanlines(corners, cfg, scale, spacing)
    linked = joins(lines, corners)
    _, layers = sparse_layers(path)
    z = min(layers)
    segments = layers[z]
    diagonals = [(a, b) for a, b in segments if a[0] != b[0] and a[1] != b[1]]
    ends = {p for line in diagonals for p in line}
    center = [(min(axis) + max(axis)) / 2 for axis in zip(*ends)]
    observed = [s for s in segments if s not in diagonals and all(p in ends for p in s)]

    def normalized(segments, scale, offset):
        return sorted(tuple(sorted(tuple(round(v / scale - o, 3) for v, o in zip(p, offset))
                                   for p in segment)) for segment in segments)

    return {'z_mm': z, 'centered_scan_bounds_mm': [[v / scale for v in axis] for axis in zip(corners[0], corners[2])],
            'observed_wall_connections': len(observed), 'reconstructed_wall_connections': len(linked),
            'same_connections_xy': normalized(linked, scale, (0, 0)) == normalized(observed, 1, center),
            'same_diagonals_xy': normalized(lines, scale, (0, 0)) == normalized(diagonals, 1, center)}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('studio', type=Path)
    parser.add_argument('mica', type=Path)
    parser.add_argument('--legacy-mica', action='store_true',
                        help='compare an older Mica export made before Studio grid wall offsets')
    args = parser.parse_args()
    box = model_bounds_xy(Path(__file__).resolve().parents[2] / 'models/cube20.stl')
    result = {name: compare_first_layer(path, box, name == 'studio' or not args.legacy_mica)
              for name, path in [('studio', args.studio), ('mica', args.mica)]}
    print(json.dumps(result, indent=2))
    if not all(r['same_connections_xy'] and r['same_diagonals_xy'] for r in result.values()):
        raise SystemExit(1)
