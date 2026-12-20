#!/usr/bin/env python3
"""Score a labeled ALPR event replay without making field-accuracy claims.

Ground truth CSV columns: camera_id,timestamp,plate,readable
Events CSV columns: camera_id,timestamp,plate
JSON input may be a list or an object containing ``events``/``ground_truth``.
"""

from __future__ import annotations

import argparse
import csv
import json
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Iterable


def _load_rows(path: Path, key: str) -> list[dict[str, Any]]:
    if path.suffix.lower() == ".json":
        with path.open(encoding="utf-8") as stream:
            value = json.load(stream)
        if isinstance(value, list):
            rows = value
        elif isinstance(value, dict) and isinstance(value.get(key), list):
            rows = value[key]
        elif isinstance(value, dict) and isinstance(value.get("data"), list):
            rows = value["data"]
        else:
            raise ValueError(f"{path}: JSON harus berupa array atau object dengan '{key}'")
    else:
        with path.open(newline="", encoding="utf-8-sig") as stream:
            rows = list(csv.DictReader(stream))
    if not all(isinstance(row, dict) for row in rows):
        raise ValueError(f"{path}: setiap baris harus berupa object")
    return rows


def _as_bool(value: Any) -> bool:
    return str(value).strip().lower() not in {"", "0", "false", "no", "n", "tidak", "unreadable"}


def _timestamp(value: Any) -> float:
    if isinstance(value, (int, float)):
        return float(value)
    text = str(value).strip()
    try:
        return float(text)
    except ValueError:
        pass
    parsed = datetime.fromisoformat(text.replace("Z", "+00:00"))
    if parsed.tzinfo is None:
        parsed = parsed.replace(tzinfo=timezone.utc)
    return parsed.timestamp()


def _field(row: dict[str, Any], *names: str) -> Any:
    for name in names:
        if name in row and row[name] not in (None, ""):
            return row[name]
    raise ValueError(f"baris tidak memiliki field {names}: {row}")


def _plate(value: Any) -> str:
    return "".join(character for character in str(value).upper() if character.isalnum())


def _normalise(rows: Iterable[dict[str, Any]], *, ground_truth: bool) -> list[dict[str, Any]]:
    result = []
    for row in rows:
        result.append(
            {
                "camera_id": str(_field(row, "camera_id", "camera", "cam")),
                "timestamp": _timestamp(_field(row, "timestamp", "captured_at", "time")),
                "plate": _plate(_field(row, "plate", "text")),
                "readable": _as_bool(row.get("readable", True)) if ground_truth else True,
            }
        )
    return result


def evaluate(
    ground_truth: list[dict[str, Any]],
    events: list[dict[str, Any]],
    tolerance_seconds: float = 3.0,
) -> dict[str, Any]:
    if tolerance_seconds < 0:
        raise ValueError("tolerance_seconds harus >= 0")
    truth = _normalise(ground_truth, ground_truth=True)
    observed = _normalise(events, ground_truth=False)
    readable = [row for row in truth if row["readable"]]

    matched_event_indexes: set[int] = set()
    captured = 0
    exact = 0
    duplicate_events = 0
    for expected in readable:
        matches = [
            (index, event)
            for index, event in enumerate(observed)
            if event["camera_id"] == expected["camera_id"]
            and abs(event["timestamp"] - expected["timestamp"]) <= tolerance_seconds
        ]
        if not matches:
            continue
        captured += 1
        matched_event_indexes.update(index for index, _ in matches)
        duplicate_events += max(0, len(matches) - 1)
        if any(event["plate"] == expected["plate"] for _, event in matches):
            exact += 1

    false_positive_events = len(observed) - len(matched_event_indexes)
    readable_count = len(readable)
    event_count = len(observed)
    return {
        "readable_ground_truth": readable_count,
        "total_events": event_count,
        "captured": captured,
        "missed": readable_count - captured,
        "exact": exact,
        "duplicate_events": duplicate_events,
        "false_positive_events": false_positive_events,
        "capture_rate": captured / readable_count if readable_count else 0.0,
        "exact_rate": exact / captured if captured else 0.0,
        "duplicate_rate": duplicate_events / event_count if event_count else 0.0,
        "false_positive_rate": false_positive_events / event_count if event_count else 0.0,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("ground_truth", type=Path)
    parser.add_argument("events", type=Path)
    parser.add_argument("--tolerance-seconds", type=float, default=3.0)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()

    result = evaluate(
        _load_rows(args.ground_truth, "ground_truth"),
        _load_rows(args.events, "events"),
        args.tolerance_seconds,
    )
    output = json.dumps(result, indent=2, sort_keys=True)
    if args.out:
        args.out.write_text(output + "\n", encoding="utf-8")
    else:
        print(output)


if __name__ == "__main__":
    main()
