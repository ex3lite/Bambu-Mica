"""Small G-code pairs with known printed geometry and intentional near misses."""
import tempfile
import unittest
from pathlib import Path

from compare_fill_paths import compare


PREFIX = '; CHANGE_LAYER\nG90\nM83\nG1 Z0.2\n'
GAP = '; FEATURE: Gap infill\n; LINE_WIDTH: 0.22\n'
GRID = '; FEATURE: Sparse infill\n; LINE_WIDTH: 0.42\n'


def pair(left, right, grid=False):
    with tempfile.TemporaryDirectory() as work:
        a, b = Path(work, 'studio.gcode'), Path(work, 'mica.gcode')
        a.write_text(PREFIX + left)
        b.write_text(PREFIX + right)
        return compare(a, b, cube_grid=grid)


class FillPathComparison(unittest.TestCase):
    def test_gap_counts_deposition_and_detects_travel_out_and_back(self):
        top = '; FEATURE: Top surface\nG1 X1 Y1 E0.02\n'
        a = top + GAP + 'G1 X2 E0.01 F3000\nG1 X3 E0.023\n'
        b = a.replace('G1 X3', 'G0 Y3\nG0 Y1\nG1 X3')
        row, = pair(a, b)['gap_by_layer']
        self.assertEqual(row['segments']['same_in_file_order'], 2)
        self.assertEqual(row['identical_segment_geometry_e_width_feed'], 2)
        self.assertEqual(row['chains']['shared_either_direction'], 0)
        self.assertEqual(row['mica']['chains'], 2)
        self.assertEqual(row['first_chain_difference']['index'], 1)
        self.assertIsNone(row['first_difference'])
        self.assertEqual(row['mica']['top_depositions_preceding_each_chain'], [1, 1])
        self.assertEqual(row['mica']['summed_e_mm'], 0.033)

    def test_gap_detects_width_extrusion_and_feed_changes_at_identical_xy(self):
        a = GAP + 'G1 X1 E0.019 F3000\n'
        b = a.replace('0.22', '0.35').replace('E0.019', 'E0.04').replace('F3000', 'F1500')
        row, = pair(a, b)['gap_by_layer']
        self.assertEqual(row['segments']['shared_either_direction'], 1)
        self.assertEqual(row['identical_segment_geometry_e_width_feed'], 0)
        self.assertEqual(row['first_difference']['mica']['width_mm'], 0.35)
        self.assertEqual(row['sampled_centerline_max_mm']['studio_to_mica'], 0)

    def test_arc_can_reverse_but_chord_has_wrong_centerline(self):
        a = GAP + 'G1 X1 Y0\nG3 X-1 Y0 I-1 J0 E0.1\n'
        b = GAP + 'G1 X-1 Y0\nG2 X1 Y0 I1 J0 E0.1\n'
        line = GAP + 'G1 X1\nG1 X-1 E0.1\n'
        row, = pair(a, b)['gap_by_layer']
        self.assertEqual(row['segments']['same_in_file_order'], 0)
        self.assertEqual(row['chains']['shared_either_direction'], 1)
        self.assertLessEqual(row['sampled_centerline_max_mm']['studio_to_mica'], 0.00005)
        row, = pair(a, line)['gap_by_layer']
        self.assertEqual(row['segments']['shared_either_direction'], 0)
        self.assertAlmostEqual(row['sampled_centerline_max_mm']['studio_to_mica'], 1, places=3)

    def test_missing_gap_does_not_match_an_identical_top_extrusion(self):
        a = GAP + 'G1 X1 E0.01\n'
        row, = pair(a, a.replace('Gap infill', 'Top surface'))['gap_by_layer']
        self.assertEqual(row['mica']['gcode_moves'], 0)
        self.assertIsNone(row['first_difference']['mica'])
        self.assertIsNone(row['sampled_centerline_max_mm']['studio_to_mica'])

    def test_connector_joins_diagonals_only_without_travel(self):
        a = GRID + 'G1 X1 Y1 E0.02\nG1 X2 E0.01\nG1 X1 Y2 E0.02\n'
        b = a.replace('G1 X2 E0.01', 'G0 X2')
        result = pair(a, b, True)['cube_grid']
        self.assertEqual(result['total']['complete_joins']['studio'], 1)
        self.assertEqual(result['total']['complete_joins']['mica'], 0)
        self.assertEqual(result['total']['chains']['mica'], 2)
        self.assertEqual(result['first_difference']['kind'], 'complete_joins')

    def test_two_connectors_of_equal_length_must_join_the_same_strokes(self):
        a = GRID + 'G1 X1 Y1 E.02\nG1 X2 E.01\nG1 X1 Y2 E.02\n'
        b = a.replace('Y2 E.02', 'Y0 E.02')
        result = pair(a, b, True)['cube_grid']
        self.assertEqual(result['total']['complete_joins']['mica'], 1)
        self.assertEqual(result['total']['all_boundary_segments']['shared_either_direction'], 1)
        self.assertEqual(result['total']['complete_joins']['shared_either_direction'], 0)


if __name__ == '__main__':
    unittest.main()
