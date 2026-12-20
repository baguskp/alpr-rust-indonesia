import unittest

from tools.ocr_train.split_character_dataset import assert_no_group_overlap, split_by_passage


class CharacterSplitTests(unittest.TestCase):
    def test_split_is_deterministic_and_keeps_passages_together(self):
        rows = [
            {"id": index, "passage_id": f"p{index // 2}", "label": "B1234CD"}
            for index in range(8)
        ]
        first = split_by_passage(rows, seed=7, fractions=(0.70, 0.15, 0.15))
        second = split_by_passage(rows, seed=7, fractions=(0.70, 0.15, 0.15))
        self.assertEqual(first, second)
        assert_no_group_overlap(first)
        self.assertEqual(sum(len(values) for values in first.values()), len(rows))

    def test_identity_disjoint_group_key_can_be_checked(self):
        splits = {
            "train": [{"passage_id": "p1", "plate_identity": "B1234CD"}],
            "val": [{"passage_id": "p2", "plate_identity": "D5678EF"}],
            "test": [{"passage_id": "p3", "plate_identity": "L9999AA"}],
        }
        assert_no_group_overlap(splits, group_key="plate_identity")
        with self.assertRaises(ValueError):
            assert_no_group_overlap(
                {"train": [{"plate_identity": "B1234CD"}], "val": [{"plate_identity": "B1234CD"}]},
                group_key="plate_identity",
            )

    def test_invalid_fractions_are_rejected(self):
        with self.assertRaises(ValueError):
            split_by_passage([], seed=1, fractions=(0.5, 0.5, 0.5))


if __name__ == "__main__":
    unittest.main()
