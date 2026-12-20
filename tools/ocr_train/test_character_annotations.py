import csv
import tempfile
import unittest
from pathlib import Path

from tools.ocr_train.character_annotations import (
    CLASS_NAMES,
    CharacterBox,
    load_reviewed_annotations,
    parse_yolo_line,
    validate_annotation,
)
from tools.ocr_train.character_dataset import VerifiedCrop


class CharacterAnnotationTests(unittest.TestCase):
    def test_class_map_is_digits_then_letters(self):
        self.assertEqual(len(CLASS_NAMES), 36)
        self.assertEqual(CLASS_NAMES[:10], tuple("0123456789"))
        self.assertEqual(CLASS_NAMES[10:], tuple("ABCDEFGHIJKLMNOPQRSTUVWXYZ"))

    def test_parse_yolo_line_and_reject_malformed_values(self):
        box = parse_yolo_line("10 0.5 0.4 0.2 0.3")
        self.assertEqual(box.character, "A")
        self.assertAlmostEqual(box.cx, 0.5)
        with self.assertRaises(ValueError):
            parse_yolo_line("36 0.5 0.4 0.2 0.3")
        with self.assertRaises(ValueError):
            parse_yolo_line("10 0.5 0.4 0.2")

    def test_validate_annotation_reports_bounds_and_zero_size(self):
        errors = validate_annotation(
            [
                CharacterBox(10, "A", 0.5, 0.5, 0.0, 0.2),
                CharacterBox(11, "B", 1.1, 0.5, 0.2, 0.2),
            ],
            image_width=100,
            image_height=40,
        )
        self.assertTrue(any("positive" in error for error in errors))
        self.assertTrue(any("normalized" in error for error in errors))

    def test_review_import_requires_verified_manifest_row(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            annotations = root / "labels"
            annotations.mkdir()
            (annotations / "plate.txt").write_text("10 0.5 0.5 0.2 0.4\n", encoding="utf-8")
            review = root / "review.csv"
            with review.open("w", newline="", encoding="utf-8") as handle:
                writer = csv.DictWriter(handle, fieldnames=["image", "annotation_file", "verified", "reviewer"])
                writer.writeheader()
                writer.writerow({"image": "plate.webp", "annotation_file": "plate.txt", "verified": "1", "reviewer": "operator"})

            manifest = {
                "plate.webp": VerifiedCrop(
                    plate_read_id=1,
                    passage_id="p1",
                    camera_id=4,
                    label="B1234CD",
                    image_variant="native",
                    source_filename="plate.webp",
                    output_filename="images/plate.webp",
                    verification="VERIFIED",
                    timestamp="2026-12-20T00:00:00Z",
                    ocr_model=None,
                )
            }
            result = load_reviewed_annotations(annotations, review, manifest)
            self.assertEqual(result["plate.webp"][0].character, "A")

            review.write_text(
                "image,annotation_file,verified,reviewer\nplate.webp,plate.txt,0,operator\n",
                encoding="utf-8",
            )
            with self.assertRaises(ValueError):
                load_reviewed_annotations(annotations, review, manifest)

    def test_review_import_rejects_unknown_image_and_invalid_box(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            annotations = root / "labels"
            annotations.mkdir()
            (annotations / "bad.txt").write_text("10 1.2 0.5 0.2 0.4\n", encoding="utf-8")
            review = root / "review.csv"
            review.write_text(
                "image,annotation_file,verified,reviewer\nunknown.webp,bad.txt,1,operator\n",
                encoding="utf-8",
            )
            with self.assertRaises(ValueError) as error:
                load_reviewed_annotations(annotations, review, {})
            self.assertIn("manifest", str(error.exception))


if __name__ == "__main__":
    unittest.main()
