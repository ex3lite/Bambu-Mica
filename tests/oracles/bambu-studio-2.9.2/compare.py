#!/usr/bin/env python3
"""Measure unmodified, light-theme, top-view Prepare client frames. Requires Pillow."""

import argparse
import json
from itertools import groupby
from pathlib import Path

from PIL import Image, ImageChops


def longest_interval(coords):
    groups = groupby(enumerate(coords), key=lambda item: item[1] - item[0])
    runs = [[value for _, value in items] for _, items in groups]
    if not runs:
        raise ValueError('Could not locate the bed in this frame')
    best = max(runs, key=len)
    return best[0], best[-1] + 1


def sheet_body(image):
    # Scan through the sheet body, away from the protruding handle, excluded area and controls.
    # The median is dark on the body across multiple grid cells even at antialiased grid lines.
    w, h = image.size
    pixels = image.load()
    rows = range(int(0.41 * h), int(0.61 * h), 3)
    left, right = longest_interval(x for x in range(int(0.43 * w), w)
        if sum(max(pixels[x, y]) < 160 for y in rows) > len(rows) * 0.55)
    cols = range(left + int((right - left) * 0.20), left + int((right - left) * 0.32), 2)
    top, bottom = longest_interval(y for y in range(int(0.18 * h), h)
        if sum(max(pixels[x, y]) < 160 for x in cols) > len(cols) * 0.55)
    return left, top, right, bottom


def pixels_within(diff, tolerance):
    r, g, b = diff.split()
    counts = ImageChops.lighter(r, ImageChops.lighter(g, b)).histogram()
    return round(100 * sum(counts[:tolerance + 1]) / sum(counts), 2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('reference', type=Path)
    parser.add_argument('candidate', type=Path)
    args = parser.parse_args()
    a = Image.open(args.reference).convert('RGB')
    b = Image.open(args.candidate).convert('RGB')
    if a.size != b.size:
        parser.error(f'Client sizes differ: {a.size} vs {b.size}')
    original, candidate = sheet_body(a), sheet_body(b)
    diff = ImageChops.difference(a, b)
    edges = [c - r for r, c in zip(original, candidate)]
    result = {'client_size': a.size, 'reference_sheet_xyxy': original,
              'candidate_sheet_xyxy': candidate, 'edge_delta_px': edges,
              'client_exact_pixel_percent': pixels_within(diff, 0),
              'client_within_8_rgb_percent': pixels_within(diff, 8),
              'sheet_within_8_rgb_percent': pixels_within(diff.crop(original), 8)}
    print(json.dumps(result, indent=2))
    return int(max(map(abs, edges)) > 1)


if __name__ == '__main__':
    raise SystemExit(main())
