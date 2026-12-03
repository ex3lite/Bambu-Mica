"""Regression for a circular wall written as two arcs inside a square wall."""
import tempfile
import unittest
from pathlib import Path

from measure_hole import compare


class HoleMeasurement(unittest.TestCase):
    def test_radius_difference_uses_swept_extrema(self):
        def fixture(radius):
            return f"""G90
M83
; CHANGE_LAYER
G1 X-9.8 Y-9.8 Z0.2
; FEATURE: Outer wall
G1 X9.8 E1
G1 Y9.8 E1
G1 X-9.8 E1
G1 Y-9.8 E1
G1 X{radius} Y0
G3 X{-radius} Y0 I{-radius} J0 E1
G3 X{radius} Y0 I{radius} J0 E1
"""
        with tempfile.TemporaryDirectory() as tmp:
            left, right = Path(tmp, "studio.gcode"), Path(tmp, "mica.gcode")
            left.write_text(fixture(4.2))
            right.write_text(fixture(4.25))
            result = compare(left, right)
            self.assertEqual(result["checked_layers"], 1)
            for key in ("span_x_mm", "span_y_mm"):
                self.assertEqual(result[key]["max_absolute_difference_mm"], 0.1)
            self.assertEqual(result["center_x_mm"]["max_absolute_difference_mm"], 0.)
