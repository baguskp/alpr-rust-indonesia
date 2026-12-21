from __future__ import annotations

import hashlib
import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

from PIL import Image

from tools.ocr_train.export_alpr_benchmark_dataset import export_benchmark_dataset


class ExportAlprBenchmarkDatasetTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.source_dir = self.root / "source"
        self.source_dir.mkdir()
        self.db_path = self.source_dir / "anpr.db"
        self.snapshot_dir = self.source_dir / "snapshots"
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
                snapshot_image TEXT,
                bbox TEXT,
                timestamp TEXT NOT NULL,
                ocr_model TEXT
            )
            """
        )
        self.db.execute("CREATE TABLE cameras (id INTEGER PRIMARY KEY, roi TEXT)")
        self.db.execute("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
        self.db.execute("INSERT INTO cameras VALUES (9, '10,20,90,80')")
        self.db.executemany(
            "INSERT INTO settings VALUES (?, ?)",
            [
                ("tune.PLATE_CROP_PADDING", "5"),
                ("tune.PLATE_OCR_MODEL", "models/PP-OCRv6_small_rec_onnx.onnx"),
                ("ordinary_setting", "ignored"),
            ],
        )
        self.db.commit()
        self._write_image("frame.webp", (100, 60), (10, 20, 30))
        self._write_image("crop.webp", (50, 20), (240, 240, 240))

    def tearDown(self):
        self.db.close()
        self.temp.cleanup()

    def _write_image(self, name, size, color):
        Image.new("RGB", size, color).save(self.snapshot_dir / name, format="WEBP")

    def _insert(self, **values):
        columns = ", ".join(values)
        placeholders = ", ".join("?" for _ in values)
        self.db.execute(
            f"INSERT INTO plate_reads ({columns}) VALUES ({placeholders})",
            tuple(values.values()),
        )
        self.db.commit()

    @staticmethod
    def _sha256(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def test_exports_one_verified_sample_per_passage_with_bbox_and_roi(self):
        self._insert(
            id=7,
            passage_id="passage-7",
            camera_id=9,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="crop.webp",
            plate_crop="crop.webp",
            snapshot_image="frame.webp",
            bbox="10,10,60,30",
            timestamp="2026-12-20T00:00:00Z",
            ocr_model="rust:small",
        )
        self._insert(
            id=8,
            passage_id="passage-7",
            camera_id=9,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="crop.webp",
            plate_crop="crop.webp",
            snapshot_image="frame.webp",
            bbox="11,10,61,30",
            timestamp="2026-12-20T00:00:01Z",
            ocr_model="rust:small",
        )
        self._insert(
            id=9,
            passage_id="passage-9",
            camera_id=9,
            plate="B1234CD",
            corrected_plate="D5678EF",
            is_correct=0,
            verification_status="CORRECTED",
            plate_crop_original="crop.webp",
            plate_crop="crop.webp",
            snapshot_image="frame.webp",
            bbox="10,10,60,30",
            timestamp="2026-12-20T00:00:02Z",
            ocr_model="rust:small",
        )

        output = self.root / "benchmark"
        count = export_benchmark_dataset(self.db_path, self.snapshot_dir, output, seed=41)

        self.assertEqual(count, 2)
        records = [
            json.loads(line)
            for line in (output / "manifest.jsonl").read_text(encoding="utf-8").splitlines()
        ]
        self.assertEqual([row["plate_read_id"] for row in records], [7, 9])
        self.assertEqual([row["label"] for row in records], ["B1234CD", "D5678EF"])
        self.assertEqual(records[0]["roi"], "10,20,90,80")
        self.assertEqual(records[0]["bbox"], [10.0, 10.0, 60.0, 30.0])
        self.assertIn("historical detector", records[0]["bbox_provenance"])
        self.assertTrue((output / records[0]["frame_path"]).is_file())
        self.assertTrue((output / records[0]["crop_path"]).is_file())
        self.assertEqual(len({row["passage_id"] for row in records}), count)
        self.assertTrue((output / "train.jsonl").is_file())
        self.assertTrue((output / "val.jsonl").is_file())
        self.assertTrue((output / "test.jsonl").is_file())
        run_config = json.loads((output / "run_config.json").read_text(encoding="utf-8"))
        self.assertEqual(
            run_config["tune_overrides"]["PLATE_CROP_PADDING"], "5"
        )
        self.assertEqual(
            run_config["tune_overrides"]["PLATE_OCR_MODEL"],
            "models/PP-OCRv6_small_rec_onnx.onnx",
        )
        self.assertNotIn("ordinary_setting", run_config["tune_overrides"])
        split_rows = {
            name: [
                json.loads(line)
                for line in (output / f"{name}.jsonl").read_text(encoding="utf-8").splitlines()
            ]
            for name in ("train", "val", "test")
        }
        seen = set()
        for rows in split_rows.values():
            passage_ids = {row["passage_id"] for row in rows}
            self.assertTrue(seen.isdisjoint(passage_ids))
            seen.update(passage_ids)
        self.assertEqual(seen, {"passage-7", "passage-9"})

    def test_skips_unverified_incomplete_unreadable_and_unsafe_evidence(self):
        for index, values in enumerate(
            [
                {"passage_id": "unverified", "is_correct": None, "verification_status": None, "plate": "B1234CD", "snapshot_image": "frame.webp", "bbox": "10,10,60,30"},
                {"passage_id": "partial", "is_correct": 1, "verification_status": "VERIFIED", "plate": "B1234?D", "snapshot_image": "frame.webp", "bbox": "10,10,60,30"},
                {"passage_id": "escape", "is_correct": 1, "verification_status": "VERIFIED", "plate": "B1234CD", "snapshot_image": "../outside.webp", "bbox": "10,10,60,30"},
                {"passage_id": "missing-frame", "is_correct": 1, "verification_status": "VERIFIED", "plate": "B1234CD", "snapshot_image": "missing.webp", "bbox": "10,10,60,30"},
                {"passage_id": "bad-box", "is_correct": 1, "verification_status": "VERIFIED", "plate": "B1234CD", "snapshot_image": "frame.webp", "bbox": "10,10,10,30"},
            ],
            start=1,
        ):
            self._insert(
                id=index,
                passage_id=values["passage_id"],
                camera_id=9,
                plate=values["plate"],
                corrected_plate=None,
                is_correct=values["is_correct"],
                verification_status=values["verification_status"],
                plate_crop_original="crop.webp",
                plate_crop="crop.webp",
                snapshot_image=values["snapshot_image"],
                bbox=values["bbox"],
                timestamp="2026-12-20T00:00:00Z",
                ocr_model=None,
            )
        output = self.root / "empty-benchmark"

        self.assertEqual(export_benchmark_dataset(self.db_path, self.snapshot_dir, output), 0)
        self.assertEqual((output / "manifest.jsonl").read_text(encoding="utf-8"), "")

    def test_limit_applies_without_mutating_the_source(self):
        for read_id in (1, 2):
            self._insert(
                id=read_id,
                passage_id=f"limit-{read_id}",
                camera_id=9,
                plate="B1234CD",
                corrected_plate=None,
                is_correct=1,
                verification_status="VERIFIED",
                plate_crop_original="crop.webp",
                plate_crop="crop.webp",
                snapshot_image="frame.webp",
                bbox="10,10,60,30",
                timestamp="2026-12-20T00:00:00Z",
                ocr_model=None,
            )

        count = export_benchmark_dataset(
            self.db_path, self.snapshot_dir, self.root / "limited", limit=1
        )

        self.assertEqual(count, 1)

    def test_export_never_modifies_source_db_or_images(self):
        self._insert(
            id=1,
            passage_id="read-only",
            camera_id=9,
            plate="B1234CD",
            corrected_plate=None,
            is_correct=1,
            verification_status="VERIFIED",
            plate_crop_original="crop.webp",
            plate_crop="crop.webp",
            snapshot_image="frame.webp",
            bbox="10,10,60,30",
            timestamp="2026-12-20T00:00:00Z",
            ocr_model=None,
        )
        before = {path: self._sha256(path) for path in (self.db_path, *self.snapshot_dir.iterdir())}

        export_benchmark_dataset(self.db_path, self.snapshot_dir, self.root / "offline-copy")

        self.assertEqual(before, {path: self._sha256(path) for path in before})

    def test_rejects_output_inside_source_and_nonempty_output(self):
        with self.assertRaises(ValueError):
            export_benchmark_dataset(self.db_path, self.snapshot_dir, self.snapshot_dir / "benchmark")
        output = self.root / "already-used"
        output.mkdir()
        (output / "keep.txt").write_text("keep", encoding="utf-8")
        with self.assertRaises(ValueError):
            export_benchmark_dataset(self.db_path, self.snapshot_dir, output)
        self.assertEqual((output / "keep.txt").read_text(encoding="utf-8"), "keep")


if __name__ == "__main__":
    unittest.main()
