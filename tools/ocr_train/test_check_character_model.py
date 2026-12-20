import unittest

from tools.ocr_train.check_character_model import validate_contract
from tools.ocr_train.character_annotations import CLASS_NAMES


def valid_metadata():
    return {
        "inputs": [{"shape": [1, 3, 160, 416], "type": "tensor(float)"}],
        "outputs": [{"shape": [1, "N", 6], "type": "tensor(float)"}],
        "model_sha256": "abc123",
        "manifest": {
            "sha256": "abc123",
            "class_map": list(CLASS_NAMES),
            "preprocessing": {"color": "RGB", "scale": "/255"},
            "nms": {"iou": 0.5},
            "framework": "YOLOX",
            "repository_commit": "deadbeef",
            "license_sources": ["Apache-2.0"],
        },
    }


class CharacterModelContractTests(unittest.TestCase):
    def test_accepts_valid_character_contract(self):
        self.assertEqual(validate_contract(valid_metadata()), [])

    def test_rejects_wrong_input_shape_and_type(self):
        metadata = valid_metadata()
        metadata["inputs"] = [{"shape": [1, 1, 160, 416], "type": "tensor(uint8)"}]
        errors = validate_contract(metadata)
        self.assertTrue(any("3 channels" in error for error in errors))
        self.assertTrue(any("float" in error for error in errors))

    def test_rejects_wrong_output_contract(self):
        metadata = valid_metadata()
        metadata["outputs"] = [{"shape": [1, "N", 85], "type": "tensor(float)"}]
        errors = validate_contract(metadata)
        self.assertTrue(any("last dimension" in error for error in errors))

    def test_rejects_dynamic_input_dimensions(self):
        metadata = valid_metadata()
        metadata["inputs"] = [{"shape": [1, 3, "H", 416], "type": "tensor(float)"}]
        errors = validate_contract(metadata)
        self.assertTrue(any("fixed positive" in error for error in errors))

    def test_rejects_wrong_class_map_and_hash(self):
        metadata = valid_metadata()
        metadata["manifest"]["class_map"] = list(reversed(CLASS_NAMES))
        metadata["manifest"]["sha256"] = "different"
        errors = validate_contract(metadata)
        self.assertTrue(any("class_map" in error for error in errors))
        self.assertTrue(any("SHA-256" in error for error in errors))


if __name__ == "__main__":
    unittest.main()
