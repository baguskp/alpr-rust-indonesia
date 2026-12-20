import json
import unittest
from pathlib import Path

from tools.ocr_train.character_annotations import CLASS_NAMES


class CharacterModelManifestTests(unittest.TestCase):
    def test_example_manifest_has_required_provenance_and_contract(self):
        path = Path(__file__).with_name("CHARACTER_MODEL_MANIFEST.example.json")
        manifest = json.loads(path.read_text(encoding="utf-8"))
        required = {
            "model_version",
            "sha256",
            "framework",
            "repository_commit",
            "weights_source",
            "license_sources",
            "class_map",
            "input",
            "preprocessing",
            "output",
            "nms",
            "dataset_manifest",
        }
        self.assertTrue(required.issubset(manifest))
        self.assertEqual(manifest["class_map"], list(CLASS_NAMES))
        self.assertEqual(manifest["input"]["shape"], [1, 3, 640, 640])
        self.assertEqual(manifest["output"]["shape"], [1, "N", 6])
        self.assertTrue(manifest["sha256"])
        self.assertTrue(manifest["license_sources"])


if __name__ == "__main__":
    unittest.main()
