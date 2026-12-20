import unittest

from tools.ocr_train.character_geometry import (
    CharacterPrediction,
    class_aware_nms,
    cluster_rows,
    decode_registration,
)


def char(character, x, y, width=12, height=24, confidence=0.9):
    return CharacterPrediction(character, confidence, (x, y, x + width, y + height))


class CharacterGeometryTests(unittest.TestCase):
    def test_single_line_is_sorted_by_center_x(self):
        result = decode_registration(
            [char("C", 30, 20), char("A", 0, 20), char("B", 15, 20)],
            image_width=120,
            image_height=50,
            confidence_threshold=0.5,
        )
        self.assertEqual(result.text, "ABC")
        self.assertFalse(result.uncertain)

    def test_two_rows_are_sorted_top_to_bottom(self):
        result = decode_registration(
            [char("2", 20, 45), char("1", 0, 45), char("B", 20, 10), char("A", 0, 10)],
            image_width=120,
            image_height=90,
            confidence_threshold=0.5,
        )
        self.assertEqual(result.text, "AB12")
        self.assertFalse(result.uncertain)

    def test_overlapping_same_class_duplicate_is_suppressed(self):
        result = class_aware_nms(
            [char("A", 0, 0, confidence=0.8), char("A", 1, 1, confidence=0.95), char("B", 1, 1, confidence=0.7)],
            iou_threshold=0.5,
        )
        self.assertEqual([(item.character, item.confidence) for item in result], [("A", 0.95), ("B", 0.7)])

    def test_small_isolated_expiry_like_row_is_not_registered_text(self):
        result = decode_registration(
            [
                char("B", 0, 25), char("1", 15, 25), char("2", 30, 25), char("3", 45, 25),
                char("4", 60, 25), char("C", 75, 25), char("D", 90, 25),
                char("2", 104, 3, width=5, height=8),
            ],
            image_width=120,
            image_height=60,
            confidence_threshold=0.5,
        )
        self.assertEqual(result.text, "B1234CD")

    def test_large_gap_marks_result_uncertain_without_fabricating_character(self):
        result = decode_registration(
            [char("B", 0, 20), char("1", 15, 20), char("2", 70, 20)],
            image_width=120,
            image_height=50,
            confidence_threshold=0.5,
        )
        self.assertEqual(result.text, "B12")
        self.assertTrue(result.uncertain)
        self.assertIn("large_gap", result.reasons)

    def test_low_confidence_marks_result_uncertain(self):
        result = decode_registration(
            [char("B", 0, 20, confidence=0.9), char("1", 15, 20, confidence=0.4)],
            image_width=80,
            image_height=50,
            confidence_threshold=0.5,
        )
        self.assertTrue(result.uncertain)
        self.assertIn("low_confidence", result.reasons)

    def test_duplicate_overlap_and_invalid_geometry_are_uncertain(self):
        result = decode_registration(
            [char("B", 0, 20), char("B", 1, 21, confidence=0.8), char("1", 15, 20), char("A", 30, 20, width=0)],
            image_width=80,
            image_height=50,
            confidence_threshold=0.5,
        )
        self.assertTrue(result.uncertain)
        self.assertIn("duplicate_overlap", result.reasons)
        self.assertIn("invalid_geometry", result.reasons)

    def test_empty_input_is_uncertain(self):
        result = decode_registration([], image_width=100, image_height=50, confidence_threshold=0.5)
        self.assertEqual(result.text, "")
        self.assertTrue(result.uncertain)
        self.assertIn("no_characters", result.reasons)

    def test_cluster_rows_is_deterministic(self):
        rows = cluster_rows([char("A", 0, 10), char("B", 15, 12), char("1", 0, 60)])
        self.assertEqual([[item.character for item in row] for row in rows], [["A", "B"], ["1"]])


if __name__ == "__main__":
    unittest.main()
