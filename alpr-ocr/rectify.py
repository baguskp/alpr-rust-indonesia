"""Pure OpenCV geometry and candidate selection for plate rectification."""

from __future__ import annotations

import math
from dataclasses import dataclass

import cv2
import numpy as np

# Heuristic weights and thresholds are kept together so fixture tuning is explicit.
# Score = 42% side-edge support + 24% aspect plausibility + 24% relative area;
# candidates touching the crop boundary receive an 18-point penalty.
MIN_QUAD_AREA_RATIO = 0.015
MIN_SIDE_RATIO = 1.15
MAX_SIDE_RATIO = 20.0
MIN_EDGE_SUPPORT = 0.18
CANDIDATE_SCORE_THRESHOLD = 0.38


@dataclass(frozen=True)
class RectifyCandidate:
    points: np.ndarray
    score: float
    method: str


def order_points(points: np.ndarray | list[list[float]]) -> np.ndarray:
    points = np.asarray(points, dtype=np.float32)
    if points.shape != (4, 2):
        raise ValueError("expected exactly four points")
    sums = points.sum(axis=1)
    diffs = np.diff(points, axis=1).reshape(-1)
    ordered = np.empty((4, 2), dtype=np.float32)
    ordered[0] = points[np.argmin(sums)]
    ordered[2] = points[np.argmax(sums)]
    ordered[1] = points[np.argmin(diffs)]
    ordered[3] = points[np.argmax(diffs)]
    return ordered


def _polygon_area(points: np.ndarray) -> float:
    return abs(float(cv2.contourArea(points.astype(np.float32))))


def _crosses(points: np.ndarray) -> np.ndarray:
    values = []
    for index in range(4):
        first = points[(index + 1) % 4] - points[index]
        second = points[(index + 2) % 4] - points[(index + 1) % 4]
        values.append(float(first[0] * second[1] - first[1] * second[0]))
    return np.asarray(values, dtype=np.float32)


def validate_points(
    points: np.ndarray | list[list[float]],
    width: int,
    height: int,
    *,
    min_area_ratio: float = MIN_QUAD_AREA_RATIO,
    max_side_ratio: float = MAX_SIDE_RATIO,
) -> np.ndarray:
    raw = np.asarray(points, dtype=np.float64)
    if raw.shape != (4, 2) or not np.isfinite(raw).all():
        raise ValueError("rectification requires four finite points")
    if (raw[:, 0] < 0).any() or (raw[:, 1] < 0).any() or (raw[:, 0] >= width).any() or (raw[:, 1] >= height).any():
        raise ValueError("rectification points must be inside the image")

    ordered = order_points(raw.astype(np.float32))
    diagonal = math.hypot(width, height)
    distances = np.linalg.norm(ordered - np.roll(ordered, -1, axis=0), axis=1)
    if (distances <= max(1.0, diagonal * 0.005)).any():
        raise ValueError("rectification points must be unique")

    crosses = _crosses(ordered)
    if not bool((crosses > 0).all()) and not bool((crosses < 0).all()):
        raise ValueError("rectification points must form a convex quadrilateral")
    area = _polygon_area(ordered)
    if area < max(16.0, width * height * min_area_ratio):
        raise ValueError("rectification quadrilateral is too small")

    side_lengths = distances
    long_side = max(side_lengths[0], side_lengths[2])
    short_side = min(side_lengths[1], side_lengths[3])
    if short_side <= 0 or long_side / short_side < MIN_SIDE_RATIO or long_side / short_side > max_side_ratio:
        raise ValueError("rectification quadrilateral has an implausible aspect ratio")
    return ordered


def _scaled_kernel(image: np.ndarray, fraction: float = 0.018) -> np.ndarray:
    size = max(3, int(round(min(image.shape[:2]) * fraction)))
    if size % 2 == 0:
        size += 1
    return np.ones((size, size), dtype=np.uint8)


