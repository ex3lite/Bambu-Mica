#!/usr/bin/env python3
"""Compare deposited gap-fill paths; --cube-grid also compares 45° grid on the square cube.

Paths use G-code machine coordinates (mm) at their exported precision. A chain stops at
a travel, extruder-only move, different deposition role, layer change or discontinuity.
A complete wall connector joins two successive grid diagonals in the same chain. The
boundary segments before its first or after its last diagonal are reported as free ends.
"""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
from itertools import zip_longest
import json
import math
from pathlib import Path

from compare_gcode import ARG, measure
from measure_cube_grid import geometry


@dataclass(frozen=True)
class Move:
    line: int
    start: tuple
    end: tuple
    arc: tuple
    e: float
    width: float | None
    feed: float
    top_moves_before: int

    def shape(self):
        return (self.start, self.end, self.arc)

    def witness(self):
        return dict(line=self.line, start_xy_mm=self.start, end_xy_mm=self.end,
                    arc_center_xy_direction=self.arc or None, e_mm=self.e,
                    width_mm=self.width, feed_mm_min=self.feed)

    def positions(self):
        """Sample printed centerlines at no more than 0.02 mm between samples."""
        if self.arc:
            cx, cy, direction = self.arc
            radius = math.hypot(self.start[0] - cx, self.start[1] - cy)
            angle = math.atan2(self.start[1] - cy, self.start[0] - cx)
            end_angle = math.atan2(self.end[1] - cy, self.end[0] - cx)
            sign = 1 if direction == 'G3' else -1
            sweep = math.tau if self.start == self.end else (sign * (end_angle - angle)) % math.tau
            length = radius * sweep
        else:
            length = math.dist(self.start, self.end)
        steps = max(1, math.ceil(length / 0.02))
        yield self.start
        for n in range(1, steps):
            t = n / steps
            if self.arc:
                a = angle + sign * sweep * t
                yield (cx + radius * math.cos(a), cy + radius * math.sin(a))
            else:
                yield tuple(v + t * (w - v) for v, w in zip(self.start, self.end))
        yield self.end


def reverse_shape(shape):
    start, end, arc = shape
    if arc:
        cx, cy, direction = arc
        arc = (cx, cy, 'G2' if direction == 'G3' else 'G3')
    return end, start, arc


def undirected_path(path):
    return min(path, tuple(reverse_shape(shape) for shape in reversed(path)))


def read(path):
    summary, sections = measure(path)
    moves = {entry.line: entry.value for entry in sections['model_moves']}
    layers = defaultdict(lambda: defaultdict(list))
    top_moves = Counter()
    active = width = printer = None
    for line_no, line in enumerate(path.read_text(encoding='utf-8-sig').splitlines(), 1):
        command, _, tag = line.partition(';')
        tag = tag.strip()
        if tag.startswith('printer_settings_id = '):
            printer = tag.partition('=')[2].strip()
        if tag.startswith(('LINE_WIDTH:', 'WIDTH:')):
            width = float(tag.partition(':')[2])
        move = moves.get(line_no)
        if move is None:
            op = command.split(maxsplit=1)
            if (op and op[0] in ('G0', 'G1', 'G2', 'G3', 'G28')
                    and (op[0] == 'G28' or any(a != 'F' for a, _ in ARG.findall(command)))):
                active = None
            if tag in ('CHANGE_LAYER', 'LAYER_CHANGE', 'WIPE_START'):
                active = None
            continue
        role = move['role']
        if role == 'fill.top':
            top_moves[move['end_xyz_mm'][2]] += 1
        if role not in ('fill.gap', 'fill.sparse'):
            active = None
            continue
        x, y, z = move['start_xyz_mm']
        start = (x, y)
        end = tuple(move['end_xyz_mm'][:2])
        arc = ()
        if 'arc' in move:
            i, j = move['arc']['ij_mm']
            arc = (round(x + i, 6), round(y + j, 6), move['arc']['direction'])
        chains = layers[role][z]
        if active != (role, z, start):
            chains.append([])
        chains[-1].append(Move(line_no, start, end, arc, move['e_mm'], width, move['f_mm_min'], top_moves[z]))
        active = (role, z, end)
    return summary['sha256'], printer, layers


def counts(left, right, canonical):
    a, b = [Counter(map(canonical, seq)) for seq in (left, right)]
    return dict(studio=len(left), mica=len(right),
                same_in_file_order=sum(a == b for a, b in zip(left, right)),
                shared_either_direction=sum((a & b).values()))


def first_difference(left, right):
    for index, (a, b) in enumerate(zip_longest(left, right), 1):
        if a is None or b is None or a.shape() != b.shape() or (a.e, a.width, a.feed) != (b.e, b.width, b.feed):
            return dict(index=index, studio=a.witness() if a else None, mica=b.witness() if b else None)
    return None


def first_chain_difference(left, right):
    def trace(chain):
        if chain is None:
            return None
        return dict(top_moves_before=chain[0].top_moves_before,
                    geometry=[m.shape() for m in chain])

    for index, (a, b) in enumerate(zip_longest(left, right), 1):
        sa, sb = trace(a), trace(b)
        if sa != sb:
            return dict(index=index, studio=sa, mica=sb)
    return None


def gap_metrics(chains):
    moves = [m for chain in chains for m in chain]
    widths = [m.width for m in moves if m.width is not None]
    return dict(gcode_moves=len(moves), chains=len(chains), arcs=sum(bool(m.arc) for m in moves),
                summed_e_mm=round(sum(m.e for m in moves), 6),
                widths_mm=[min(widths), max(widths)] if widths else None,
                widths_recorded_for=len(widths),
                top_depositions_preceding_each_chain=[c[0].top_moves_before for c in chains],
                feed_mm_min=sorted({m.feed for m in moves}))


