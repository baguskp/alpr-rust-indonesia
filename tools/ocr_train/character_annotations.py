"""Strict import and validation for manually reviewed YOLO character labels."""
from __future__ import annotations

import csv
from dataclasses import dataclass
from pathlib import Path
from typing import Mapping

CLASS_NAMES: tuple[str, ...] = tuple("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ")


@dataclass(frozen=True)
class CharacterBox:
    class_id: int
    character: str
    cx: float
    cy: float
    width: float
    height: float


def parse_yolo_line(line: str) -> CharacterBox:
    fields = line.strip().split()
    if len(fields) != 5:
        raise ValueError("YOLO annotation must contain class_id cx cy width height")
    try:
        class_id = int(fields[0])
        values = [float(value) for value in fields[1:]]
    except ValueError as error:
        raise ValueError("YOLO annotation values must be numeric") from error
    if not 0 <= class_id < len(CLASS_NAMES):
        raise ValueError(f"class_id {class_id} is outside 0..{len(CLASS_NAMES) - 1}")
    return CharacterBox(class_id, CLASS_NAMES[class_id], *values)


def validate_annotation(
    boxes: list[CharacterBox] | tuple[CharacterBox, ...], image_width: int, image_height: int
) -> list[str]:
    errors: list[str] = []
    if image_width <= 0 or image_height <= 0:
        return ["image dimensions must be positive"]
    for index, box in enumerate(boxes, start=1):
        values = (box.cx, box.cy, box.width, box.height)
        if any(not value == value or value in (float("inf"), float("-inf")) for value in values):
            errors.append(f"box {index}: values must be finite")
            continue
        if not all(0.0 <= value <= 1.0 for value in (box.cx, box.cy)):
            errors.append(f"box {index}: center must be normalized to [0,1]")
        if box.width <= 0.0 or box.height <= 0.0:
            errors.append(f"box {index}: width and height must be positive")
        if not 0.0 < box.width <= 1.0 or not 0.0 < box.height <= 1.0:
            errors.append(f"box {index}: size must be normalized to (0,1]")
        left = box.cx - box.width / 2.0
        right = box.cx + box.width / 2.0
        top = box.cy - box.height / 2.0
        bottom = box.cy + box.height / 2.0
        if left < 0.0 or top < 0.0 or right > 1.0 or bottom > 1.0:
            errors.append(f"box {index}: bounds must remain inside normalized image")
    return errors


def _annotation_path(annotation_dir: Path, value: str) -> Path:
    path = Path(value)
    if path.name != value or path.name in {".", ".."}:
        raise ValueError(f"annotation path is not a safe filename: {value}")
    result = annotation_dir / path.name
    if not result.is_file():
        raise ValueError(f"annotation file is missing: {value}")
    return result


def _read_boxes(path: Path) -> list[CharacterBox]:
    boxes: list[CharacterBox] = []
    for line_number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.strip():
            continue
        try:
            boxes.append(parse_yolo_line(line))
        except ValueError as error:
            raise ValueError(f"{path.name}:{line_number}: {error}") from error
    errors = validate_annotation(boxes, 1, 1)
    if errors:
        raise ValueError(f"{path.name}: " + "; ".join(errors))
    return boxes


def load_reviewed_annotations(
    annotation_dir: Path,
    review_csv: Path,
    manifest: Mapping[str, object],
) -> dict[str, list[CharacterBox]]:
    """Load only annotations explicitly marked verified by a reviewer."""
    required = {"image", "annotation_file", "verified", "reviewer"}
    with review_csv.open(newline="", encoding="utf-8") as handle:
        reader = csv.DictReader(handle)
        if not reader.fieldnames or not required.issubset(reader.fieldnames):
            missing = sorted(required - set(reader.fieldnames or []))
            raise ValueError(f"review CSV missing columns: {', '.join(missing)}")
        result: dict[str, list[CharacterBox]] = {}
        for row_number, row in enumerate(reader, start=2):
            image = (row.get("image") or "").strip()
            if not image:
                raise ValueError(f"review CSV row {row_number}: image is required")
            if row.get("verified", "").strip() != "1":
                raise ValueError(f"review CSV row {row_number}: annotation is not verified")
            if image not in manifest:
                raise ValueError(f"review CSV row {row_number}: image is absent from verified manifest")
            annotation_file = (row.get("annotation_file") or "").strip()
            if not annotation_file:
                raise ValueError(f"review CSV row {row_number}: annotation_file is required")
            result[image] = _read_boxes(_annotation_path(annotation_dir, annotation_file))
    return result
