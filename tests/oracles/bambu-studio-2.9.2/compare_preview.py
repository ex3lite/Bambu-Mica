#!/usr/bin/env python3
"""Compare the registered 1440 × 941 orthographic Preview frames. Requires Pillow."""
import argparse
import hashlib
import json
from pathlib import Path

from PIL import Image, ImageChops
from compare import pixels_within


def part_bounds(image):
    # At this pose only the model has orange/red walls in this part of the build plate.
    roi = (150, 210, 785, 780)
    red, green, blue = image.crop(roi).split()
    red_bias = ImageChops.subtract(red, green).point(lambda value: 255 if value > 30 else 0)
    warm = ImageChops.subtract(red, blue).point(lambda value: 255 if value > 36 else 0)
    box = ImageChops.darker(red_bias, warm).getbbox()
    if not box:
        raise ValueError('No coloured toolpaths found in the inspection area')
    return tuple(value + roi[i % 2] for i, value in enumerate(box))


def compare(reference, candidate):
    with Image.open(reference) as a, Image.open(candidate) as b:
        if a.size != b.size or a.size != (1440, 941):
            raise ValueError('Compare the full 1440 × 941 client at 1×')
        a, b = a.convert('RGB'), b.convert('RGB')
    box_a, box_b = part_bounds(a), part_bounds(b)
    diff = ImageChops.difference(a, b)
    regions = {
        'whole_client': (0, 0, *a.size),
        'navigation': (0, 0, 1440, 71),
        'plate_thumbnail': (0, 103, 128, 242),
        'slicing_result': (786, 71, 1316, 646),
        'layer_slider': (1334, 157, 1424, 855),
        'move_slider': (285, 890, 1137, 925),
        'toolpaths': box_a,
    }
    grid = (152, 134, 785, 325)
    return {
        'size_px': a.size,
        'studio_sha256': hashlib.sha256(reference.read_bytes()).hexdigest(),
        'mica_sha256': hashlib.sha256(candidate.read_bytes()).hexdigest(),
        'studio_part_xyxy_exclusive': box_a,
        'mica_part_xyxy_exclusive': box_b,
        'edge_difference_px': [b - a for a, b in zip(box_a, box_b)],
        # Unobscured grid above all four registered parts. Includes thin and bold lines.
        'unobscured_grid_xyxy': grid,
        'unobscured_grid_exact_percent': pixels_within(diff.crop(grid), 0),
        'unobscured_grid_identical': diff.crop(grid).getbbox() is None,
        'within_8_rgb_percent': {
            key: pixels_within(diff.crop(box), 8) for key, box in regions.items()
        },
    }


if __name__ == '__main__':
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument('studio', type=Path)
    args.add_argument('mica', type=Path)
    args.add_argument('--check-grid', action='store_true',
                      help='require exact grid pixels in the registered top-view crop')
    pair = args.parse_args()
    result = compare(pair.studio, pair.mica)
    print(json.dumps(result, indent=2))
    edges_ok = max(map(abs, result['edge_difference_px'])) <= 1
    grid_ok = not pair.check_grid or result['unobscured_grid_identical']
    raise SystemExit(int(not (edges_ok and grid_ok)))
