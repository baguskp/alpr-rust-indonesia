import csv
import io
import json
import stat
import tempfile
import unittest
import warnings
import zipfile
from pathlib import Path
from unittest.mock import patch

from PIL import Image

try:
    import prepare_history_candidate as candidate
except ModuleNotFoundError:
    candidate = None


CSV_FIELDS = ["file", "label", "plate_ocr", "plate_raw", "ocr_model", "verification"]


def image_bytes(color, size=(12, 6)):
    image = Image.new("RGB", size, color)
    output = io.BytesIO()
    image.save(output, format="PNG")
    return output.getvalue()


def make_history_zip(path, rows, fields=CSV_FIELDS):
    """Rows are (member_name, label, verification, image_bytes_or_none)."""
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        csv_output = io.StringIO(newline="")
        writer = csv.DictWriter(csv_output, fieldnames=fields)
        writer.writeheader()
        for member, label, verification, payload in rows:
            row = {
                "file": member,
                "label": label,
                "plate_ocr": "B1234CD",
                "plate_raw": "B1234CD",
                "ocr_model": "test-model",
                "verification": verification,
            }
            writer.writerow({key: value for key, value in row.items() if key in fields})
            if payload is not None:
                archive.writestr(member, payload)
        archive.writestr("dataset.csv", csv_output.getvalue().encode("utf-8"))


