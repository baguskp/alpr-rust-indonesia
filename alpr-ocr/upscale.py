"""CPU upscaling for evidence crops.

The original crop is always kept by the backend. This module only creates a
derived image for display/review; it must never be used as the source of truth
for OCR or audit decisions.
"""

import os
import threading

import cv2
import numpy as np
import onnxruntime as ort

MAX_INPUT_BYTES = 8 * 1024 * 1024
MODEL_INPUT_SIZE = int(os.getenv("ESRGAN_INPUT_SIZE", "128"))
MODEL_PATH = os.getenv("ESRGAN_MODEL", "/app/models/Real-ESRGAN-x4plus.onnx")
MODEL_DIR = os.getenv("ESRGAN_MODEL_DIR", "/app/models")
TILE_SIZE = int(os.getenv("ESRGAN_TILE_SIZE", "256"))
TILE_OVERLAP = int(os.getenv("ESRGAN_TILE_OVERLAP", "16"))
OUTPUT_QUALITY = int(os.getenv("ESRGAN_OUTPUT_QUALITY", "95"))


def validate_image_bytes(data: bytes) -> None:
    if not data:
        raise ValueError("empty image")
    if len(data) > MAX_INPUT_BYTES:
        raise ValueError("image too large")


def pad_to_square(image: np.ndarray) -> tuple[np.ndarray, tuple[int, int]]:
    height, width = image.shape[:2]
    side = max(height, width)
    top = (side - height) // 2
    left = (side - width) // 2
    padded = np.zeros((side, side, image.shape[2]), dtype=image.dtype)
    padded[top : top + height, left : left + width] = image
    return padded, (left, top)


def crop_model_output(
    output: np.ndarray,
    *,
    original_width: int,
    original_height: int,
    padded_width: int,
    padded_height: int,
    left: int,
    top: int,
) -> np.ndarray:
    """Remove the square padding using the actual model output scale."""
    scale_x = output.shape[1] / padded_width
    scale_y = output.shape[0] / padded_height
    x = round(left * scale_x)
    y = round(top * scale_y)
    width = round(original_width * scale_x)
    height = round(original_height * scale_y)
    return output[y : y + height, x : x + width]


def tile_starts(length: int, tile_size: int, overlap: int) -> list[int]:
    if length <= tile_size:
        return [0]
    step = max(1, tile_size - overlap)
    starts = list(range(0, length - tile_size + 1, step))
    if not starts or starts[-1] + tile_size < length:
        starts.append(max(0, length - tile_size))
    return starts


def _edge_weight(length: int, ramp_start: int, ramp_end: int) -> np.ndarray:
    weight = np.ones(length, dtype=np.float32)
    if ramp_start > 0:
        ramp = min(length, ramp_start)
        weight[:ramp] *= np.linspace(0.05, 1.0, ramp, dtype=np.float32)
    if ramp_end > 0:
        ramp = min(length, ramp_end)
        weight[-ramp:] *= np.linspace(1.0, 0.05, ramp, dtype=np.float32)
    return weight


