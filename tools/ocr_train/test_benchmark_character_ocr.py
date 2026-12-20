import tempfile
import unittest
from pathlib import Path

from tools.ocr_train.benchmark_character_ocr import benchmark_rows
from tools.ocr_train.benchmark_utils import percentile, score_detailed


class CharacterBenchmarkTests(unittest.TestCase):
    def test_percentile_handles_sorted_rank(self):
        self.assertEqual(percentile([10.0, 20.0, 30.0, 40.0], 0.5), 20.0)
        self.assertEqual(percentile([], 0.95), 0.0)

    def test_score_detailed_reports_accuracy_uncertainty_coverage_and_failures(self):
        rows = [
            {"prediction": "B1234CD", "truth": "B1234CD", "status": "accepted", "latency_ms": 10.0},
            {"prediction": "B1234CG", "truth": "B1234CD", "status": "accepted", "latency_ms": 30.0},
            {"prediction": "", "truth": "D5678EF", "status": "uncertain", "latency_ms": 20.0},
            {"prediction": "", "truth": "L9999AA", "status": "failed", "latency_ms": 0.0, "error": "timeout"},
        ]
        result = score_detailed(rows)
        self.assertEqual(result["samples"], 4)
        self.assertAlmostEqual(result["exact_accuracy"], 0.25)
        self.assertAlmostEqual(result["coverage"], 0.5)
        self.assertAlmostEqual(result["uncertain_rate"], 0.25)
        self.assertAlmostEqual(result["false_confident_rate"], 0.25)
        self.assertEqual(result["false_confident_reads"], 1)
        self.assertEqual(result["failures"], 1)
        self.assertEqual(result["p50_latency_ms"], 20.0)

    def test_benchmark_uses_same_row_for_both_predictors_and_reports_slices(self):
        with tempfile.TemporaryDirectory() as directory:
            image = Path(directory) / "plate.webp"
            image.write_bytes(b"image")
            rows = [{"image": str(image), "label": "B1234CD", "condition": "night", "camera_id": 4}]
            calls = []

            def sequence(path):
                calls.append(("sequence", path))
                return {"prediction": "B1234CD", "status": "accepted", "latency_ms": 1.0}

            def character(path):
                calls.append(("character", path))
                return {"prediction": "B1234CG", "status": "accepted", "latency_ms": 2.0}

            result = benchmark_rows(rows, sequence, character)

            self.assertEqual(calls, [("sequence", str(image)), ("character", str(image))])
            self.assertEqual(result["methods"]["sequence"]["samples"], 1)
            self.assertIn("process_cpu_time_ms", result["rows"]["sequence"][0])
            self.assertEqual(result["methods"]["character"]["false_confident_rate"], 1.0)
            self.assertEqual(result["methods"]["character"]["slices"]["condition=night"]["samples"], 1)

    def test_failed_predictor_is_reported(self):
        rows = [{"image": "missing.webp", "label": "B1234CD"}]

        def fail(_path):
            raise TimeoutError("timeout")

        result = benchmark_rows(rows, fail, fail)
        self.assertEqual(result["methods"]["sequence"]["failures"], 1)
        self.assertEqual(result["methods"]["character"]["failures"], 1)
        self.assertEqual(result["failures"][0]["error"], "timeout")


if __name__ == "__main__":
    unittest.main()
