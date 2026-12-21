from __future__ import annotations

import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest.mock import patch

from tools.train_plate import export_options, main


class TrainPlateExportTests(unittest.TestCase):
    def test_legacy_models_keep_ultralytics_nms_export(self):
        self.assertEqual(
            export_options(640),
            {"format": "onnx", "imgsz": 640, "opset": 12, "nms": True},
        )

    def test_end_to_end_export_omits_unsupported_nms_argument(self):
        self.assertEqual(
            export_options(640, end_to_end=True),
            {"format": "onnx", "imgsz": 640, "opset": 12},
        )

    def test_main_passes_yolo26_native_export_options_without_training_dependencies(self):
        calls = []
        training_calls = []

        class FakeModel:
            def __init__(self, name):
                self.name = name

            def train(self, **kwargs):
                training_calls.append(kwargs)
                return types.SimpleNamespace(save_dir=tempfile.gettempdir())

            def export(self, **kwargs):
                calls.append((self.name, kwargs))
                return "candidate.onnx"

        fake_module = types.ModuleType("ultralytics")
        fake_module.YOLO = FakeModel
        with patch.dict(sys.modules, {"ultralytics": fake_module}):
            main([
                "--data", "data.yaml", "--model", "yolo26s.pt", "--end2end",
                "--project", "/tmp/vista-training",
            ])

        self.assertEqual(training_calls[0]["project"], "/tmp/vista-training")
        self.assertEqual(calls[0][0], str(Path(tempfile.gettempdir()) / "weights" / "best.pt"))
        self.assertEqual(calls[0][1], {"format": "onnx", "imgsz": 640, "opset": 12})


if __name__ == "__main__":
    unittest.main()
