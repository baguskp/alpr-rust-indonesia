import unittest

import cv2
import numpy as np
from rectify import (
    candidate_is_safe,
    order_points,
    select_candidate,
    validate_points,
    warp_candidate,
    warped_quality_ok,
)


class RectifyGeometryTest(unittest.TestCase):
    def test_orders_points_as_top_left_top_right_bottom_right_bottom_left(self):
        points = np.array([[90, 80], [10, 10], [90, 10], [10, 80]], dtype=np.float32)

        ordered = order_points(points)

        np.testing.assert_allclose(
            ordered,
            np.array([[10, 10], [90, 10], [90, 80], [10, 80]], dtype=np.float32),
        )

    def test_validates_a_convex_four_point_quad(self):
        points = validate_points(
            [[10, 10], [90, 15], [85, 80], [15, 75]], width=100, height=100
        )

        self.assertEqual(points.shape, (4, 2))

    def test_rejects_duplicate_collinear_outside_and_non_finite_points(self):
        invalid = [
            [[10, 10], [10, 10], [90, 80], [15, 75]],
            [[10, 10], [50, 10], [90, 10], [15, 75]],
            [[-1, 10], [90, 15], [85, 80], [15, 75]],
            [[10, 10], [90, 15], [85, float("nan")], [15, 75]],
        ]

        for points in invalid:
            with self.subTest(points=points), self.assertRaises(ValueError):
                validate_points(points, width=100, height=100)

    def test_automatic_selection_finds_white_trapezoid_not_bumper_boundary(self):
        image = self._plate_fixture((235, 235, 235), (20, 20, 20))

        selected = select_candidate(image)

        self.assertIsNotNone(selected)
        self.assertLess(self._corner_error(selected.points, self.white_points), 0.03)
        self.assertEqual(selected.method, "perspective")

    def test_automatic_selection_finds_yellow_plate(self):
        image = self._plate_fixture((210, 190, 40), (35, 35, 35))

        selected = select_candidate(image)

        self.assertIsNotNone(selected)
        self.assertLess(self._corner_error(selected.points, self.white_points), 0.03)

    def test_automatic_selection_finds_black_plate(self):
        image = self._plate_fixture((20, 20, 20), (220, 220, 220))

        selected = select_candidate(image)

        self.assertIsNotNone(selected)
        self.assertLess(self._corner_error(selected.points, self.white_points), 0.03)

    def test_automatic_selection_rectifies_parallelogram_and_keeps_marker_horizontal(self):
        image = np.full((120, 240, 3), (30, 30, 30), dtype=np.uint8)
        reference = np.array([[40, 25], [200, 25], [220, 85], [60, 85]], dtype=np.float32)
        cv2.fillConvexPoly(image, reference.astype(np.int32), (235, 235, 235))
        cv2.line(image, (75, 55), (185, 55), (10, 10, 10), 2)

        selected = select_candidate(image)
        self.assertIsNotNone(selected)
        self.assertLess(self._corner_error(selected.points, reference), 0.03)
        warped, _, _ = warp_candidate(image, selected.points)
        self.assertLess(warped.shape[0], warped.shape[1])

    def test_automatic_selection_preserves_already_flat_plate(self):
        image = np.full((120, 240, 3), (35, 35, 35), dtype=np.uint8)
        self.white_points = np.array([[30, 25], [210, 25], [210, 90], [30, 90]], dtype=np.float32)
        cv2.fillConvexPoly(image, self.white_points.astype(np.int32), (230, 230, 230))

        selected = select_candidate(image)

        self.assertIsNotNone(selected)
        self.assertLess(self._corner_error(selected.points, self.white_points), 0.03)

    def test_manual_full_frame_quad_can_be_small_relative_to_image(self):
        image = np.full((1080, 1920, 3), (35, 35, 35), dtype=np.uint8)
        points = [[900, 500], [1080, 500], [1080, 560], [900, 560]]

        with self.assertRaises(ValueError):
            validate_points(points, width=1920, height=1080)
        warped, ordered, _ = warp_candidate(
            image, points, min_area_ratio=0.00002, max_side_ratio=30.0
        )

        self.assertEqual(ordered.shape, (4, 2))
        self.assertEqual(warped.shape[0], 60)
        self.assertEqual(warped.shape[1], 180)

    def test_automatic_candidate_touching_crop_boundary_is_not_safe(self):
        self.assertFalse(
            candidate_is_safe(
                [[0, 20], [200, 20], [200, 80], [0, 80]], width=240, height=120
            )
        )
        self.assertTrue(
            candidate_is_safe(
                [[20, 20], [200, 20], [200, 80], [20, 80]], width=240, height=120
            )
        )

    def test_warped_quality_gate_rejects_flat_output(self):
        flat = np.full((40, 120, 3), 128, dtype=np.uint8)
        self.assertFalse(warped_quality_ok(flat))

    def test_automatic_selection_rejects_blank_image(self):
        self.assertIsNone(select_candidate(np.zeros((120, 240, 3), dtype=np.uint8)))

    def _plate_fixture(self, plate_color, background_color):
        image = np.full((120, 240, 3), background_color, dtype=np.uint8)
        self.white_points = np.array([[35, 28], [205, 18], [215, 88], [28, 96]], dtype=np.float32)
        polygon = self.white_points.astype(np.int32)
        cv2.fillConvexPoly(image, polygon, plate_color)
        cv2.line(image, (70, 56), (175, 48), (10, 10, 10), 2)
        cv2.line(image, (75, 68), (180, 60), (10, 10, 10), 2)
        return image

    @staticmethod
    def _corner_error(actual, expected):
        actual = order_points(actual)
        expected = order_points(expected)
        diagonal = np.linalg.norm(expected[0] - expected[2])
        return float(np.max(np.linalg.norm(actual - expected, axis=1)) / diagonal)

    def test_known_perspective_fixture_has_four_reference_corners(self):
        source = np.zeros((100, 200, 3), dtype=np.uint8)
        cv2.rectangle(source, (20, 20), (180, 80), (255, 255, 255), -1)
        cv2.line(source, (45, 50), (155, 50), (0, 0, 0), 2)
        reference = np.array(
            [[20, 20], [180, 20], [180, 80], [20, 80]], dtype=np.float32
        )

        self.assertEqual(reference.shape, (4, 2))
        self.assertGreater(float(source[30, 100].mean()), 0)


if __name__ == "__main__":
    unittest.main()
