"""Aggregate read-only Rust ALPR prediction JSONL into JSON, CSV, and Markdown."""
from __future__ import annotations

import argparse
import csv
import json
import math
from collections import defaultdict
from pathlib import Path
from typing import Any, Iterable

try:
    from .benchmark_utils import edit_distance, percentile
except ImportError:  # script execution from tools/ocr_train
    from benchmark_utils import edit_distance, percentile


DETECTION_LIMITATION = (
    "mAP/precision/recall/F1 are unavailable: historical detector boxes are machine prelabels, "
    "not independently reviewed ground truth; positive-only frames cannot establish false-positive precision."
)


def character_confusion(truth: str, prediction: str) -> dict[str, dict[str, int]]:
    """Align characters by edit distance, counting insertions and deletions explicitly."""
    rows, columns = len(truth), len(prediction)
    distance = [[0] * (columns + 1) for _ in range(rows + 1)]
    for i in range(rows + 1):
        distance[i][0] = i
    for j in range(columns + 1):
        distance[0][j] = j
    for i in range(1, rows + 1):
        for j in range(1, columns + 1):
            distance[i][j] = min(
                distance[i - 1][j] + 1,
                distance[i][j - 1] + 1,
                distance[i - 1][j - 1] + (truth[i - 1] != prediction[j - 1]),
            )

    matrix: dict[str, dict[str, int]] = defaultdict(lambda: defaultdict(int))
    i, j = rows, columns
    while i or j:
        if i and j and distance[i][j] == distance[i - 1][j - 1] + (truth[i - 1] != prediction[j - 1]):
            matrix[truth[i - 1]][prediction[j - 1]] += 1
            i -= 1
            j -= 1
        elif i and distance[i][j] == distance[i - 1][j] + 1:
            matrix[truth[i - 1]]["<DEL>"] += 1
            i -= 1
        else:
            matrix["<INS>"][prediction[j - 1]] += 1
            j -= 1
    return {truth_char: dict(counts) for truth_char, counts in sorted(matrix.items())}


def _merge_confusion(target: dict[str, dict[str, int]], source: dict[str, dict[str, int]]) -> None:
    for truth_char, predictions in source.items():
        counts = target.setdefault(truth_char, {})
        for predicted_char, count in predictions.items():
            counts[predicted_char] = counts.get(predicted_char, 0) + count


def _number(value: Any) -> float | None:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    value = float(value)
    return value if math.isfinite(value) else None


def _score_modality(rows: list[dict[str, Any]], key: str) -> dict[str, Any]:
    count = len(rows)
    truth_chars = sum(len(str(row.get("truth") or "")) for row in rows)
    raw_available = 0
    normalized_available = 0
    raw_exact = normalized_exact = raw_distance = normalized_distance = 0
    confidences: list[float] = []
    latencies: list[float] = []
    confusion: dict[str, dict[str, int]] = {}

    for row in rows:
        truth = str(row.get("truth") or "")
        modality = row.get(key) if isinstance(row.get(key), dict) else {}
        raw = modality.get("raw")
        normalized = modality.get("normalized")
        raw_is_available = isinstance(raw, str)
        normalized_is_available = isinstance(normalized, str)
        raw_available += raw_is_available
        normalized_available += normalized_is_available
        raw_value = raw if raw_is_available else ""
        normalized_value = normalized if normalized_is_available else ""
        raw_exact += raw_value == truth
        normalized_exact += normalized_value == truth
        raw_distance += edit_distance(raw_value, truth)
        normalized_distance += edit_distance(normalized_value, truth)
        _merge_confusion(confusion, character_confusion(truth, normalized_value))

        confidence = _number(modality.get("confidence"))
        latency = _number(modality.get("latency_ms"))
        if confidence is not None:
            confidences.append(confidence)
        if latency is not None:
            latencies.append(latency)

    return {
        "raw_exact": raw_exact / count if count else 0.0,
        "normalized_exact": normalized_exact / count if count else 0.0,
        "raw_cer": raw_distance / truth_chars if truth_chars else 0.0,
        "cer": normalized_distance / truth_chars if truth_chars else 0.0,
        "coverage": raw_available / count if count else 0.0,
        "normalized_coverage": normalized_available / count if count else 0.0,
        "available_predictions": raw_available,
        "normalized_predictions": normalized_available,
        "confidence_mean": sum(confidences) / len(confidences) if confidences else 0.0,
        "confidence_p50": percentile(confidences, 0.50),
        "confidence_p95": percentile(confidences, 0.95),
        "p50_latency_ms": percentile(latencies, 0.50),
        "p95_latency_ms": percentile(latencies, 0.95),
        "latency_samples": len(latencies),
        "normalized_confusion_matrix": confusion,
    }


