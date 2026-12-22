"""Dependency-free OCR benchmark rules shared by the benchmark and tests."""

from __future__ import annotations

import math
import statistics
from typing import Iterable


def resized_width(orig_width: int, orig_height: int, target_height: int = 48, max_width: int = 320) -> int:
    if orig_width < 1 or orig_height < 1:
        return 1
    return max(1, min(max_width, math.ceil(target_height * orig_width / orig_height)))


def is_complete_label(label: str) -> bool:
    value = label.strip().upper().replace(" ", "")
    return (
        4 <= len(value) <= 10
        and "?" not in value
        and value.isascii()
        and value.isalnum()
        and value[0].isalpha()
        and any(character.isdigit() for character in value)
    )


def edit_distance(left: str, right: str) -> int:
    previous = list(range(len(right) + 1))
    for left_index, left_char in enumerate(left, start=1):
        current = [left_index]
        for right_index, right_char in enumerate(right, start=1):
            current.append(
                min(
                    current[-1] + 1,
                    previous[right_index] + 1,
                    previous[right_index - 1] + (left_char != right_char),
                )
            )
        previous = current
    return previous[-1]


def score(predictions: Iterable[tuple[str, str, float]]) -> dict[str, float]:
    values = list(predictions)
    exact = sum(pred == truth for pred, truth, _ in values)
    truth_chars = sum(len(truth) for _, truth, _ in values)
    distance = sum(edit_distance(pred, truth) for pred, truth, _ in values)
    cer = distance / truth_chars if truth_chars else 0.0
    latencies = sorted(item[2] for item in values)
    p95 = latencies[min(len(latencies) - 1, math.ceil(len(latencies) * 0.95) - 1)] if latencies else 0.0
    return {
        "samples": float(len(values)),
        "exact_accuracy": exact / len(values) if values else 0.0,
        "cer": cer,
        "character_accuracy": max(0.0, 1.0 - cer),
        "mean_latency_ms": statistics.mean(item[2] for item in values) if values else 0.0,
        "p50_latency_ms": percentile(latencies, 0.50),
        "p95_latency_ms": p95,
    }


def percentile(values: Iterable[float], p: float) -> float:
    ordered = sorted(float(value) for value in values)
    if not ordered:
        return 0.0
    rank = max(0, min(len(ordered) - 1, math.ceil(len(ordered) * p) - 1))
    return ordered[rank]


def score_detailed(rows: Iterable[dict[str, object]]) -> dict[str, object]:
    values = list(rows)
    samples = len(values)
    accepted = [row for row in values if row.get("status") == "accepted"]
    uncertain = sum(row.get("status") == "uncertain" for row in values)
    empty = sum(row.get("status") == "empty" for row in values)
    failures = sum(row.get("status") == "failed" for row in values)
    wrong_confident = sum(
        row.get("status") == "accepted" and row.get("prediction", "") != row.get("truth", "")
        for row in values
    )
    truth_chars = sum(len(str(row.get("truth", ""))) for row in values)
    distance = sum(edit_distance(str(row.get("prediction", "")), str(row.get("truth", ""))) for row in values)
    latencies = [float(row.get("latency_ms", 0.0)) for row in values if row.get("status") != "failed"]
    result: dict[str, object] = {
        "samples": samples,
        "exact_accuracy": sum(row.get("prediction", "") == row.get("truth", "") for row in values) / samples if samples else 0.0,
        "cer": distance / truth_chars if truth_chars else 0.0,
        "character_accuracy": max(0.0, 1.0 - (distance / truth_chars if truth_chars else 0.0)),
        "coverage": len(accepted) / samples if samples else 0.0,
        "uncertain_rate": uncertain / samples if samples else 0.0,
        "empty_rate": empty / samples if samples else 0.0,
        "false_confident_rate": wrong_confident / samples if samples else 0.0,
        "false_confident_reads": wrong_confident,
        "failures": failures,
        "p50_latency_ms": percentile(latencies, 0.50),
        "p95_latency_ms": percentile(latencies, 0.95),
        "mean_latency_ms": statistics.mean(latencies) if latencies else 0.0,
    }
    return result
