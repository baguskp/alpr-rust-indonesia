import unittest

from tools.replay_acceptance import evaluate


class ReplayAcceptanceTests(unittest.TestCase):
    def test_matches_readable_vehicles_and_counts_duplicates_and_false_positives(self):
        result = evaluate(
            [
                {"camera_id": "1", "timestamp": "2026-12-20T10:00:00Z", "plate": "B1234CD", "readable": True},
                {"camera_id": "1", "timestamp": "2026-12-20T10:00:10Z", "plate": "D5678EF", "readable": True},
            ],
            [
                {"camera_id": "1", "timestamp": "2026-12-20T10:00:01Z", "plate": "B1234CD"},
                {"camera_id": "1", "timestamp": "2026-12-20T10:00:02Z", "plate": "B1234CD"},
                {"camera_id": "1", "timestamp": "2026-12-20T10:00:11Z", "plate": "D5678EX"},
                {"camera_id": "1", "timestamp": "2026-12-20T10:01:00Z", "plate": "F9999XX"},
            ],
            tolerance_seconds=3,
        )

        self.assertEqual(result["readable_ground_truth"], 2)
        self.assertEqual(result["captured"], 2)
        self.assertEqual(result["exact"], 1)
        self.assertEqual(result["duplicate_events"], 1)
        self.assertEqual(result["false_positive_events"], 1)
        self.assertAlmostEqual(result["capture_rate"], 1.0)
        self.assertAlmostEqual(result["exact_rate"], 0.5)

    def test_ignores_unreadable_ground_truth_and_unmatched_events_are_false_positive(self):
        result = evaluate(
            [
                {"camera_id": "2", "timestamp": 1700000000, "plate": "B1", "readable": False},
                {"camera_id": "2", "timestamp": 1700000010, "plate": "B2", "readable": True},
            ],
            [{"camera_id": "2", "timestamp": 1700000020, "plate": "B3"}],
            tolerance_seconds=2,
        )

        self.assertEqual(result["readable_ground_truth"], 1)
        self.assertEqual(result["captured"], 0)
        self.assertEqual(result["false_positive_events"], 1)
        self.assertEqual(result["capture_rate"], 0.0)


if __name__ == "__main__":
    unittest.main()
