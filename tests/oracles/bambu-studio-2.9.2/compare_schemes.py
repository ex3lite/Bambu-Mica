#!/usr/bin/env python3
"""Check the registered P1S Color Scheme clicks in two full-size Preview clients."""
import argparse
import hashlib
import json
from pathlib import Path

from PIL import Image, ImageChops

from compare import pixels_within
from compare_preview import part_bounds


def check(directory, vendor):
    images = {}
    hashes = {}
    for state in ('expanded', 'scheme-menu', 'speed', 'summary'):
        path = directory / f'{vendor}-{state}.png'
        with Image.open(path) as frame:
            if frame.size != (1440, 941):
                raise ValueError(f'{path}: expected a full 1440 × 941 client')
            images[state] = frame.convert('RGB')
        hashes[state] = hashlib.sha256(path.read_bytes()).hexdigest()

    expanded, menu, speed, summary = images.values()
    part = part_bounds(expanded)
    selected = menu.getpixel((930, 172))
    if selected[1] - selected[0] < 120:
        raise ValueError(f'{vendor}: Line Type is not highlighted in the open menu')
    if speed.getpixel((804, 172)) != (0, 255, 0) or speed.getpixel((804, 389)) != (255, 0, 255):
        raise ValueError(f'{vendor}: Speed did not display the full numeric palette')
    if min(speed.getpixel((930, 172))) < 30 or max(speed.getpixel((930, 172))) > 40:
        raise ValueError(f'{vendor}: the popup is still covering the scale')
    if speed.getpixel((1064, 442)) != (85, 85, 85):
        raise ValueError(f'{vendor}: the Travel checkbox is missing')
    if summary.getpixel((1290, 430)) != (66, 68, 68):
        raise ValueError(f'{vendor}: Summary did not uncover the plate beneath its totals')

    # Isolate the first speed label, excluding the swatch and the separator.
    ink = speed.crop((816, 161, 878, 183))
    red, green, blue = ink.split()
    mask = ImageChops.darker(ImageChops.darker(red, green), blue).point(
        lambda value: 255 if value > 175 else 0
    )
    bounds = mask.getbbox()
    if bounds is None:
        raise ValueError(f'{vendor}: no speed label was drawn')
    label = [coordinate + (816, 161)[i % 2] for i, coordinate in enumerate(bounds)]

    changes = {}
    for state in ('speed', 'summary'):
        diff = ImageChops.difference(expanded.crop(part), images[state].crop(part))
        changes[state] = round(100 - pixels_within(diff, 8), 2)
        if changes[state] < 60:
            raise ValueError(f'{vendor}: {state} did not recolor the visible model')
    return {'sha256': hashes, 'part_xyxy': part, 'changed_part_percent': changes,
            'first_speed_label_xyxy': label}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    folder = parser.parse_args().directory
    results = {vendor: check(folder, vendor) for vendor in ('studio', 'mica')}
    if results['studio']['first_speed_label_xyxy'] != results['mica']['first_speed_label_xyxy']:
        raise SystemExit('The first speed label is misaligned')
    print(json.dumps(results, indent=2))
