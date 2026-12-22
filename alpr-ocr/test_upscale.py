import os
import tempfile
import unittest

import numpy as np

from upscale import (
    MAX_INPUT_BYTES,
    crop_model_output,
    pad_to_square,
    resolve_upscaler_spec,
    tile_starts,
    tiled_upscale,
    validate_image_bytes,
)


class UpscaleHelpersTest(unittest.TestCase):
    def test_pad_to_square_preserves_image_and_returns_padding(self):
        image = np.zeros((20, 80, 3), dtype=np.uint8)
        image[:, :, 1] = 127

        padded, (left, top) = pad_to_square(image)

        self.assertEqual(padded.shape, (80, 80, 3))
        self.assertEqual((left, top), (0, 30))
        np.testing.assert_array_equal(padded[30:50, :, :], image)

    def test_validate_image_bytes_rejects_empty_and_oversized_payloads(self):
        with self.assertRaises(ValueError):
            validate_image_bytes(b"")

        with self.assertRaises(ValueError):
            validate_image_bytes(b"x" * (MAX_INPUT_BYTES + 1))

    def test_crop_model_output_uses_padded_image_scale(self):
        output = np.zeros((512, 512, 3), dtype=np.uint8)
        output[:, :, 0] = 255

        cropped = crop_model_output(
            output,
            original_width=276,
            original_height=155,
            padded_width=276,
            padded_height=276,
            left=0,
            top=60,
        )

        self.assertEqual(cropped.shape[:2], (288, 512))
        self.assertEqual(int(cropped[:, :, 0].mean()), 255)

    def test_tile_starts_cover_full_length_without_gaps(self):
        starts = tile_starts(600, 256, 16)

        self.assertEqual(starts[0], 0)
        self.assertGreaterEqual(starts[-1] + 256, 600)
        for earlier, later in zip(starts, starts[1:]):
            self.assertLessEqual(later, earlier + 256)

    def test_tiled_upscale_preserves_full_image_with_overlap_blending(self):
        image = np.arange(10 * 12 * 3, dtype=np.uint8).reshape(10, 12, 3)

        def double_bgr(tile):
            return np.repeat(np.repeat(tile, 2, axis=0), 2, axis=1)

        output = tiled_upscale(image, double_bgr, scale=2, tile_size=6, overlap=1)

        expected = double_bgr(image)
        self.assertEqual(output.shape, expected.shape)
        np.testing.assert_array_equal(output, expected)

    def test_resolve_upscaler_prefers_configured_ncnn_then_bundled_models(self):
        with tempfile.TemporaryDirectory() as directory:
            for name in ("high-fidelity-4x", "upscayl-lite-4x"):
                open(os.path.join(directory, name + ".param"), "wb").close()
                open(os.path.join(directory, name + ".bin"), "wb").close()
            kind, path = resolve_upscaler_spec("", directory, "/missing/model.onnx")
            self.assertEqual(kind, "ncnn")
            self.assertEqual(os.path.basename(path), "high-fidelity-4x.param")

            kind, path = resolve_upscaler_spec("upscayl-lite-4x", directory, "/missing/model.onnx")
            self.assertEqual(kind, "ncnn")
            self.assertEqual(os.path.basename(path), "upscayl-lite-4x.param")

            kind, path = resolve_upscaler_spec("", os.path.join(directory, "empty"), "/missing/model.onnx")
            self.assertEqual((kind, path), ("onnx", "/missing/model.onnx"))

if __name__ == "__main__":
    unittest.main()
