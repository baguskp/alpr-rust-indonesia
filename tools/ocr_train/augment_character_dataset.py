"""Moderate bbox-aware CCTV augmentation for reviewed character crops."""
from __future__ import annotations

import io
import random
from pathlib import Path
from typing import Sequence

import numpy as np
from PIL import Image, ImageDraw, ImageEnhance, ImageFilter

try:
    from .character_annotations import CharacterBox
except ImportError:  # script execution from tools/ocr_train
    from character_annotations import CharacterBox


def _box_corners(box: CharacterBox, width: int, height: int) -> list[tuple[float, float]]:
    left = (box.cx - box.width / 2.0) * width
    right = (box.cx + box.width / 2.0) * width
    top = (box.cy - box.height / 2.0) * height
    bottom = (box.cy + box.height / 2.0) * height
    return [(left, top), (right, top), (right, bottom), (left, bottom)]


def _from_corners(box: CharacterBox, corners: Sequence[tuple[float, float]], width: int, height: int) -> CharacterBox | None:
    left = max(0.0, min(point[0] for point in corners))
    right = min(float(width), max(point[0] for point in corners))
    top = max(0.0, min(point[1] for point in corners))
    bottom = min(float(height), max(point[1] for point in corners))
    if right <= left or bottom <= top:
        return None
    return CharacterBox(
        box.class_id,
        box.character,
        ((left + right) / 2.0) / width,
        ((top + bottom) / 2.0) / height,
        (right - left) / width,
        (bottom - top) / height,
    )


def _rotate(image: Image.Image, boxes: Sequence[CharacterBox], angle: float) -> tuple[Image.Image, list[CharacterBox]]:
    width, height = image.size
    radians = np.deg2rad(-angle)
    cosine, sine = float(np.cos(radians)), float(np.sin(radians))
    center_x, center_y = width / 2.0, height / 2.0

    def transform(point: tuple[float, float]) -> tuple[float, float]:
        x, y = point[0] - center_x, point[1] - center_y
        return (x * cosine - y * sine + center_x, x * sine + y * cosine + center_y)

    transformed = []
    for box in boxes:
        mapped = _from_corners(box, [transform(point) for point in _box_corners(box, width, height)], width, height)
        if mapped is not None:
            transformed.append(mapped)
    return image.rotate(angle, resample=Image.Resampling.BILINEAR, expand=False), transformed


def _apply_occlusion(image: Image.Image, boxes: Sequence[CharacterBox], rng: random.Random) -> tuple[Image.Image, list[CharacterBox]]:
    width, height = image.size
    occlusion_width = max(1, int(width * rng.uniform(0.08, 0.18)))
    occlusion_height = max(1, int(height * rng.uniform(0.15, 0.35)))
    left = rng.randrange(max(1, width - occlusion_width + 1))
    top = rng.randrange(max(1, height - occlusion_height + 1))
    right, bottom = left + occlusion_width, top + occlusion_height
    draw = ImageDraw.Draw(image)
    draw.rectangle((left, top, right, bottom), fill=(45, 45, 45))
    kept: list[CharacterBox] = []
    for box in boxes:
        corners = _box_corners(box, width, height)
        box_left = min(point[0] for point in corners)
        box_right = max(point[0] for point in corners)
        box_top = min(point[1] for point in corners)
        box_bottom = max(point[1] for point in corners)
        intersection = max(0.0, min(box_right, right) - max(box_left, left)) * max(
            0.0, min(box_bottom, bottom) - max(box_top, top)
        )
        area = max(1.0, (box_right - box_left) * (box_bottom - box_top))
        if intersection / area <= 0.75:
            kept.append(box)
    return image, kept


def _apply_operation(
    image: Image.Image, boxes: list[CharacterBox], operation: str, rng: random.Random
) -> tuple[Image.Image, list[CharacterBox]]:
    if operation == "brightness":
        return ImageEnhance.Brightness(image).enhance(rng.uniform(0.70, 1.30)), boxes
    if operation == "contrast":
        return ImageEnhance.Contrast(image).enhance(rng.uniform(0.70, 1.35)), boxes
    if operation == "defocus":
        return image.filter(ImageFilter.GaussianBlur(rng.uniform(0.5, 1.4))), boxes
    if operation == "motion":
        return image.filter(ImageFilter.BoxBlur(rng.choice([1, 2]))), boxes
    if operation == "jpeg":
        buffer = io.BytesIO()
        image.save(buffer, format="JPEG", quality=rng.randint(45, 85))
        buffer.seek(0)
        return Image.open(buffer).convert("RGB"), boxes
    if operation == "shadow":
        overlay = Image.new("RGBA", image.size, (0, 0, 0, 0))
        draw = ImageDraw.Draw(overlay)
        width, height = image.size
        draw.rectangle((0, 0, width, rng.randint(max(1, height // 5), max(1, height // 2))), fill=(0, 0, 0, 70))
        return Image.alpha_composite(image.convert("RGBA"), overlay).convert("RGB"), boxes
    if operation == "glare":
        overlay = Image.new("RGBA", image.size, (0, 0, 0, 0))
        draw = ImageDraw.Draw(overlay)
        width, height = image.size
        radius = max(2, min(width, height) // 4)
        cx = rng.randint(radius, max(radius, width - radius))
        cy = rng.randint(radius, max(radius, height - radius))
        draw.ellipse((cx - radius, cy - radius, cx + radius, cy + radius), fill=(255, 255, 255, 75))
        return Image.alpha_composite(image.convert("RGBA"), overlay).convert("RGB"), boxes
    if operation == "rotate":
        return _rotate(image, boxes, rng.uniform(-5.0, 5.0))
    if operation == "occlusion":
        return _apply_occlusion(image, boxes, rng)
    raise ValueError(f"unknown augmentation operation: {operation}")


def augment_sample(
    image: np.ndarray,
    boxes: Sequence[CharacterBox],
    rng: random.Random,
    enabled: bool = True,
) -> tuple[np.ndarray, list[CharacterBox]]:
    if not enabled:
        return image.copy(), list(boxes)
    if image.ndim != 3 or image.shape[2] != 3:
        raise ValueError("image must be an HxWx3 RGB array")
    selected = [rng.choice(("brightness", "contrast"))]
    if rng.random() < 0.75:
        selected.append(rng.choice(("defocus", "motion")))
    if rng.random() < 0.75:
        selected.append("jpeg")
    if rng.random() < 0.75:
        selected.append(rng.choice(("rotate", "occlusion")))
    current = Image.fromarray(image.astype(np.uint8), mode="RGB")
    current_boxes = list(boxes)
    for operation in selected:
        current, current_boxes = _apply_operation(current, current_boxes, operation, rng)
    result = np.asarray(current.convert("RGB"), dtype=np.uint8)
    return result, current_boxes


def main() -> None:
    raise SystemExit("Use augment_sample() from the dataset exporter; no labels are generated automatically.")


if __name__ == "__main__":
    main()
