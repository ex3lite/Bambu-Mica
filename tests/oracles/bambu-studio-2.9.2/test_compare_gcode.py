"""Regression cases for signs, origins, feature boundaries and the first mismatch."""
import tempfile
import unittest
from pathlib import Path

from compare_gcode import compare_timelapse_returns, compare_walls, first_difference, measure


class CubeComparison(unittest.TestCase):
    def camera_returns(self, text, *, skipped=False):
        with tempfile.TemporaryDirectory() as working:
            path = Path(working, "camera.gcode")
            path.write_text(text)
            _, sections = measure(path, skip_timelapse_blocks=skipped)
            return sections["timelapse_returns"]

    def test_p1s_keeps_clearance_through_xy_before_first_deposition(self):
        text = """; CHANGE_LAYER
G90
M83
G1 Z0.2
G1 Z0.4
; SKIPPABLE_START
; SKIPTYPE: timelapse
M971 S11 C10 O0
; SKIPPABLE_END
G1 X12
G1 Z0.2
G1 E0.8
; FEATURE: Inner wall
G1 Y20 E0.4
"""
        studio = self.camera_returns(text)
        expected = {"layer": 1, "block_on_layer": 1, "before_block_z_mm": 0.4, "block_exit_z_mm": 0.4,
                    "return_z_changes_mm": [0.2], "travel_z_spans_mm": [[0.4, 0.4]],
                    "first_deposition_z_mm": 0.2}
        self.assertEqual(studio[0].value, expected)
        self.assertEqual(self.camera_returns(text, skipped=True)[0].value, expected)
        # A feed-only line and an explicit, physically redundant Z must not change the result.
        same = self.camera_returns(text.replace("G1 X12", "G1 F600\nG1 X12 Z0.4"))
        self.assertEqual(compare_timelapse_returns(studio, same)["identical_z_returns"], 1)
        lowered_early = self.camera_returns(text.replace("G1 X12\nG1 Z0.2", "G1 Z0.2\nG1 X12"))
        report = compare_timelapse_returns(studio, lowered_early)
        self.assertEqual(report["identical_z_returns"], 0)
        self.assertEqual(report["same_first_deposition_z"], 1)
        self.assertEqual(report["first_difference"]["mica"]["value"]["travel_z_spans_mm"], [[0.2, 0.2]])

    def test_a1_shared_region_and_modal_z_if_bypassed(self):
        text = """; LAYER_CHANGE
G90
M83
G1 Z0.3
G92 Z0
; SKIPPABLE_START
; SKIPTYPE: timelapse
G91
G1 Z0.4
G1 X-13
; SKIPTYPE: head_wrap_detect
G1 Z0.1
; SKIPPABLE_END
G1 X20
G90
G1 Z0
G1 E1.4
; FEATURE: Bottom surface
G1 Y30 E0.1
"""
        included = self.camera_returns(text)[0].value
        bypassed = self.camera_returns(text, skipped=True)[0].value
        self.assertEqual(included["before_block_z_mm"], 0.3)
        self.assertEqual(included["block_exit_z_mm"], 0.8)
        self.assertEqual(included["travel_z_spans_mm"], [[0.8, 0.8]])
        self.assertEqual(included["return_z_changes_mm"], [0.3])
        self.assertEqual(bypassed["block_exit_z_mm"], 0.3)
        self.assertEqual(bypassed["travel_z_spans_mm"], [[0.3, 0.3]])
        self.assertEqual(bypassed["return_z_changes_mm"], [])
        self.assertEqual(included["first_deposition_z_mm"], bypassed["first_deposition_z_mm"])

    def test_missing_tags_and_returns_do_not_count_as_matches(self):
        layers = """; CHANGE_LAYER
M83
G1 Z0.2
; SKIPPABLE_START
; SKIPTYPE: timelapse
M971 S11
; SKIPPABLE_END
; FEATURE: Outer wall
G1 X10 E1
; CHANGE_LAYER
G1 Z0.4
; SKIPPABLE_START
; SKIPTYPE: timelapse
M971 S11
; SKIPPABLE_END
; FEATURE: Outer wall
G1 X20 E1
"""
        both = self.camera_returns(layers)
        absent = self.camera_returns(layers.replace("SKIPTYPE: timelapse", "SKIPTYPE: head_wrap_detect"))
        self.assertEqual(absent, [])
        self.assertEqual(self.camera_returns(layers.replace("; SKIPPABLE_END\n", "")), [])
        one = self.camera_returns(layers.replace("; SKIPTYPE: timelapse", "; SKIPTYPE: other", 1))
        report = compare_timelapse_returns(both, one)
        self.assertEqual(report["identical_z_returns"], 1)
        self.assertEqual(report["first_difference"]["studio"]["value"]["layer"], 1)
        self.assertIsNone(report["first_difference"]["mica"])
        unfinished = self.camera_returns(layers.replace("G1 X20 E1", "G1 E1"))
        self.assertIsNone(unfinished[-1].value["first_deposition_z_mm"])
        self.assertEqual(compare_timelapse_returns(unfinished, unfinished)["paired_complete_returns"], 1)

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
