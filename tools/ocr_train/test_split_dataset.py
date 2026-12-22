import random
import unittest

import split_dataset


class ThreeWaySplitTests(unittest.TestCase):
    def setUp(self):
        self.splitter = getattr(split_dataset, "split_real_rows_three_way", None)

    def test_three_way_split_is_deterministic_and_keeps_label_groups_together(self):
        self.assertIsNotNone(self.splitter, "three-way splitter has not been implemented")
        rows = [(i, label) for i, label in enumerate(
            ["B1234CD"] * 3 + ["D5678EF"] * 2 + ["L9012GH"] * 4 + ["W7777AA"]
        )]

        first = self.splitter(rows, random.Random(7), 0.12, 0.14)
        second = self.splitter(rows, random.Random(7), 0.12, 0.14)

        self.assertEqual(first, second)
        owners = [{label for _, label in split} for split in first]
        self.assertFalse(owners[0] & owners[1])
        self.assertFalse(owners[0] & owners[2])
        self.assertFalse(owners[1] & owners[2])
        self.assertTrue(all(owners))
        self.assertEqual(sum(map(len, first)), len(rows))
        self.assertEqual({row for split in first for row in split}, set(rows))

    def test_rejects_invalid_fractions_and_too_few_label_groups(self):
        self.assertIsNotNone(self.splitter, "three-way splitter has not been implemented")
        with self.assertRaises(ValueError):
            self.splitter([], random.Random(1), 0.5, 0.5)
        with self.assertRaises(ValueError):
            self.splitter([(1, "B1234CD"), (2, "B1234CD")], random.Random(1), 0.12, 0.14)


if __name__ == "__main__":
    unittest.main()
