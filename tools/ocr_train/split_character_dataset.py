"""Deterministic passage-safe dataset splitting."""
from __future__ import annotations

import json
import random
from collections import defaultdict
from pathlib import Path
from typing import Mapping, Sequence


def assert_no_group_overlap(
    splits: Mapping[str, Sequence[Mapping[str, object]]], group_key: str = "passage_id"
) -> None:
    seen: dict[object, str] = {}
    for split_name, rows in splits.items():
        for row in rows:
            if group_key not in row or not row[group_key]:
                raise ValueError(f"row in {split_name} has no {group_key}")
            group = row[group_key]
            previous = seen.get(group)
            if previous is not None and previous != split_name:
                raise ValueError(f"{group_key} {group!r} appears in {previous} and {split_name}")
            seen[group] = split_name


def split_by_passage(
    rows: Sequence[Mapping[str, object]],
    seed: int,
    fractions: tuple[float, float, float],
) -> dict[str, list[Mapping[str, object]]]:
    if len(fractions) != 3 or any(value <= 0.0 for value in fractions) or abs(sum(fractions) - 1.0) > 1e-6:
        raise ValueError("fractions must be three positive values summing to 1")
    groups: dict[object, list[Mapping[str, object]]] = defaultdict(list)
    for row in rows:
        passage_id = row.get("passage_id")
        if not passage_id:
            raise ValueError("every row requires passage_id")
        groups[passage_id].append(row)

    names = ("train", "val", "test")
    targets = [len(rows) * fraction for fraction in fractions]
    output = {name: [] for name in names}
    counts = [0, 0, 0]
    group_ids = list(groups)
    random.Random(seed).shuffle(group_ids)
    for group_id in group_ids:
        index = min(
            range(3),
            key=lambda value: (counts[value] / targets[value], value),
        )
        output[names[index]].extend(groups[group_id])
        counts[index] += len(groups[group_id])
    assert_no_group_overlap(output)
    return output


def main() -> None:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=20261220)
    args = parser.parse_args()
    rows = [json.loads(line) for line in args.manifest.read_text(encoding="utf-8").splitlines() if line.strip()]
    splits = split_by_passage(rows, args.seed, (0.70, 0.15, 0.15))
    args.out.mkdir(parents=True, exist_ok=True)
    for name, values in splits.items():
        (args.out / f"{name}.jsonl").write_text(
            "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in values),
            encoding="utf-8",
        )
    (args.out / "split_report.json").write_text(
        json.dumps({"seed": args.seed, "counts": {name: len(values) for name, values in splits.items()}}, indent=2),
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