def preprocess_variants(image: np.ndarray) -> list[tuple[str, np.ndarray]]:
    gray = cv2.cvtColor(image, cv2.COLOR_BGR2GRAY)
    kernel = _scaled_kernel(image)
    clahe = cv2.createCLAHE(clipLimit=2.0, tileGridSize=(8, 8)).apply(gray)
    adaptive = cv2.adaptiveThreshold(clahe, 255, cv2.ADAPTIVE_THRESH_GAUSSIAN_C, cv2.THRESH_BINARY, 0 | 31, 7)
    adaptive_inv = cv2.bitwise_not(adaptive)
    edges = cv2.Canny(clahe, 40, 160)
    hsv = cv2.cvtColor(image, cv2.COLOR_BGR2HSV)
    yellow = cv2.inRange(hsv, np.array([10, 35, 45]), np.array([45, 255, 255]))
    white = cv2.inRange(hsv, np.array([0, 0, 80]), np.array([180, 100, 255]))
    dark = cv2.inRange(gray, 0, 95)
    return [
        ("clahe", cv2.morphologyEx(clahe, cv2.MORPH_CLOSE, kernel)),
        ("adaptive", cv2.morphologyEx(adaptive, cv2.MORPH_CLOSE, kernel)),
        ("adaptive-inverted", cv2.morphologyEx(adaptive_inv, cv2.MORPH_CLOSE, kernel)),
        ("canny", cv2.morphologyEx(edges, cv2.MORPH_CLOSE, kernel)),
        ("yellow", cv2.morphologyEx(yellow, cv2.MORPH_CLOSE, kernel)),
        ("white", cv2.morphologyEx(white, cv2.MORPH_CLOSE, kernel)),
        ("black", cv2.morphologyEx(dark, cv2.MORPH_CLOSE, kernel)),
    ]


def _dedupe_key(points: np.ndarray) -> tuple[int, ...]:
    return tuple(np.round(order_points(points).reshape(-1) / 3.0).astype(int).tolist())


def extract_candidates(mask: np.ndarray, image_shape: tuple[int, ...]) -> list[np.ndarray]:
    height, width = image_shape[:2]
    contours, _ = cv2.findContours(mask, cv2.RETR_LIST, cv2.CHAIN_APPROX_SIMPLE)
    found: list[np.ndarray] = []
    seen: set[tuple[int, ...]] = set()
    image_area = width * height
    for contour in contours:
        area = cv2.contourArea(contour)
        if area < image_area * MIN_QUAD_AREA_RATIO:
            continue
        perimeter = cv2.arcLength(contour, True)
        if perimeter <= 0:
            continue
        for epsilon_ratio in (0.01, 0.02, 0.03, 0.04):
            polygon = cv2.approxPolyDP(contour, epsilon_ratio * perimeter, True)
            if len(polygon) != 4:
                continue
            points = polygon.reshape(4, 2).astype(np.float32)
            try:
                validated = validate_points(points, width, height)
            except ValueError:
                continue
            key = _dedupe_key(validated)
            if key not in seen:
                seen.add(key)
                found.append(validated)
    return found


def _edge_support(edges: np.ndarray, points: np.ndarray) -> float:
    values: list[float] = []
    for start, end in zip(points, np.roll(points, -1, axis=0)):
        length = max(2, int(np.linalg.norm(end - start)))
        xs = np.rint(np.linspace(start[0], end[0], length)).astype(int)
        ys = np.rint(np.linspace(start[1], end[1], length)).astype(int)
        valid = (xs >= 0) & (xs < edges.shape[1]) & (ys >= 0) & (ys < edges.shape[0])
        values.append(float(np.mean(edges[ys[valid], xs[valid]] > 0)) if valid.any() else 0.0)
    return float(np.mean(values))


