"""Extract and verify the unmodified G-code that belongs to a Studio plate export."""
import hashlib
import json
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET
import zipfile


def extract(directory):
    with zipfile.ZipFile(directory / "cube.gcode.3mf") as archive:
        plate = json.loads(archive.read("Metadata/plate_1.json"))
        settings = json.loads(archive.read("Metadata/project_settings.config"))
        gcode = archive.read("Metadata/plate_1.gcode")
        checksum = archive.read("Metadata/plate_1.gcode.md5").decode().strip().lower()
        if hashlib.md5(gcode).hexdigest() != checksum:
            raise ValueError("G-code differs from the plate package checksum")
    project = directory / "cube.3mf"
    with zipfile.ZipFile(project) as archive:
        model = ET.fromstring(archive.read("3D/3dmodel.model"))
        instance = model.find("{*}build/{*}item")
        if instance is None:
            raise ValueError("The project has no placed object")
        transform = [float(n) for n in instance.attrib["transform"].split()]

    layer_z = [float(z) for z in re.findall(rb"^; Z_HEIGHT: ([0-9.]+)", gcode, re.M)]
    layers = int(re.search(rb"^; total layer number: (\d+)", gcode, re.M)[1])
    if len(layer_z) != layers:
        raise ValueError("Layer records disagree with the official G-code header")
    if len(plate['bbox_objects']) != 1 or plate['bbox_objects'][0]['name'] != 'cube20.stl':
        raise ValueError("Expected the cube20 fixture only")
    metadata = {
        "printer": settings["printer_settings_id"],
        "process": settings["print_settings_id"],
        "filaments": settings["filament_settings_id"],
        "plate": settings["curr_bed_type"],
        "gcode_flavor": settings["gcode_flavor"],
        "nozzle_mm": float(settings["nozzle_diameter"][0]),
        "layers": layers,
        "first_layer_z_mm": layer_z[0],
        "last_layer_z_mm": layer_z[-1],
        "object_bbox_xy_mm": plate["bbox_all"],
        "project_instance_transform_3mf": transform,
        "gcode_sha256": hashlib.sha256(gcode).hexdigest(),
        "plate_package_gcode_md5": checksum,
    }
    rendered = directory / "cube.gcode"
    if rendered.exists() and rendered.read_bytes() != gcode:
        raise ValueError("The live Preview and the exported plate contain different G-code")
    rendered.write_bytes(gcode)
    (directory / "slice.json").write_text(json.dumps(metadata, indent=2) + "\n")


if __name__ == "__main__":
    extract(Path(sys.argv[1]))
