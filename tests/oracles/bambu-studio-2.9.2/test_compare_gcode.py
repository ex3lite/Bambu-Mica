"""Regression cases for signs, origins, feature boundaries and the first mismatch."""
import tempfile
import unittest
from pathlib import Path

from compare_gcode import compare_walls, first_difference, measure


class CubeComparison(unittest.TestCase):
    def test_arc_bounds_follow_the_sweep(self):
        with tempfile.TemporaryDirectory() as working:
            gcode = Path(working, "arc.gcode")
            for code, y_bounds in (("G3", [0, 1]), ("G2", [-1, 0])):
                gcode.write_text("; CHANGE_LAYER\nM83\nG1 X1 Y0 Z0.2\n; FEATURE: Outer wall\n"
                                 f"{code} X-1 Y0 I-1 J0 E1\n")
                summary, _ = measure(gcode)
                self.assertEqual(summary["arc_extrusion_moves"], 1)
                self.assertEqual(summary["deposition_axes_minmax_mm"],
                                 [[-1, 1], y_bounds, [0.2, 0.2]])
                self.assertEqual(summary["summed_deposition_e_mm"], 1)

    def test_feature_boundaries_and_relative_extrusion(self):
        studio_text = """G21
G90
M82
G1 X-3 Y-4 E2
G1 X9 Y11 Z0.2
G92 E5
; CHANGE_LAYER
; FEATURE: Outer wall
G1 X19 E5.4 F600
G1 Y21 E6
; WIPE_START
G1 X29 E6.3
; WIPE_END
; CHANGE_LAYER
G1 X9 Y11 Z0.4
; FEATURE: Top surface
M83
G91
G1 X10 E.4
G90
; MACHINE_END_GCODE_START
G1 X250 E.1
"""
        mica_text = studio_text.replace("CHANGE_LAYER", "LAYER_CHANGE")
        mica_text = mica_text.replace("FEATURE: Outer wall", "TYPE:External perimeter")
        mica_text = mica_text.replace("FEATURE: Top surface", "TYPE:Top solid infill")
        mica_text = mica_text.replace("X19 E", "X19.0 E")
        with tempfile.TemporaryDirectory() as working:
            studio = Path(working, "studio.gcode")
            mica = Path(working, "mica.gcode")
            studio.write_text(studio_text)
            mica.write_text(mica_text)
            summary, a = measure(studio)
            _, b = measure(mica)
            self.assertEqual(summary["deposition_axes_minmax_mm"], [[9, 19], [11, 21], [0.2, 0.4]])
            self.assertEqual(summary["summed_deposition_e_mm"], 1.4)
            self.assertEqual(summary["extrusion_moves"], 3)
            self.assertEqual([height.value for height in a["printed_z"]], [0.2, 0.4])
            self.assertEqual(len(a["after_last_model_move"]), 2)
            self.assertIsNotNone(first_difference(a["literal_commands"], b["literal_commands"]))
            self.assertIsNone(first_difference(a["executable_commands"], b["executable_commands"]))
            self.assertIsNone(first_difference(a["model_moves"], b["model_moves"]))
            self.assertEqual(compare_walls(a["model_moves"], b["model_moves"])["wall.outer"]["same_ordered_geometry"], 2)
            mica.write_text(mica_text.replace("Y21 E6", "Y22 E6"))
            _, b = measure(mica)
            self.assertEqual(first_difference(a["model_moves"], b["model_moves"])["index"], 2)
            self.assertEqual(compare_walls(a["model_moves"], b["model_moves"])["wall.outer"]["same_ordered_geometry"], 1)


if __name__ == "__main__":
    unittest.main()