def score_candidate(image: np.ndarray, edges: np.ndarray, points: np.ndarray) -> float:
    height, width = image.shape[:2]
    area_ratio = _polygon_area(points) / float(width * height)
    side_lengths = np.linalg.norm(points - np.roll(points, -1, axis=0), axis=1)
    aspect = max(side_lengths[0], side_lengths[2]) / max(1.0, min(side_lengths[1], side_lengths[3]))
    support = _edge_support(edges, points)
    boundary_distance = np.min(np.concatenate([points[:, 0], points[:, 1], width - points[:, 0], height - points[:, 1]]))
    boundary_penalty = 0.0 if boundary_distance > max(2.0, min(width, height) * 0.02) else 0.18
    aspect_score = 1.0 if 1.5 <= aspect <= 12.0 else 0.35
    area_score = min(1.0, area_ratio / 0.55)
    return max(0.0, 0.42 * support + 0.24 * aspect_score + 0.24 * area_score - boundary_penalty)


def select_candidate(image: np.ndarray) -> RectifyCandidate | None:
    gray = cv2.cvtColor(image, cv2.COLOR_BGR2GRAY)
    edge_reference = cv2.Canny(cv2.GaussianBlur(gray, (5, 5), 0), 40, 160)
    best: RectifyCandidate | None = None
    for method, mask in preprocess_variants(image):
        for points in extract_candidates(mask, image.shape):
            score = score_candidate(image, edge_reference, points)
            if score >= CANDIDATE_SCORE_THRESHOLD and (best is None or score > best.score):
                best = RectifyCandidate(points=points, score=score, method="perspective")
    return best


def candidate_is_safe(
    points: np.ndarray | list[list[float]], width: int, height: int, margin: float = 2.0
) -> bool:
    """Reject automatic quads that depend on pixels outside the source crop."""
    raw = np.asarray(points, dtype=np.float32)
    if raw.shape != (4, 2) or not np.isfinite(raw).all():
        return False
    boundary = min(float(width), float(height)) * 0.02
    margin = max(float(margin), boundary)
    return bool(
        (raw[:, 0] > margin).all()
        and (raw[:, 1] > margin).all()
        and (raw[:, 0] < width - margin).all()
        and (raw[:, 1] < height - margin).all()
    )


def warped_quality_ok(warped: np.ndarray) -> bool:
    """Keep geometrically valid but unusable blank/degenerate outputs out of evidence."""
    if warped.ndim != 3 or warped.shape[0] < 24 or warped.shape[1] < 64:
        return False
    aspect = warped.shape[1] / float(warped.shape[0])
    if not 1.5 <= aspect <= 12.0:
        return False
    gray = cv2.cvtColor(warped, cv2.COLOR_BGR2GRAY)
    return float(gray.std()) >= 3.0


def warp_candidate(
    image: np.ndarray,
    points: np.ndarray | list[list[float]],
    *,
    min_area_ratio: float = MIN_QUAD_AREA_RATIO,
    max_side_ratio: float = MAX_SIDE_RATIO,
) -> tuple[np.ndarray, np.ndarray, float]:
    ordered = validate_points(
        points,
        image.shape[1],
        image.shape[0],
        min_area_ratio=min_area_ratio,
        max_side_ratio=max_side_ratio,
    )
    width = max(64, int(round(max(np.linalg.norm(ordered[1] - ordered[0]), np.linalg.norm(ordered[2] - ordered[3])))))
    height = max(24, int(round(max(np.linalg.norm(ordered[3] - ordered[0]), np.linalg.norm(ordered[2] - ordered[1])))))
    target = np.array([[0, 0], [width - 1, 0], [width - 1, height - 1], [0, height - 1]], dtype=np.float32)
    warped = cv2.warpPerspective(image, cv2.getPerspectiveTransform(ordered, target), (width, height))
    edges = cv2.Canny(cv2.cvtColor(image, cv2.COLOR_BGR2GRAY), 40, 160)
    return warped, ordered, score_candidate(image, edges, ordered)
