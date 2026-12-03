#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
"""Regenerate Studio's FFF G-code metadata key/type table from the pinned PrintConfigDef."""
import argparse
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TABLE = ROOT / "crates/mica-gcode/src/bambu_gcode_options.tsv"
HEADER = """# SPDX-License-Identifier: AGPL-3.0-only
# Source: bambustudio@23a3375893 src/libslic3r/PrintConfig.cpp :: PrintConfigDef::init_common_params, PrintConfigDef::init_fff_params
# Regenerate with python3 scripts/bambu-gcode-options.py. Columns: key, type, nullable.
"""


def pinned_types(checkout):
    pin = next(row.split()[3] for row in (ROOT / "upstream/UPSTREAM.lock").read_text().splitlines()
               if row.startswith("bambustudio "))
    source = subprocess.check_output(
        ["git", "-C", str(checkout), "show", f"{pin}:src/libslic3r/PrintConfig.cpp"], text=True
    )
    source = re.sub(r"/\*.*?\*/|//[^\n]*", "", source, flags=re.S)
    fff = source.split("void PrintConfigDef::init_common_params()", 1)[1]
    fff = fff.split("void PrintConfigDef::init_extruder_option_keys()", 1)[0]
    options = {k: (ty, 0) for k, ty in re.findall(
        r'this->add\(\s*"(\w+)"\s*,\s*co(\w+)', fff
    )}
    axes = fff.split("std::vector<AxisDefault> axes", 1)[1].split("};", 1)[0]
    for prefix, ty in re.findall(r'this->add\(\s*"(\w+)"\s*\+\s*axis\.name,\s*co(\w+)', fff):
        for axis in re.findall(r'\{\s*"([^"]+)"', axes):
            options[prefix + axis] = (ty, 0)
    for group in ("filament_extruder_override_keys", "filament_overhang_override_keys"):
        keys = source.split(f" {group} = {{", 1)[1].split("};", 1)[0]
        for key in re.findall(r'"(filament_\w+)"', keys):
            options[key] = (options[key.removeprefix("filament_")][0], 1)
    return options


def config_block(path):
    result = {}
    in_block = False
    with path.open() as stream:
        for line in stream:
            line = line.rstrip("\r\n")
            if line == "; CONFIG_BLOCK_END" and in_block:
                return result
            if line == "; CONFIG_BLOCK_START":
                in_block = True
            elif in_block and line.startswith("; ") and " = " in line:
                key, value = line[2:].split(" = ", 1)
                result[key] = value
    raise ValueError(f"{path}: missing config block")


def compare(reference, candidate):
    """Compare two exported config blocks. Stored values are compared verbatim."""
    expected, actual = config_block(reference), config_block(candidate)
    shared = expected.keys() & actual.keys()
    return {
        "reference_keys": len(expected), "candidate_keys": len(actual),
        "equal_values": sum(expected[k] == actual[k] for k in shared),
        "different_values": sorted(k for k in shared if expected[k] != actual[k]),
        "missing_keys": sorted(expected.keys() - actual.keys()),
        "extra_keys": sorted(actual.keys() - expected.keys()),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=ROOT / "upstream/bambustudio")
    parser.add_argument("--check", action="store_true", help="compare with the checked-in table")
    parser.add_argument("--oracle", type=Path, action="append", default=[],
                        help="check the exported config block against PrintConfigDef")
    parser.add_argument("--compare", type=Path, nargs=2, metavar=("ORIGINAL", "MICA"))
    args = parser.parse_args()
    if args.compare:
        import json
        print(json.dumps(compare(*args.compare), indent=2))
        return
    options = pinned_types(args.source)
    data = HEADER + "".join(f"{key}\t{ty}\t{nullable}\n"
                            for key, (ty, nullable) in sorted(options.items()))
    if args.check and TABLE.read_text() != data:
        parser.exit(1, "The checked-in option table differs from the pinned source.\n")
    for path in args.oracle:
        keys = config_block(path).keys()
        missing = sorted(keys - options.keys())
        if missing:
            parser.exit(1, f"{path}: unrecognized keys {missing}\n")
        print(f"{path}: recognized all {len(keys)} config keys")
    if not args.check:
        TABLE.write_text(data)
    print(f"{len(options)} Studio FFF option definitions")


if __name__ == "__main__":
    main()
