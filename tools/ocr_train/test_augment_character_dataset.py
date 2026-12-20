import random
import unittest

import numpy as np

from tools.ocr_train.augment_character_dataset import augment_sample
from tools.ocr_train.character_annotations import CharacterBox


class CharacterAugmentationTests(unittest.TestCase):
    def test_disabled_augmentation_preserves_image_and_boxes(self):
        image = np.full((40, 120, 3), 180, dtype=np.uint8)
        boxes = [CharacterBox(10, "A", 0.25, 0.5, 0.15, 0.5)]

        result, output_boxes = augment_sample(image, boxes, random.Random(3), enabled=False)

        self.assertTrue(np.array_equal(result, image))
        self.assertEqual(output_boxes, boxes)

    def test_augmentation_keeps_shape_and_normalized_boxes(self):
        image = np.full((40, 120, 3), 180, dtype=np.uint8)
        boxes = [
            CharacterBox(10, "A", 0.25, 0.5, 0.15, 0.5),
            CharacterBox(11, "B", 0.45, 0.5, 0.15, 0.5),
        ]

        result, output_boxes = augment_sample(image, boxes, random.Random(3), enabled=True)

        self.assertEqual(result.shape, image.shape)
        self.assertEqual(len(output_boxes), len(boxes))
        self.assertTrue(any(not np.array_equal(result, image) for _ in [0]))
        for box in output_boxes:
            self.assertGreaterEqual(box.cx - box.width / 2, 0.0)
            self.assertGreaterEqual(box.cy - box.height / 2, 0.0)
            self.assertLessEqual(box.cx + box.width / 2, 1.0)
            self.assertLessEqual(box.cy + box.height / 2, 1.0)
            self.assertGreater(box.width, 0.0)
            self.assertGreater(box.height, 0.0)


if __name__ == "__main__":
    unittest.main()
