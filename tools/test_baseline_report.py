import importlib.util
import unittest
from pathlib import Path


SPEC = importlib.util.spec_from_file_location(
    "baseline_report", Path(__file__).with_name("baseline_report.py")
)
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC and SPEC.loader
SPEC.loader.exec_module(MODULE)


class BaselineReportTests(unittest.TestCase):
    def test_rows_include_total_and_camera_without_plate_labels(self):
        payload = {
            "funnel": {
                "frames_in": 100,
                "frames_processed": 90,
                "ocr_attempted": 20,
                "ocr_successful": 15,
            },
            "per_camera": {
                "1": {
                    "frames_in": 60,
                    "ocr_attempted": 12,
                    "engine_model_metrics": [{
                        "engine": "rust",
                        "ocr_model": "model-a",
                        "ocr_attempted": 12,
                    }],
                },
                "2": {"frames_in": 40, "ocr_attempted": 8, "engine": "fastalpr"},
            },
            "accuracy_models": [{"model": "model-a", "corrected": 3}],
        }

        rows = MODULE.report_rows(payload)

        self.assertEqual(rows[0]["scope"], "total")
        self.assertEqual(rows[1]["scope"], "camera")
        self.assertEqual(rows[1]["camera_id"], "1")
        self.assertEqual(rows[1]["ocr_attempted"], 12)
        self.assertEqual(rows[-1]["scope"], "accuracy_model")
        self.assertEqual(rows[-1]["corrected"], 3)
        dimension_rows = [row for row in rows if row["scope"] == "engine_model"]
        self.assertEqual(dimension_rows[0]["engine"], "rust")
        self.assertEqual(dimension_rows[0]["ocr_attempted"], 12)
        self.assertTrue(all("plate" not in key for row in rows for key in row))

    def test_missing_metrics_are_zero_and_json_can_be_loaded(self):
        path = Path(self._testMethodName + ".json")
        path.write_text('{"per_camera": {"3": {}}}', encoding="utf-8")
        self.addCleanup(path.unlink, missing_ok=True)

        rows = MODULE.report_rows(MODULE.load_payload(path))

        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[1]["scope"], "camera")
        self.assertEqual(rows[1]["camera_id"], "3")
        self.assertEqual(rows[1]["frames_in"], 0)
        self.assertEqual(rows[1]["ocr_attempted"], 0)


if __name__ == "__main__":
    unittest.main()