def _group_key(row: dict[str, Any]) -> tuple[Any, ...]:
    models = row.get("models") if isinstance(row.get("models"), dict) else {}
    detector = models.get("detector") if isinstance(models.get("detector"), dict) else {}
    ocr = models.get("ocr") if isinstance(models.get("ocr"), dict) else {}
    dictionary = models.get("dictionary") if isinstance(models.get("dictionary"), dict) else {}
    return (
        row.get("requested_profile"),
        row.get("effective_profile"),
        detector.get("sha256"),
        ocr.get("sha256"),
        dictionary.get("sha256"),
        detector.get("provider"),
        ocr.get("provider"),
        json.dumps(row.get("preprocessing", {}), sort_keys=True, separators=(",", ":")),
        json.dumps(row.get("dataset_split", {}), sort_keys=True, separators=(",", ":")),
    )


def _score_group(rows: list[dict[str, Any]]) -> dict[str, Any]:
    first = rows[0]
    models = first.get("models") if isinstance(first.get("models"), dict) else {}
    detector = models.get("detector") if isinstance(models.get("detector"), dict) else {}
    ocr = models.get("ocr") if isinstance(models.get("ocr"), dict) else {}
    dictionary = models.get("dictionary") if isinstance(models.get("dictionary"), dict) else {}
    end_to_end = _score_modality(rows, "end_to_end")
    detected = 0
    no_detection = 0
    detector_errors = 0
    for row in rows:
        value = row.get("end_to_end") if isinstance(row.get("end_to_end"), dict) else {}
        detection_count = value.get("detection_count")
        if isinstance(detection_count, int) and detection_count > 0:
            detected += 1
        elif value.get("error"):
            detector_errors += 1
        else:
            no_detection += 1
    end_to_end.update(
        {
            "positive_frame_detection_coverage": detected / len(rows) if rows else 0.0,
            "no_detection_rate": no_detection / len(rows) if rows else 0.0,
            "detected_frames": detected,
            "no_detection_frames": no_detection,
            "detector_errors": detector_errors,
            "prediction_coverage": end_to_end["coverage"],
        }
    )
    split = first.get("dataset_split") if isinstance(first.get("dataset_split"), dict) else {}
    return {
        "requested_profile": first.get("requested_profile"),
        "effective_profile": first.get("effective_profile"),
        "sample_count": len(rows),
        "model_paths": {
            "detector": detector.get("path"),
            "ocr": ocr.get("path"),
            "dictionary": dictionary.get("path"),
        },
        "model_hashes": {
            "detector": detector.get("sha256"),
            "ocr": ocr.get("sha256"),
            "dictionary": dictionary.get("sha256"),
        },
        "providers": {"detector": detector.get("provider"), "ocr": ocr.get("provider")},
        "preprocessing": first.get("preprocessing", {}),
        "split_seed": split.get("seed"),
        "split_counts": split.get("split_counts", {}),
        "fallback_samples": sum(row.get("requested_profile") != row.get("effective_profile") for row in rows),
        "ocr_only": _score_modality(rows, "ocr_only"),
        "end_to_end": end_to_end,
        "detection_metrics": {
            "mAP": None,
            "precision": None,
            "recall": None,
            "f1": None,
            "reason": DETECTION_LIMITATION,
        },
    }


def build_report(rows: Iterable[dict[str, Any]]) -> dict[str, Any]:
    rows = list(rows)
    groups: dict[tuple[Any, ...], list[dict[str, Any]]] = defaultdict(list)
    for row in rows:
        groups[_group_key(row)].append(row)
    scored = [_score_group(values) for _, values in sorted(groups.items(), key=lambda item: str(item[0]))]
    return {
        "schema_version": 1,
        "sample_count": len(rows),
        "groups": scored,
        "limitations": [
            DETECTION_LIMITATION,
            "The dataset contains positive verified passages only; it cannot measure false-positive precision.",
            "Historical stored bboxes are detector-generated prelabels, not independent box ground truth.",
        ],
    }


def _read_predictions(paths: Iterable[Path]) -> list[dict[str, Any]]:
    rows = []
    for path in paths:
        with path.open(encoding="utf-8") as stream:
            for line_number, line in enumerate(stream, start=1):
                if line.strip():
                    try:
                        row = json.loads(line)
                    except json.JSONDecodeError as error:
                        raise ValueError(f"{path}:{line_number}: {error}") from error
                    if not isinstance(row, dict):
                        raise ValueError(f"{path}:{line_number}: prediction must be a JSON object")
                    if not isinstance(row.get("truth"), str):
                        raise ValueError(f"{path}:{line_number}: prediction is missing string truth")
                    rows.append(row)
    return rows


