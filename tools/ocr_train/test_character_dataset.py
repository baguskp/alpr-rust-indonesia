import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

from PIL import Image

from tools.ocr_train.character_dataset import export_verified_manifest, load_verified_crops


class CharacterDatasetTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.db_path = self.root / "anpr.db"
        self.snapshot_dir = self.root / "snapshots"
        self.snapshot_dir.mkdir()
        self.db = sqlite3.connect(self.db_path)
        self.db.execute(
            """
            CREATE TABLE plate_reads (
                id INTEGER PRIMARY KEY,
                passage_id TEXT,
                camera_id INTEGER,
                plate TEXT NOT NULL,
                corrected_plate TEXT,
                is_correct BOOLEAN,
                verification_status TEXT,
                plate_crop_original TEXT,
                plate_crop TEXT,
                timestamp TEXT NOT NULL,
                ocr_model TEXT
            )
            """
        )
        self._write_image("native.webp", (80, 30), (255, 255, 255))
        self._write_image("rectified.webp", (100, 40), (220, 220, 220))
        self._write_image("bad.webp", (20, 20), None)

    def tearDown(self):
        self.db.close()
        self.temp.cleanup()

    def _write_image(self, name, size, color):
        path = self.snapshot_dir / name
        if color is None:
            path.write_bytes(b"not an image")
        else:
            Image.new("RGB", size, color).save(path, format="WEBP")

    def _insert(self, **values):
        columns = ", ".join(values)
        placeholders = ", ".join("?" for _ in values)
        self.db.execute(
            f"INSERT INTO plate_reads ({columns}) VALUES ({placeholders})",
            tuple(values.values()),
        )
        self.db.commit()

    def test_loads_only_verified_complete_labels_and_keeps_variants_in_passage(self):
        self._insert(
            id=1,
            passage_id="passage-1",
            camera_id=4,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="native.webp",
            plate_crop="rectified.webp",
            timestamp="2026-12-20T00:00:00Z",
            ocr_model="rust:model",
        )
        self._insert(
            id=2,
            passage_id="passage-2",
            camera_id=4,
            plate="B1234?D",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="native.webp",
            plate_crop="native.webp",
            timestamp="2026-12-20T00:00:01Z",
            ocr_model="rust:model",
        )
        self._insert(
            id=3,
            passage_id="passage-3",
            camera_id=4,
            plate="B1234CD",
            corrected_plate="D5678EF",
            is_correct=0,
            verification_status="CORRECTED",
            plate_crop_original="native.webp",
            plate_crop="native.webp",
            timestamp="2026-12-20T00:00:02Z",
            ocr_model="rust:model",
        )
        self._insert(
            id=4,
            passage_id="passage-4",
            camera_id=4,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=None,
            verification_status=None,
            plate_crop_original="native.webp",
            plate_crop="native.webp",
            timestamp="2026-12-20T00:00:03Z",
            ocr_model="rust:model",
        )

        rows = load_verified_crops(self.db_path, self.snapshot_dir)

        self.assertEqual([(row.plate_read_id, row.image_variant) for row in rows], [(1, "native"), (1, "rectified"), (3, "native")])
        self.assertEqual({row.passage_id for row in rows}, {"passage-1", "passage-3"})
        self.assertEqual(rows[2].label, "D5678EF")

    def test_skips_missing_or_invalid_images_and_requires_passage(self):
        self._insert(
            id=1,
            passage_id="passage-bad",
            camera_id=4,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="bad.webp",
            plate_crop="bad.webp",
            timestamp="2026-12-20T00:00:00Z",
            ocr_model=None,
        )
        self._insert(
            id=2,
            passage_id=None,
            camera_id=4,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="native.webp",
            plate_crop="native.webp",
            timestamp="2026-12-20T00:00:01Z",
            ocr_model=None,
        )
        self._insert(
            id=3,
            passage_id="passage-missing",
            camera_id=4,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="missing.webp",
            plate_crop="missing.webp",
            timestamp="2026-12-20T00:00:02Z",
            ocr_model=None,
        )

        self.assertEqual(load_verified_crops(self.db_path, self.snapshot_dir), [])

    def test_exports_manifest_without_character_boxes(self):
        self._insert(
            id=7,
            passage_id="passage-7",
            camera_id=9,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="native.webp",
            plate_crop="rectified.webp",
            timestamp="2026-12-20T00:00:00Z",
            ocr_model="rust:model",
        )
        output = self.root / "out"

        count = export_verified_manifest(self.db_path, self.snapshot_dir, output)

        self.assertEqual(count, 2)
        records = [json.loads(line) for line in (output / "manifest.jsonl").read_text().splitlines()]
        self.assertEqual({record["image_variant"] for record in records}, {"native", "rectified"})
        self.assertTrue(all("boxes" not in record for record in records))
        self.assertTrue(all((output / record["output_filename"]).is_file() for record in records))


if __name__ == "__main__":
    unittest.main()
