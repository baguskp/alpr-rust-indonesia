import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

from benchmark_utils import edit_distance, is_complete_label, resized_width, score


class BenchmarkUtilsTests(unittest.TestCase):
    def test_preprocessing_width_preserves_aspect_ratio_and_caps(self):
        self.assertEqual(resized_width(100, 50), 96)
        self.assertEqual(resized_width(1000, 50), 320)
        self.assertEqual(resized_width(1, 1000), 1)

    def test_cer_uses_levenshtein_not_positional_zip(self):
        self.assertEqual(edit_distance("AB", "ABC"), 1)
        result = score([("ABC", "AB", 1.0), ("B1234O", "B12340", 2.0)])
        self.assertAlmostEqual(result["cer"], 0.25)
        self.assertAlmostEqual(result["character_accuracy"], 0.75)

    def test_score_reports_median_latency(self):
        result = score([("A", "A", 1.0), ("B", "B", 2.0), ("C", "C", 3.0), ("D", "D", 4.0)])
        self.assertEqual(result.get("p50_latency_ms"), 2.0)

    def test_incomplete_labels_are_not_eligible(self):
        self.assertTrue(is_complete_label("B1234CD"))
        self.assertFalse(is_complete_label("B12?4CD"))
        self.assertFalse(is_complete_label("UNKNOWN"))
        self.assertFalse(is_complete_label(""))


if __name__ == "__main__":
    unittest.main()
