"""Conservative geometry decoding for YOLO character detections."""
from __future__ import annotations

import math
import statistics
from dataclasses import dataclass
from typing import Sequence


@dataclass(frozen=True)
class CharacterPrediction:
    character: str
    confidence: float
    bbox: tuple[float, float, float, float]


@dataclass(frozen=True)
class DecodeResult:
    text: str
    characters: list[CharacterPrediction]
    uncertain: bool
    reasons: tuple[str, ...]


def _center_x(item: CharacterPrediction) -> float:
    return (item.bbox[0] + item.bbox[2]) / 2.0


def _center_y(item: CharacterPrediction) -> float:
    return (item.bbox[1] + item.bbox[3]) / 2.0


def _width(item: CharacterPrediction) -> float:
    return item.bbox[2] - item.bbox[0]


def _height(item: CharacterPrediction) -> float:
    return item.bbox[3] - item.bbox[1]


def _iou(left: CharacterPrediction, right: CharacterPrediction) -> float:
    x1 = max(left.bbox[0], right.bbox[0])
    y1 = max(left.bbox[1], right.bbox[1])
    x2 = min(left.bbox[2], right.bbox[2])
    y2 = min(left.bbox[3], right.bbox[3])
    intersection = max(0.0, x2 - x1) * max(0.0, y2 - y1)
    left_area = max(0.0, _width(left)) * max(0.0, _height(left))
    right_area = max(0.0, _width(right)) * max(0.0, _height(right))
    union = left_area + right_area - intersection
    return intersection / union if union > 0.0 else 0.0


def _valid(item: CharacterPrediction) -> bool:
    return (
        bool(item.character)
        and all(math.isfinite(value) for value in (item.confidence, *item.bbox))
        and item.confidence >= 0.0
        and _width(item) > 0.0
        and _height(item) > 0.0
    )


def class_aware_nms(
    predictions: Sequence[CharacterPrediction], iou_threshold: float
) -> list[CharacterPrediction]:
    """Keep the strongest non-overlapping prediction for each character class."""
    threshold = max(0.0, min(1.0, iou_threshold))
    kept: list[CharacterPrediction] = []
    for candidate in sorted(predictions, key=lambda item: item.confidence, reverse=True):
        if not _valid(candidate):
            continue
        duplicate = any(
            candidate.character == existing.character and _iou(candidate, existing) > threshold
            for existing in kept
        )
        if not duplicate:
            kept.append(candidate)
    return kept


def cluster_rows(predictions: Sequence[CharacterPrediction]) -> list[list[CharacterPrediction]]:
    """Cluster detections by center-Y using a tolerance relative to character height."""
    valid = sorted((item for item in predictions if _valid(item)), key=_center_y)
    if not valid:
        return []
    median_height = statistics.median(_height(item) for item in valid)
    tolerance = max(2.0, median_height * 0.55)
    rows: list[list[CharacterPrediction]] = []
    centers: list[float] = []
    for item in valid:
        center = _center_y(item)
        nearest = min(
            range(len(rows)),
            key=lambda index: abs(center - centers[index]),
            default=-1,
        )
        if nearest >= 0 and abs(center - centers[nearest]) <= tolerance:
            rows[nearest].append(item)
            centers[nearest] = statistics.mean(_center_y(value) for value in rows[nearest])
        else:
            rows.append([item])
            centers.append(center)
    for row in rows:
        row.sort(key=_center_x)
    rows.sort(key=lambda row: statistics.mean(_center_y(item) for item in row))
    return rows


def _row_height(row: Sequence[CharacterPrediction]) -> float:
    return statistics.median(_height(item) for item in row)


def _select_registration_rows(rows: Sequence[Sequence[CharacterPrediction]]) -> list[list[CharacterPrediction]]:
    if not rows:
        return []
    dominant_height = max(_row_height(row) for row in rows)
    selected = [
        list(row)
        for row in rows
        if _row_height(row) >= dominant_height * 0.65 or len(row) >= 2
    ]
    return selected


def _has_duplicate_overlap(predictions: Sequence[CharacterPrediction], iou_threshold: float = 0.5) -> bool:
    for index, left in enumerate(predictions):
        for right in predictions[index + 1 :]:
            if left.character == right.character and _iou(left, right) > iou_threshold:
                return True
    return False


def _has_large_gap(row: Sequence[CharacterPrediction]) -> bool:
    if len(row) < 3:
        return False
    ordered = sorted(row, key=_center_x)
    widths = [_width(item) for item in ordered]
    median_width = statistics.median(widths)
    median_height = statistics.median(_height(item) for item in ordered)
    threshold = max(median_width * 2.5, median_height * 1.5)
    return any(
        (right.bbox[0] - left.bbox[2]) > threshold
        for left, right in zip(ordered, ordered[1:])
    )


def decode_registration(
    predictions: Sequence[CharacterPrediction],
    image_width: int,
    image_height: int,
    confidence_threshold: float,
) -> DecodeResult:
    """Decode dominant registration rows without inventing missing characters."""
    del image_width, image_height
    reasons: list[str] = []
    valid = [item for item in predictions if _valid(item)]
    if len(valid) != len(predictions):
        reasons.append("invalid_geometry")
    if _has_duplicate_overlap(valid):
        reasons.append("duplicate_overlap")
    if not valid:
        return DecodeResult("", [], True, ("no_characters",))

    threshold = max(0.0, min(1.0, confidence_threshold))
    if any(item.confidence < threshold for item in valid):
        reasons.append("low_confidence")
    confident = [item for item in valid if item.confidence >= threshold]
    if not confident:
        return DecodeResult("", [], True, tuple(dict.fromkeys(reasons + ["no_confident_characters"])))

    deduplicated = class_aware_nms(confident, 0.5)
    rows = _select_registration_rows(cluster_rows(deduplicated))
    if not rows:
        return DecodeResult("", [], True, tuple(dict.fromkeys(reasons + ["ambiguous_rows"])))

    ordered: list[CharacterPrediction] = []
    for row in rows:
        row.sort(key=_center_x)
        ordered.extend(row)
        if _has_large_gap(row):
            reasons.append("large_gap")

    text = "".join(item.character for item in ordered)
    return DecodeResult(text, ordered, bool(reasons), tuple(dict.fromkeys(reasons)))
