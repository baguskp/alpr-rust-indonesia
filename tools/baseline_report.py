#!/usr/bin/env python3
"""Convert Diagnostics JSON into a low-cardinality baseline CSV report.

Usage:
  python tools/baseline_report.py diagnostics.json --out baseline.csv
"""

import argparse
import csv
import json
from pathlib import Path
from typing import Any

METRIC_KEYS = (
    "frames_in",
    "frames_processed",
    "frames_dropped",
    "frames_submitted",
    "candidates",
    "normalized_ok",
    "ocr_attempted",
    "ocr_ok",
    "ocr_empty",
    "ocr_conf_rejected",
    "normalize_rejected",
    "rectify_attempted",
    "rectify_success",
    "rectify_rejected",
    "rectify_timeout",
    "uncertain_reads",
    "vote_pending",
    "vote_confirmed",
    "duplicate_suppressed",
    "persist_ok",
    "persist_failed",
    "queue_depth",
    "queue_latency_ms",
    "inference_latency_ms",
)


def load_payload(path: Path) -> dict[str, Any]:
    with path.open(encoding="utf-8") as stream:
        payload = json.load(stream)
    if not isinstance(payload, dict):
        raise ValueError("diagnostics JSON harus berupa object")
    return payload


ALIASES = {
    "frames_in": "frames_received",
    "candidates": "plate_candidates",
    "ocr_ok": "ocr_successful",
    "ocr_conf_rejected": "ocr_confidence_rejected",
    "normalize_rejected": "normalization_rejected",
    "vote_pending": "voting_pending",
    "vote_confirmed": "voting_confirmed",
    "persist_ok": "events_persisted",
    "persist_failed": "events_failed",
    "inference_latency_ms": "latency_ms",
}


def _metric_value(source: dict[str, Any], key: str) -> Any:
    value = source.get(key, source.get(ALIASES.get(key, ""), 0))
    if isinstance(value, dict):
        return value.get("avg", 0)
    return value


def _row(scope: str, source: dict[str, Any], camera_id: str = "") -> dict[str, Any]:
    row: dict[str, Any] = {"scope": scope}
    if camera_id:
        row["camera_id"] = camera_id
    for key in METRIC_KEYS:
        row[key] = _metric_value(source, key)
    # Engine/model are dimensions, not labels in metric names.
    if source.get("engine"):
        row["engine"] = source["engine"]
    if source.get("ocr_model"):
        row["ocr_model"] = source["ocr_model"]
    return row


def report_rows(payload: dict[str, Any]) -> list[dict[str, Any]]:
    rows = [_row("total", payload.get("funnel", {}))]
    cameras = payload.get("per_camera", {})
    if isinstance(cameras, dict):
        for camera_id, value in sorted(cameras.items(), key=lambda item: str(item[0])):
            if not isinstance(value, dict):
                continue
            rows.append(_row("camera", value, str(camera_id)))
            for dimension in value.get("engine_model_metrics", []):
                if isinstance(dimension, dict):
                    rows.append(_row("engine_model", dimension, str(camera_id)))
    for value in payload.get("accuracy_daily", []):
        if isinstance(value, dict):
            rows.append({"scope": "accuracy_daily", **value})
    for value in payload.get("accuracy_models", []):
        if isinstance(value, dict):
            rows.append({"scope": "accuracy_model", **value})
    return rows


def write_csv(rows: list[dict[str, Any]], path: Path) -> None:
    if not rows:
        raise ValueError("tidak ada baris baseline")
    columns = [
        "scope", "camera_id", "date", "model", *METRIC_KEYS,
        "engine", "ocr_model", "labeled", "verified", "corrected", "uncertain", "unverified",
    ]
    with path.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=columns, extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("diagnostics", type=Path)
    parser.add_argument("--out", type=Path, default=Path("baseline.csv"))
    args = parser.parse_args()
    write_csv(report_rows(load_payload(args.diagnostics)), args.out)
    print(f"baseline report: {args.out}")


if __name__ == "__main__":
    main()
