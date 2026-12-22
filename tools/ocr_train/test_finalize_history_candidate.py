import csv
import json
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

import numpy as np
from PIL import Image

try:
    import finalize_history_candidate as finalizer
except ModuleNotFoundError:
    finalizer = None


CHARSET = list("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789")


class FakeInput:
    name = "image"
    type = "tensor(float)"
    shape = [1, 3, 48, 320]


class FakeOutput:
    name = "output"
    type = "tensor(float)"
    shape = [1, 40, 38]


class FakeSession:
    def __init__(self, input_shape=None, output_shape=None):
        self.input = FakeInput()
        self.output = FakeOutput()
        if input_shape is not None:
            self.input.shape = input_shape
        if output_shape is not None:
            self.output.shape = output_shape

    def get_inputs(self):
        return [self.input]

    def get_outputs(self):
        return [self.output]

    def run(self, _outputs, _feed):
        return [np.zeros((1, 40, 38), dtype=np.float32)]


class FinalizeHistoryCandidateTests(unittest.TestCase):
    def get_finalizer(self):
        self.assertIsNotNone(finalizer, "finalize_history_candidate module has not been implemented")
        return finalizer

    def test_dictionary_requires_exact_unique_character_sequence(self):
        module = self.get_finalizer()
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "charset_nospace.txt"
            path.write_text("\n".join(CHARSET) + "\n", encoding="utf-8")
            self.assertEqual(module.validate_dictionary(path), CHARSET)
            path.write_text("\n".join(CHARSET[:-1] + [CHARSET[0]]) + "\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "A-Z0-9"):
                module.validate_dictionary(path)

    def test_model_validation_rejects_wrong_input_and_output_contracts(self):
        module = self.get_finalizer()
        with tempfile.TemporaryDirectory() as tmp:
            model = Path(tmp) / "candidate.onnx"
            model.write_bytes(b"mock")
            with patch.object(module.ort, "InferenceSession", return_value=FakeSession(input_shape=[1, 3, 32, 320])):
                with self.assertRaisesRegex(ValueError, "input"):
                    module.validate_model(model, CHARSET)
            with patch.object(module.ort, "InferenceSession", return_value=FakeSession(output_shape=[1, 40, 37])):
                with self.assertRaisesRegex(ValueError, "output"):
                    module.validate_model(model, CHARSET)
            with patch.object(module.ort, "InferenceSession", return_value=FakeSession()):
                module.validate_model(model, CHARSET)

    def test_candidate_bundle_contains_only_model_dictionary_and_aggregate_metadata(self):
        module = self.get_finalizer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            model = root / "trained.onnx"
            dictionary = root / "charset_nospace.txt"
            model.write_bytes(b"onnx-bytes")
            dictionary.write_text("\n".join(CHARSET) + "\n", encoding="utf-8")
            manifest = {
                "source_sha256": "a" * 64,
                "seed": 7,
                "split_ratios": {"train": 0.74, "validation": 0.12, "test": 0.14},
                "real": {"input_rows": 1, "accepted_rows": 1, "rejected_rows": 0, "duplicates_removed": 0, "conflict_rows_removed": 0},
                "splits": {
                    "train": {"samples": 0, "real_samples": 0, "synthetic_samples": 0, "unique_labels": 0},
                    "validation": {"samples": 0, "real_samples": 0, "synthetic_samples": 0, "unique_labels": 0},
                    "test": {"samples": 1, "real_samples": 1, "synthetic_samples": 0, "unique_labels": 1},
                },
                "synthetic": {"train": 0, "validation": 0, "test": 0},
                "plate_strings": ["B1234CD"],
            }
            output = root / "candidate.zip"
            module.create_candidate_bundle(
                model,
                dictionary,
                {"samples": 1.0, "exact_accuracy": 1.0, "cer": 0.0, "character_accuracy": 1.0, "mean_latency_ms": 1.0, "p50_latency_ms": 1.0, "p95_latency_ms": 1.0, "plate_strings": ["B1234CD"]},
                manifest,
                output,
                "test-run",
            )
            with zipfile.ZipFile(output) as archive:
                self.assertEqual(set(archive.namelist()), {
                    "candidate.onnx", "charset_nospace.txt", "manifest.json", "metrics.json", "README.txt"
                })
                packaged_contents = b"".join(archive.read(name) for name in archive.namelist()).decode("utf-8", errors="replace")
                self.assertNotIn("B1234CD", packaged_contents)
                self.assertEqual(archive.read("candidate.onnx"), b"onnx-bytes")

    def test_finalizer_aborts_when_not_all_test_rows_are_loadable(self):
        module = self.get_finalizer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            model = root / "candidate.onnx"
            dictionary = root / "charset_nospace.txt"
            test_csv = root / "test.csv"
            manifest_path = root / "dataset_manifest.json"
            model.write_bytes(b"mock")
            dictionary.write_text("\n".join(CHARSET) + "\n", encoding="utf-8")
            Image.new("RGB", (8, 4), (1, 2, 3)).save(root / "test.png")
            with test_csv.open("w", newline="", encoding="utf-8") as handle:
                writer = csv.DictWriter(handle, fieldnames=("image", "label"))
                writer.writeheader()
                writer.writerow({"image": "test.png", "label": "B1234CD"})
            manifest_path.write_text(json.dumps({"splits": {"test": {"samples": 2}}}), encoding="utf-8")
            with patch.object(module, "validate_model"):
                with patch.object(module.benchmark_ocr_candidates, "benchmark_onnx", return_value={"samples": 1.0}):
                    with self.assertRaisesRegex(ValueError, "test rows"):
                        module.finalize_candidate(model, dictionary, test_csv, manifest_path, root / "out.zip", "run")

    def test_finalizer_scores_test_rows_and_creates_the_candidate_bundle(self):
        module = self.get_finalizer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            model = root / "candidate.onnx"
            dictionary = root / "charset_nospace.txt"
            test_csv = root / "test.csv"
            manifest_path = root / "dataset_manifest.json"
            output = root / "candidate.zip"
            model.write_bytes(b"mock")
            dictionary.write_text("\n".join(CHARSET) + "\n", encoding="utf-8")
            Image.new("RGB", (8, 4), (1, 2, 3)).save(root / "test.png")
            with test_csv.open("w", newline="", encoding="utf-8") as handle:
                writer = csv.DictWriter(handle, fieldnames=("image", "label"))
                writer.writeheader()
                writer.writerow({"image": "test.png", "label": "B1234CD"})
            manifest = {
                "source_sha256": "a" * 64,
                "seed": 7,
                "real": {"input_rows": 1, "accepted_rows": 1, "rejected_rows": 0, "duplicates_removed": 0, "conflict_rows_removed": 0},
                "splits": {
                    "train": {"samples": 0},
                    "validation": {"samples": 0},
                    "test": {"samples": 1},
                },
                "synthetic": {"train": 0, "validation": 0, "test": 0},
            }
            manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
            metrics = {
                "samples": 1.0, "exact_accuracy": 1.0, "cer": 0.0, "character_accuracy": 1.0,
                "mean_latency_ms": 1.0, "p50_latency_ms": 1.0, "p95_latency_ms": 1.0,
            }
            with patch.object(module, "validate_model"):
                with patch.object(module.benchmark_ocr_candidates, "benchmark_onnx", return_value=metrics):
                    self.assertEqual(module.finalize_candidate(model, dictionary, test_csv, manifest_path, output, "run-1"), output)
            self.assertTrue(output.is_file())
            with zipfile.ZipFile(output) as archive:
                self.assertIn("metrics.json", archive.namelist())

    def test_finalizer_aborts_if_benchmark_skips_a_held_out_crop(self):
        module = self.get_finalizer()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            model = root / "candidate.onnx"
            dictionary = root / "charset_nospace.txt"
            test_csv = root / "test.csv"
            manifest_path = root / "dataset_manifest.json"
            model.write_bytes(b"mock")
            dictionary.write_text("\n".join(CHARSET) + "\n", encoding="utf-8")
            Image.new("RGB", (8, 4), (1, 2, 3)).save(root / "test.png")
            with test_csv.open("w", newline="", encoding="utf-8") as handle:
                writer = csv.DictWriter(handle, fieldnames=("image", "label"))
                writer.writeheader()
                writer.writerow({"image": "test.png", "label": "B1234CD"})
            manifest_path.write_text(json.dumps({"splits": {"test": {"samples": 1}}}), encoding="utf-8")
            output = root / "out.zip"
            with patch.object(module, "validate_model"):
                with patch.object(module.benchmark_ocr_candidates, "benchmark_onnx", return_value={"samples": 0.0}):
                    with self.assertRaisesRegex(ValueError, "not every held-out"):
                        module.finalize_candidate(model, dictionary, test_csv, manifest_path, output, "run")
            self.assertFalse(output.exists())


if __name__ == "__main__":
    unittest.main()