def tiled_upscale(
    image: np.ndarray,
    upscale_fn,
    *,
    scale: int = 4,
    tile_size: int = TILE_SIZE,
    overlap: int = TILE_OVERLAP,
) -> np.ndarray:
    height, width = image.shape[:2]
    if height <= tile_size and width <= tile_size:
        return upscale_fn(image)
    overlap = min(overlap, max(0, min(height, width) // 4))
    ys = tile_starts(height, tile_size, overlap)
    xs = tile_starts(width, tile_size, overlap)
    accumulated = np.zeros((height * scale, width * scale, 3), dtype=np.float32)
    weights = np.zeros((height * scale, width * scale, 1), dtype=np.float32)
    for y0 in ys:
        y1 = min(height, y0 + tile_size)
        for x0 in xs:
            x1 = min(width, x0 + tile_size)
            tile = image[y0:y1, x0:x1]
            upscaled = upscale_fn(tile)
            expected_h = (y1 - y0) * scale
            expected_w = (x1 - x0) * scale
            if upscaled.shape[0] != expected_h or upscaled.shape[1] != expected_w:
                raise ValueError(
                    f"unexpected upscale shape {upscaled.shape[:2]}, expected {(expected_h, expected_w)}"
                )
            wy = _edge_weight(
                expected_h,
                overlap * scale if y0 > 0 else 0,
                overlap * scale if y1 < height else 0,
            )
            wx = _edge_weight(
                expected_w,
                overlap * scale if x0 > 0 else 0,
                overlap * scale if x1 < width else 0,
            )
            weight = wy[:, None] * wx[None, :]
            target_y = y0 * scale
            target_x = x0 * scale
            accumulated[
                target_y : target_y + expected_h,
                target_x : target_x + expected_w,
            ] += upscaled.astype(np.float32) * weight[:, :, None]
            weights[
                target_y : target_y + expected_h,
                target_x : target_x + expected_w,
            ] += weight[:, :, None]
    return np.clip(accumulated / np.maximum(weights, 1e-6), 0, 255).astype(np.uint8)


class RealEsrgan:
    def __init__(self, model_path: str = MODEL_PATH):
        options = ort.SessionOptions()
        options.intra_op_num_threads = max(
            1, int(os.getenv("ESRGAN_THREADS", str(min(os.cpu_count() or 2, 4))))
        )
        options.inter_op_num_threads = 1
        self.session = ort.InferenceSession(
            model_path,
            sess_options=options,
            providers=["CPUExecutionProvider"],
        )
        self.input_name = self.session.get_inputs()[0].name

    def enhance(self, image: np.ndarray) -> np.ndarray:
        original_height, original_width = image.shape[:2]
        padded, (left, top) = pad_to_square(image)
        model_input = cv2.resize(
            cv2.cvtColor(padded, cv2.COLOR_BGR2RGB),
            (MODEL_INPUT_SIZE, MODEL_INPUT_SIZE),
            interpolation=cv2.INTER_AREA,
        )
        tensor = (model_input.astype(np.float32) / 255.0).transpose(2, 0, 1)[None, ...]
        output = self.session.run(None, {self.input_name: tensor})[0]
        output = np.asarray(output)
        if output.ndim != 4 or output.shape[0] != 1:
            raise ValueError(f"unexpected ESRGAN output shape: {output.shape}")

        output = output[0].transpose(1, 2, 0)
        if output.min() < -0.05:
            output = (output + 1.0) / 2.0
        output = np.clip(output, 0.0, 1.0)
        output = (output * 255.0).round().astype(np.uint8)
        output = cv2.cvtColor(output, cv2.COLOR_RGB2BGR)

        return crop_model_output(
            output,
            original_width=original_width,
            original_height=original_height,
            padded_width=padded.shape[1],
            padded_height=padded.shape[0],
            left=left,
            top=top,
        )

    def enhance_bytes(self, data: bytes) -> bytes:
        validate_image_bytes(data)
        image = cv2.imdecode(np.frombuffer(data, dtype=np.uint8), cv2.IMREAD_COLOR)
        if image is None:
            raise ValueError("invalid image")
        enhanced = self.enhance(image)
        ok, encoded = cv2.imencode(
            ".webp",
            enhanced,
            [cv2.IMWRITE_WEBP_QUALITY, max(50, min(100, OUTPUT_QUALITY))],
        )
        if not ok:
            raise ValueError("failed to encode enhanced image")
        return encoded.tobytes()


class NcnnEsrgan:
    """Upscayl-compatible ncnn (param + bin) model on CPU with tiling."""

    def __init__(self, param_path: str):
        import ncnn

        self.ncnn = ncnn
        bin_path = os.path.splitext(param_path)[0] + ".bin"
        if not os.path.isfile(param_path) or not os.path.isfile(bin_path):
            raise ValueError(f"ncnn model pair not found: {param_path}")
        self.net = ncnn.Net()
        self.net.opt.use_vulkan_compute = False
        self.net.opt.num_threads = max(
            1, int(os.getenv("ESRGAN_THREADS", str(min(os.cpu_count() or 2, 4))))
        )
        if self.net.load_param(param_path) != 0:
            raise ValueError(f"failed to load ncnn param: {param_path}")
        if self.net.load_model(bin_path) != 0:
            raise ValueError(f"failed to load ncnn weights: {bin_path}")

    def _run_tile(self, tile: np.ndarray) -> np.ndarray:
        height, width = tile.shape[:2]
        mat = self.ncnn.Mat.from_pixels(
            np.ascontiguousarray(tile),
            self.ncnn.Mat.PixelType.PIXEL_BGR,
            width,
            height,
        )
        extractor = self.net.create_extractor()
        extractor.input("data", mat)
        ret, output = extractor.extract("output")
        if ret != 0:
            raise ValueError(f"ncnn inference failed: {ret}")
        array = np.asarray(output, dtype=np.float32)
        if array.ndim != 3 or array.shape[0] != 3:
            raise ValueError(f"unexpected ncnn output shape: {array.shape}")
        array = np.transpose(array, (1, 2, 0))
        return np.clip(array, 0, 255).astype(np.uint8)

    def enhance(self, image: np.ndarray) -> np.ndarray:
        return tiled_upscale(
            image,
            self._run_tile,
            scale=4,
            tile_size=TILE_SIZE,
            overlap=TILE_OVERLAP,
        )

    def enhance_bytes(self, data: bytes) -> bytes:
        validate_image_bytes(data)
        image = cv2.imdecode(np.frombuffer(data, dtype=np.uint8), cv2.IMREAD_COLOR)
        if image is None:
            raise ValueError("invalid image")
        enhanced = self.enhance(image)
        ok, encoded = cv2.imencode(
            ".webp",
            enhanced,
            [cv2.IMWRITE_WEBP_QUALITY, max(50, min(100, OUTPUT_QUALITY))],
        )
        if not ok:
            raise ValueError("failed to encode enhanced image")
        return encoded.tobytes()


def resolve_upscaler_spec(
    configured: str,
    model_dir: str = MODEL_DIR,
    fallback_onnx: str = MODEL_PATH,
) -> tuple[str, str]:
    configured = configured.strip()

    def ready(kind: str, path: str) -> bool:
        if kind == "onnx":
            return os.path.isfile(path)
        return os.path.isfile(path) and os.path.isfile(os.path.splitext(path)[0] + ".bin")

    if configured:
        lower = configured.lower()
        if lower.endswith(".onnx"):
            if ready("onnx", configured):
                return ("onnx", configured)
        else:
            param = (
                configured
                if lower.endswith(".param")
                else os.path.join(model_dir, configured + ".param")
            )
            if ready("ncnn", param):
                return ("ncnn", param)

    for name in ("high-fidelity-4x", "upscayl-lite-4x"):
        param = os.path.join(model_dir, name + ".param")
        if ready("ncnn", param):
            return ("ncnn", param)
    return ("onnx", fallback_onnx)


_upscaler = None
_upscaler_lock = threading.Lock()


def get_upscaler():
    global _upscaler
    if _upscaler is None:
        with _upscaler_lock:
            if _upscaler is None:
                kind, path = resolve_upscaler_spec(os.getenv("ESRGAN_MODEL", ""))
                _upscaler = NcnnEsrgan(path) if kind == "ncnn" else RealEsrgan(path)
    return _upscaler
