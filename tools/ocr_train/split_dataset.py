from collections import defaultdict
import random


def split_real_rows(rows: list[tuple[object, str]], rng: random.Random, val_frac: float):
    """Split real samples by label so one plate cannot leak across train/validation."""
    groups: dict[str, list[tuple[object, str]]] = defaultdict(list)
    for row in rows:
        groups[row[1]].append(row)

    labels = list(groups)
    rng.shuffle(labels)
    target = round(len(rows) * min(1.0, max(0.0, val_frac)))
    val_labels: set[str] = set()
    val_count = 0
    for label in labels:
        if val_count >= target and val_labels:
            break
        val_labels.add(label)
        val_count += len(groups[label])

    train = [row for label in labels if label not in val_labels for row in groups[label]]
    val = [row for label in labels if label in val_labels for row in groups[label]]
    return train, val


def split_real_rows_three_way(
    rows: list[tuple[object, str]],
    rng: random.Random,
    val_frac: float = 0.12,
    test_frac: float = 0.14,
) -> tuple[list[tuple[object, str]], list[tuple[object, str]], list[tuple[object, str]]]:
    """Split samples by label into train, validation, and test without leakage."""
    if not 0 < val_frac < 1 or not 0 < test_frac < 1 or val_frac + test_frac >= 1:
        raise ValueError("validation and test fractions must be positive and sum below one")

    groups: dict[str, list[tuple[object, str]]] = defaultdict(list)
    for row in rows:
        groups[row[1]].append(row)
    labels = list(groups)
    if len(labels) < 3:
        raise ValueError("three-way split requires at least three distinct labels")

    rng.shuffle(labels)
    train_target = max(1, round(len(rows) * (1 - val_frac - test_frac)))
    val_target = max(1, round(len(rows) * val_frac))
    train_labels: list[str] = []
    val_labels: list[str] = []
    test_labels: list[str] = []
    train_count = val_count = 0
    for index, label in enumerate(labels):
        remaining = len(labels) - index
        if train_count < train_target and remaining > 2:
            train_labels.append(label)
            train_count += len(groups[label])
        elif val_count < val_target and remaining > 1:
            val_labels.append(label)
            val_count += len(groups[label])
        else:
            test_labels.append(label)

    def collect(selected: list[str]) -> list[tuple[object, str]]:
        return [row for label in selected for row in groups[label]]

    return collect(train_labels), collect(val_labels), collect(test_labels)
