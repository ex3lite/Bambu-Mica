#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# Provenance: original
"""Rebuild Mica's offline SpoolmanDB snapshot (the filament catalogue "My filaments" searches).

SpoolmanDB (https://github.com/Donkie/SpoolmanDB, MIT, (c) 2024 Donkie) publishes every
filament as https://donkie.github.io/SpoolmanDB/filaments.json, one entry per
manufacturer × name × material × weight × diameter. Mica keeps the 1.75 mm entries, drops
the spool fields (weight, spool weight and type) and the duplicates that leaves, and writes the
fields it uses, gzipped, to crates/mica-profiles/assets/spoolmandb/filaments.json.gz.

    python3 scripts/update-spoolmandb.py [filaments.json]

Without an argument the file is downloaded. Update THIRD_PARTY.md's snapshot date after.
"""

import gzip
import json
import pathlib
import sys
import urllib.request

URL = "https://donkie.github.io/SpoolmanDB/filaments.json"
OUT = pathlib.Path(__file__).resolve().parent.parent / "crates/mica-profiles/assets/spoolmandb/filaments.json.gz"
KEYS = (
    "id", "manufacturer", "name", "material", "color_hex", "color_hexes",
    "multi_color_direction", "finish", "pattern", "translucent", "glow", "density",
    "transmission_distance", "extruder_temp", "bed_temp",
)


def main():
    if len(sys.argv) > 1:
        data = json.loads(pathlib.Path(sys.argv[1]).read_text())
    else:
        with urllib.request.urlopen(URL, timeout=60) as r:
            data = json.load(r)
    seen = {}
    for f in data:
        if f.get("diameter") != 1.75:
            continue
        # The same filament on other spool sizes: one entry (the first id).
        key = json.dumps([f.get(k) for k in KEYS[1:]])
        seen.setdefault(key, {k: f[k] for k in KEYS if f.get(k) not in (None, False)})
    out = sorted(seen.values(), key=lambda f: (f["manufacturer"].lower(), f["name"].lower(), f["material"]))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(out, separators=(",", ":"), ensure_ascii=False).encode()
    # mtime 0: the same data gives the same bytes.
    OUT.write_bytes(gzip.compress(text, compresslevel=9, mtime=0))
    print(f"{len(out)} filaments, {OUT.stat().st_size} bytes -> {OUT}")


if __name__ == "__main__":
    main()