class PrepareHistoryCandidateTests(unittest.TestCase):
    def get_preparer(self):
        self.assertIsNotNone(candidate, "prepare_history_candidate module has not been implemented")
        return candidate

    def build(self, root, rows, **kwargs):
        builder = self.get_preparer()
        source = root / "plate-dataset.zip"
        output = root / "prepared"
        make_history_zip(source, rows)
        manifest = builder.prepare_dataset(source, output, synth_train=0, synth_val=0, **kwargs)
        return output, manifest

    def test_writes_deterministic_real_only_three_way_dataset(self):
        self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            labels = ["B1234CD", "D5678EF", "L9012GH", "W7777AA", "A1111BC", "F2222DE"]
            rows = [
                (f"images/crop_{i}.png", label, "verified", image_bytes((i * 20, 40, 80)))
                for i, label in enumerate(labels)
            ]
            output, manifest = self.build(root, rows, seed=7)

            self.assertEqual(manifest["real"]["accepted_rows"], len(rows))
            self.assertEqual(sum(split["samples"] for split in manifest["splits"].values()), len(rows))
            split_labels = []
            for filename in ("rec_gt_train.txt", "rec_gt_val.txt", "rec_gt_test.txt"):
                lines = (output / filename).read_text(encoding="utf-8").splitlines()
                split_labels.append({line.split("\t", 1)[1].replace(" ", "") for line in lines})
            self.assertTrue(all(split_labels))
            self.assertFalse(split_labels[0] & split_labels[1])
            self.assertFalse(split_labels[0] & split_labels[2])
            self.assertFalse(split_labels[1] & split_labels[2])
            with (output / "test.csv").open(encoding="utf-8", newline="") as handle:
                test_rows = list(csv.DictReader(handle))
            self.assertEqual(len(test_rows), manifest["splits"]["test"]["samples"])
            self.assertTrue(all(row["image"].startswith("images/") for row in test_rows))
            self.assertEqual(
                (output / "charset_nospace.txt").read_text(encoding="utf-8").splitlines(),
                list("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"),
            )
            saved_manifest = json.loads((output / "dataset_manifest.json").read_text(encoding="utf-8"))
            self.assertEqual(saved_manifest, manifest)

    def test_rejects_excessive_decoded_image_pixels(self):
        builder = self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rows = [
                ("images/b.png", "B1234CD", "verified", image_bytes((1, 2, 3), size=(1, 1))),
                ("images/d.png", "D5678EF", "verified", image_bytes((4, 5, 6), size=(1, 1))),
                ("images/l.png", "L9012GH", "verified", image_bytes((7, 8, 9), size=(1, 1))),
                ("images/w.png", "W7777AA", "verified", image_bytes((10, 11, 12), size=(2, 2))),
            ]
            source = root / "large-pixels.zip"
            make_history_zip(source, rows)
            with patch.object(builder, "MAX_IMAGE_PIXELS", 3):
                manifest = builder.prepare_dataset(source, root / "prepared", synth_train=0, synth_val=0)
            self.assertEqual(manifest["real"]["accepted_rows"], 3)
            self.assertEqual(manifest["real"]["rejected_rows"], 1)

    def test_rejects_csv_missing_documented_columns(self):
        builder = self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rows = [
                (f"images/{i}.png", label, "verified", image_bytes((i, i + 1, i + 2)))
                for i, label in enumerate(("B1234CD", "D5678EF", "L9012GH"))
            ]
            source = root / "short-header.zip"
            make_history_zip(source, rows, fields=("file", "label", "verification"))
            with self.assertRaisesRegex(ValueError, "missing required columns"):
                builder.prepare_dataset(source, root / "prepared", synth_train=0, synth_val=0)

    def test_rejects_uncertain_invalid_status_corrupt_and_missing_rows(self):
        self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rows = [
                ("images/b.png", "B1234CD", "verified", image_bytes((1, 2, 3))),
                ("images/d.png", "D5678EF", "corrected", image_bytes((4, 5, 6))),
                ("images/l.png", "L9012GH", "verified", image_bytes((7, 8, 9))),
                ("images/q.png", "B12?4CD", "corrected", image_bytes((10, 11, 12))),
                ("images/status.png", "W7777AA", "uncertain", image_bytes((13, 14, 15))),
                ("images/zero.png", "A0123BC", "verified", image_bytes((16, 17, 18))),
                ("images/corrupt.png", "F2222DE", "verified", b"not an image"),
                ("images/missing.png", "A1234BC", "verified", None),
            ]
            _, manifest = self.build(root, rows)
            self.assertEqual(manifest["real"]["accepted_rows"], 3)
            self.assertGreaterEqual(manifest["real"]["rejected_rows"], 5)

    def test_deduplicates_identical_crops_and_drops_conflicting_labels(self):
        self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shared = image_bytes((99, 22, 11))
            rows = [
                ("images/b1.png", "B1234CD", "verified", image_bytes((1, 1, 1))),
                ("images/b2.png", "B1234CD", "verified", image_bytes((1, 1, 1))),
                ("images/d.png", "D5678EF", "verified", image_bytes((2, 2, 2))),
                ("images/l.png", "L9012GH", "verified", image_bytes((3, 3, 3))),
                ("images/w.png", "W7777AA", "verified", shared),
                ("images/a.png", "A1111BC", "corrected", shared),
            ]
            _, manifest = self.build(root, rows)
            self.assertEqual(manifest["real"]["duplicates_removed"], 1)
            self.assertEqual(manifest["real"]["conflict_rows_removed"], 2)
            self.assertEqual(manifest["real"]["accepted_rows"], 3)

    def test_rejects_unsafe_duplicate_and_oversized_zip_members(self):
        builder = self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "unsafe.zip"
            make_history_zip(source, [("images/../outside.png", "B1234CD", "verified", image_bytes((1, 2, 3)))])
            with self.assertRaises(ValueError):
                builder.prepare_dataset(source, root / "unsafe-out", synth_train=0, synth_val=0)

            source = root / "backslash.zip"
            make_history_zip(source, [("images\\outside.png", "B1234CD", "verified", image_bytes((1, 2, 3)))])
            with self.assertRaises(ValueError):
                builder.prepare_dataset(source, root / "backslash-out", synth_train=0, synth_val=0)

            source = root / "duplicate.zip"
            with warnings.catch_warnings():
                warnings.simplefilter("ignore", UserWarning)
                with zipfile.ZipFile(source, "w") as archive:
                    archive.writestr("dataset.csv", "file,label,plate_ocr,plate_raw,ocr_model,verification\n")
                    archive.writestr("images/x.png", b"one")
                    archive.writestr("images/x.png", b"two")
            with self.assertRaises(ValueError):
                builder.prepare_dataset(source, root / "duplicate-out", synth_train=0, synth_val=0)

            source = root / "large-image.zip"
            make_history_zip(source, [("images/x.png", "B1234CD", "verified", image_bytes((1, 2, 3)))])
            with patch.object(builder, "MAX_IMAGE_BYTES", 1):
                with self.assertRaises(ValueError):
                    builder.prepare_dataset(source, root / "large-out", synth_train=0, synth_val=0)

            source = root / "too-many-images.zip"
            make_history_zip(source, [
                (f"images/{i}.png", label, "verified", image_bytes((i, i, i)))
                for i, label in enumerate(("B1234CD", "D5678EF"))
            ])
            with patch.object(builder, "MAX_IMAGE_COUNT", 1):
                with self.assertRaises(ValueError):
                    builder.prepare_dataset(source, root / "too-many-out", synth_train=0, synth_val=0)
            with patch.object(builder, "MAX_UNCOMPRESSED_BYTES", 1):
                with self.assertRaises(ValueError):
                    builder.prepare_dataset(source, root / "too-large-total", synth_train=0, synth_val=0)

    def test_rejects_symlink_member_and_nonempty_output_directory(self):
        builder = self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "symlink.zip"
            info = zipfile.ZipInfo("images/link.png")
            info.external_attr = (stat.S_IFLNK | 0o777) << 16
            with zipfile.ZipFile(source, "w") as archive:
                archive.writestr("dataset.csv", "file,label,plate_ocr,plate_raw,ocr_model,verification\n")
                archive.writestr(info, "target.png")
            with self.assertRaises(ValueError):
                builder.prepare_dataset(source, root / "symlink-out", synth_train=0, synth_val=0)

            source = root / "valid.zip"
            make_history_zip(source, [("images/x.png", "B1234CD", "verified", image_bytes((1, 2, 3)))])
            output = root / "existing"
            output.mkdir()
            (output / "keep.txt").write_text("keep", encoding="utf-8")
            with self.assertRaises(ValueError):
                builder.prepare_dataset(source, output, synth_train=0, synth_val=0)
            self.assertEqual((output / "keep.txt").read_text(encoding="utf-8"), "keep")

    def test_output_write_errors_abort_instead_of_skipping_valid_samples(self):
        self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rows = [
                (f"images/{i}.png", label, "verified", image_bytes((i, i + 1, i + 2)))
                for i, label in enumerate(("B1234CD", "D5678EF", "L9012GH"))
            ]
            source = root / "plate-dataset.zip"
            make_history_zip(source, rows)
            with patch.object(Image.Image, "save", side_effect=OSError("disk full")):
                with self.assertRaisesRegex(OSError, "disk full"):
                    candidate.prepare_dataset(source, root / "prepared", synth_train=0, synth_val=0)

    def test_adds_synthetic_samples_only_to_train_and_validation(self):
        builder = self.get_preparer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rows = [
                (f"images/{i}.png", label, "verified", image_bytes((i, i + 1, i + 2)))
                for i, label in enumerate(("B1234CD", "D5678EF", "L9012GH"))
            ]
            source = root / "plate-dataset.zip"
            output = root / "prepared"
            make_history_zip(source, rows)
            manifest = builder.prepare_dataset(source, output, seed=11, synth_train=1, synth_val=1)
            self.assertEqual(manifest["synthetic"], {"train": 1, "validation": 1, "test": 0})
            self.assertEqual(manifest["splits"]["test"]["samples"], 1)


if __name__ == "__main__":
    unittest.main()