def centerline_distance(a, b):
    """Directed sampled-to-polyline distance, including endpoints, independent of path order."""
    if not a or not b:
        return None
    def distance_sq(point, segment):
        (x, y), (dx, dy), squared = segment
        px, py = point[0] - x, point[1] - y
        t = min(1., max(0., (px * dx + py * dy) / squared)) if squared else 0.
        return (px - t * dx)**2 + (py - t * dy)**2

    edges = []
    for move in b:
        points = list(move.positions()) if move.arc else [move.start, move.end]
        for p, q in zip(points, points[1:]):
            dx, dy = q[0] - p[0], q[1] - p[1]
            edges.append((p, (dx, dy), dx**2 + dy**2))
    return round(math.sqrt(max(min(distance_sq(p, edge) for edge in edges)
                               for move in a for p in move.positions())), 6)


def gaps(left, right):
    rows = []
    for z in sorted(left.keys() | right.keys()):
        chains_a, chains_b = left.get(z, []), right.get(z, [])
        a, b = ([m for chain in chains for m in chain] for chains in (chains_a, chains_b))
        ga, gb = ([(m.shape(),) for m in side] for side in (a, b))
        pa, pb = ([tuple(m.shape() for m in chain) for chain in chains] for chains in (chains_a, chains_b))
        deposit = [Counter((undirected_path((m.shape(),)), m.e, m.width, m.feed)
                           for m in side if m.width is not None) for side in (a, b)]
        rows.append(dict(z_mm=z, studio=gap_metrics(chains_a), mica=gap_metrics(chains_b),
                         segments=counts(ga, gb, undirected_path), chains=counts(pa, pb, undirected_path),
                         identical_segment_geometry_e_width_feed=sum((deposit[0] & deposit[1]).values()),
                         sampled_centerline_max_mm=dict(studio_to_mica=centerline_distance(a, b),
                                                        mica_to_studio=centerline_distance(b, a)),
                         first_difference=first_difference(a, b),
                         first_chain_difference=first_chain_difference(chains_a, chains_b)))
    return rows


def grid(chains):
    paths, links, ends, wall_moves = [], [], [], []
    for chain in chains:
        if any(m.arc for m in chain):
            raise ValueError('--cube-grid expects a square cube with straight sparse grid')
        strokes = [m.shape() for m in chain]
        segments = [(a, b) for a, b, _ in strokes]
        diagonals, _ = geometry(segments)  # Reject other orientations in the cube oracle.
        ids = [i for i, segment in enumerate(segments) if segment in diagonals]
        if not ids:
            raise ValueError('sparse chain contains no diagonal')
        paths.append(tuple(strokes))
        # Include the two incident diagonals so a join to the wrong stroke is detectable.
        links.extend(tuple(strokes[a:b + 1]) for a, b in zip(ids, ids[1:]) if b > a + 1)
        if ids[0]:
            ends.append(tuple(strokes[:ids[0]]))
        if ids[-1] + 1 < len(strokes):
            ends.append(tuple(strokes[ids[-1] + 1:]))
        wall_moves.extend((stroke,) for segment, stroke in zip(segments, strokes) if segment not in diagonals)
    return dict(complete_joins=links, free_ends=ends, all_boundary_segments=wall_moves, chains=paths)


def compare_grid(left, right):
    totals, groups = defaultdict(Counter), {}
    first = None
    for z in sorted(left.keys() | right.keys()):
        a, b = grid(left.get(z, [])), grid(right.get(z, []))
        row = {key: counts(a[key], b[key], undirected_path) for key in a}
        for key, values in row.items():
            totals[key].update(values)
        if first is None and a != b:
            for key in ('complete_joins', 'free_ends', 'all_boundary_segments', 'chains'):
                for i, (x, y) in enumerate(zip_longest(a[key], b[key]), 1):
                    if x != y:
                        first = dict(z_mm=z, kind=key, index=i, studio=x, mica=y)
                        break
                if first:
                    break
        signature = tuple(tuple(values.values()) for values in row.values())
        groups.setdefault(signature, dict(z_mm=[], **row))['z_mm'].append(z)
    return dict(layers=sum(len(v['z_mm']) for v in groups.values()), total=totals,
                grouped_layers=list(groups.values()), first_difference=first)


def compare(studio, mica, *, cube_grid=False):
    a_sha, a_printer, a = read(studio)
    b_sha, b_printer, b = read(mica)
    if a_printer and b_printer and a_printer != b_printer:
        raise ValueError(f'printer profiles differ: {a_printer} / {b_printer}')
    report = dict(studio_sha256=a_sha, mica_sha256=b_sha, printer=a_printer or b_printer,
                  gap_by_layer=gaps(a['fill.gap'], b['fill.gap']))
    if cube_grid:
        if not a['fill.sparse'] and not b['fill.sparse']:
            raise ValueError('--cube-grid found no sparse infill in either input')
        report['cube_grid'] = compare_grid(a['fill.sparse'], b['fill.sparse'])
    return report


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('studio', type=Path)
    parser.add_argument('mica', type=Path)
    parser.add_argument('--cube-grid', action='store_true', help='also score wall connectors for cube20.stl')
    args = parser.parse_args()
    print(json.dumps(compare(args.studio, args.mica, cube_grid=args.cube_grid), indent=2))