def _write_csv(path: Path, groups: list[dict[str, Any]]) -> None:
    columns = [
        "requested_profile", "effective_profile", "sample_count", "detector_sha256", "ocr_sha256",
        "detector_provider", "ocr_provider", "split_seed", "train_samples", "val_samples", "test_samples",
        "ocr_raw_exact", "ocr_normalized_exact", "ocr_cer", "ocr_coverage", "ocr_p95_ms",
        "e2e_raw_exact", "e2e_normalized_exact", "e2e_cer", "e2e_prediction_coverage",
        "positive_frame_detection_coverage", "no_detection_rate", "e2e_p95_ms", "fallback_samples",
    ]
    with path.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=columns)
        writer.writeheader()
        for group in groups:
            split = group["split_counts"]
            ocr, e2e = group["ocr_only"], group["end_to_end"]
            writer.writerow(
                {
                    "requested_profile": group["requested_profile"],
                    "effective_profile": group["effective_profile"],
                    "sample_count": group["sample_count"],
                    "detector_sha256": group["model_hashes"]["detector"],
                    "ocr_sha256": group["model_hashes"]["ocr"],
                    "detector_provider": group["providers"]["detector"],
                    "ocr_provider": group["providers"]["ocr"],
                    "split_seed": group["split_seed"],
                    "train_samples": split.get("train"),
                    "val_samples": split.get("val"),
                    "test_samples": split.get("test"),
                    "ocr_raw_exact": ocr["raw_exact"],
                    "ocr_normalized_exact": ocr["normalized_exact"],
                    "ocr_cer": ocr["cer"],
                    "ocr_coverage": ocr["coverage"],
                    "ocr_p95_ms": ocr["p95_latency_ms"],
                    "e2e_raw_exact": e2e["raw_exact"],
                    "e2e_normalized_exact": e2e["normalized_exact"],
                    "e2e_cer": e2e["cer"],
                    "e2e_prediction_coverage": e2e["prediction_coverage"],
                    "positive_frame_detection_coverage": e2e["positive_frame_detection_coverage"],
                    "no_detection_rate": e2e["no_detection_rate"],
                    "e2e_p95_ms": e2e["p95_latency_ms"],
                    "fallback_samples": group["fallback_samples"],
                }
            )


def _markdown(report: dict[str, Any]) -> str:
    if not report["groups"]:
        return "# VISTA ALPR benchmark\n\nNo benchmark predictions.\n"
    lines = [
        "# VISTA ALPR benchmark",
        "",
        "| Profile (effective) | Detector SHA-256 | OCR SHA-256 | Provider | OCR exact / CER | E2E exact / CER | Frame coverage | No detection | OCR p95 | E2E p95 |",
        "|---|---|---|---|---:|---:|---:|---:|---:|---:|",
    ]
    for group in report["groups"]:
        ocr, e2e = group["ocr_only"], group["end_to_end"]
        lines.append(
            f"| {group['requested_profile']} ({group['effective_profile']}) | "
            f"{str(group['model_hashes']['detector'])[:12]} | {str(group['model_hashes']['ocr'])[:12]} | "
            f"{group['providers']['detector']} / {group['providers']['ocr']} | "
            f"{ocr['normalized_exact']:.1%} / {ocr['cer']:.3f} | "
            f"{e2e['normalized_exact']:.1%} / {e2e['cer']:.3f} | "
            f"{e2e['positive_frame_detection_coverage']:.1%} | {e2e['no_detection_rate']:.1%} | "
            f"{ocr['p95_latency_ms']:.1f} ms | {e2e['p95_latency_ms']:.1f} ms |"
        )
    lines.extend(["", "## Limitations", "", *[f"- {item}" for item in report["limitations"]], ""])
    return "\n".join(lines)


def write_report(prediction_paths: Iterable[Path], output_prefix: Path) -> dict[str, Any]:
    report = build_report(_read_predictions(prediction_paths))
    output_prefix = Path(output_prefix)
    output_prefix.parent.mkdir(parents=True, exist_ok=True)
    output_prefix.with_suffix(".json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    _write_csv(output_prefix.with_suffix(".csv"), report["groups"])
    output_prefix.with_suffix(".md").write_text(_markdown(report), encoding="utf-8")
    with output_prefix.with_name(f"{output_prefix.name}.confusion.csv").open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream)
        writer.writerow(["profile", "effective_profile", "modality", "truth_char", "predicted_char", "count"])
        for group in report["groups"]:
            for modality in ("ocr_only", "end_to_end"):
                matrix = group[modality]["normalized_confusion_matrix"]
                for truth_char, predictions in matrix.items():
                    for predicted_char, count in predictions.items():
                        writer.writerow([group["requested_profile"], group["effective_profile"], modality, truth_char, predicted_char, count])
    return report


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, action="append", required=True, help="prediction JSONL; repeat for profiles A-D")
    parser.add_argument("--out", type=Path, required=True, help="output file prefix (writes .json, .csv, .md and .confusion.csv)")
    args = parser.parse_args()
    report = write_report(args.input, args.out)
    print(f"reported {report['sample_count']} prediction rows across {len(report['groups'])} model groups")


if __name__ == "__main__":
    main()
