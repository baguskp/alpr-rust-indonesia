from __future__ import annotations

import csv
import json
import tempfile
import unittest
from pathlib import Path

from tools.ocr_train.report_alpr_benchmark import build_report, character_confusion, write_report


def prediction(sample_id, truth, ocr, e2e, ocr_latency, e2e_latency):
    return {
        "sample_id": sample_id,
        "passage_id": f"passage-{sample_id}",
        "truth": truth,
        "requested_profile": "A",
        "effective_profile": "A",
        "models": {
            "detector": {"sha256": "det-hash", "provider": "CPUExecutionProvider"},
            "ocr": {"sha256": "ocr-hash", "provider": "CPUExecutionProvider"},
            "dictionary": {"sha256": "dict-hash"},
        },
        "preprocessing": {"crop_upscale": 3},
        "dataset_split": {"seed": 41, "split_counts": {"train": 4, "val": 1, "test": 1}},
        "ocr_only": {"raw": ocr, "normalized": ocr, "confidence": 0.9, "latency_ms": ocr_latency},
        "end_to_end": {
            "raw": e2e,
            "normalized": e2e,
            "confidence": 0.8 if e2e is not None else 0.0,
            "latency_ms": e2e_latency,
            "detection_count": 1 if e2e is not None else 0,
            "positive_frame_detected": e2e is not None,
            "error": None,
            "candidates": [],
        },
    }


class ReportAlprBenchmarkTests(unittest.TestCase):
    def test_scores_exact_normalized_cer_detection_and_latency(self):
        rows = [
            prediction("1", "B12", "B13", "B12", 10, 40),
            prediction("2", "A9", "", None, 20, 0),
        ]

        report = build_report(rows)
        group = report["groups"][0]
        self.assertEqual(group["sample_count"], 2)
        self.assertEqual(group["ocr_only"]["raw_exact"], 0.0)
        self.assertEqual(group["ocr_only"]["normalized_exact"], 0.0)
        self.assertEqual(group["ocr_only"]["cer"], 0.6)
        self.assertEqual(group["ocr_only"]["coverage"], 1.0)
        self.assertEqual(group["ocr_only"]["p50_latency_ms"], 10)
        self.assertEqual(group["ocr_only"]["p95_latency_ms"], 20)
        self.assertEqual(group["end_to_end"]["normalized_exact"], 0.5)
        self.assertEqual(group["end_to_end"]["cer"], 0.4)
        self.assertEqual(group["end_to_end"]["positive_frame_detection_coverage"], 0.5)
        self.assertEqual(group["end_to_end"]["no_detection_rate"], 0.5)
        self.assertEqual(group["end_to_end"]["p95_latency_ms"], 40)
        self.assertEqual(
            group["model_hashes"],
            {"detector": "det-hash", "ocr": "ocr-hash", "dictionary": "dict-hash"},
        )
        self.assertEqual(group["providers"]["detector"], "CPUExecutionProvider")
        self.assertEqual(group["split_seed"], 41)
        self.assertIsNone(group["detection_metrics"]["mAP"])

    def test_missing_modalities_count_as_unavailable_not_perfect(self):
        row = prediction("1", "B1234CD", None, None, 0, 0)
        report = build_report([row])
        group = report["groups"][0]
        self.assertEqual(group["ocr_only"]["coverage"], 0.0)
        self.assertEqual(group["ocr_only"]["normalized_exact"], 0.0)
        self.assertEqual(group["ocr_only"]["cer"], 1.0)
        self.assertEqual(group["end_to_end"]["prediction_coverage"], 0.0)
        self.assertEqual(group["end_to_end"]["no_detection_rate"], 1.0)

    def test_character_confusion_aligns_substitutions_insertions_and_deletions(self):
        matrix = character_confusion("AB", "AC")
        self.assertEqual(matrix["A"]["A"], 1)
        self.assertEqual(matrix["B"]["C"], 1)
        self.assertEqual(character_confusion("A", "AB")["<INS>"]["B"], 1)
        self.assertEqual(character_confusion("AB", "A")["B"]["<DEL>"], 1)

    def test_empty_input_is_reported_and_json_csv_markdown_are_written(self):
        report = build_report([])
        self.assertEqual(report["sample_count"], 0)
        self.assertEqual(report["groups"], [])
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            predictions_path = root / "predictions.jsonl"
            predictions_path.write_text("", encoding="utf-8")
            prefix = root / "report"
            write_report([predictions_path], prefix)
            self.assertEqual(json.loads((root / "report.json").read_text(encoding="utf-8"))["sample_count"], 0)
            self.assertIn("No benchmark predictions", (root / "report.md").read_text(encoding="utf-8"))
            with (root / "report.csv").open(newline="", encoding="utf-8") as stream:
                self.assertEqual(list(csv.DictReader(stream)), [])
            self.assertTrue((root / "report.confusion.csv").is_file())

    def test_report_preserves_profile_hash_provider_and_split_metadata(self):
        row = prediction("1", "B12", "B12", "B12", 5, 12)
        report = build_report([row])
        group = report["groups"][0]
        self.assertEqual(group["requested_profile"], "A")
        self.assertEqual(group["effective_profile"], "A")
        self.assertEqual(group["model_hashes"]["ocr"], "ocr-hash")
        self.assertEqual(group["preprocessing"]["crop_upscale"], 3)
        self.assertEqual(group["split_counts"], {"train": 4, "val": 1, "test": 1})


if __name__ == "__main__":
    unittest.main()
