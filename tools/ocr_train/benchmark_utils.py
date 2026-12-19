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
        "p95_latency_ms": p95,
    }
