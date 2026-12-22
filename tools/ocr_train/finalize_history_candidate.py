#!/usr/bin/env python3
"""Validate a trained OCR model, score its held-out crops, and write a safe ZIP."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import re
import sys
import tempfile
import zipfile
from pathlib import Path
from typing import Any

import numpy as np
import onnxruntime as ort
from PIL import __version__ as pillow_version

import benchmark_ocr_candidates

CHARSET = list("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789")
RUN_ID_RE = re.compile(r"^[A-Za-z0-9_-]{1,80}$")
METRIC_KEYS = ("samples", "exact_accuracy", "cer", "character_accuracy", "mean_latency_ms", "p50_latency_ms", "p95_latency_ms")


def validate_dictionary(path: Path) -> list[str]:
    path = Path(path)
    if not path.is_file():
        raise FileNotFoundError(f"OCR dictionary not found: {path}")
    chars = path.read_text(encoding="utf-8").splitlines()
    if chars != CHARSET:
        raise ValueError("OCR dictionary must be the unique A-Z0-9 sequence")
    return chars


def validate_model(model_path: Path, dictionary: list[str]) -> None:
    model_path = Path(model_path)
    if not model_path.is_file():
        raise FileNotFoundError(f"ONNX candidate not found: {model_path}")
    session = ort.InferenceSession(str(model_path), providers=["CPUExecutionProvider"])
    inputs = session.get_inputs()
    outputs = session.get_outputs()
    if len(inputs) != 1 or inputs[0].type != "tensor(float)":
        raise ValueError("candidate ONNX must have one float32 input")
    if len(inputs[0].shape) != 4 or list(inputs[0].shape[-3:]) != [3, 48, 320]:
        raise ValueError(f"candidate ONNX input contract mismatch: {inputs[0].shape}")
    if len(outputs) != 1 or outputs[0].type != "tensor(float)":
        raise ValueError("candidate ONNX must have one float32 output")
    shape = outputs[0].shape
    if len(shape) != 3 or shape[-1] != len(dictionary) + 2:
        raise ValueError(f"candidate ONNX output contract mismatch: {shape}")
    result = session.run(None, {inputs[0].name: np.zeros((1, 3, 48, 320), dtype=np.float32)})
    if (
        len(result) != 1
        or result[0].ndim != 3
        or result[0].shape[0] != 1
        or result[0].shape[1] < 1
        or result[0].shape[-1] != len(dictionary) + 2
        or not np.isfinite(result[0]).all()
    ):
        raise ValueError(f"candidate ONNX inference output contract mismatch: {result[0].shape if result else None}")


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with Path(path).open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _count(value: Any) -> int:
    if not isinstance(value, int) or isinstance(value, bool) or value < 0:
        raise ValueError("dataset manifest contains an invalid count")
    return value


def _safe_dataset_summary(dataset_manifest: dict[str, Any]) -> dict[str, Any]:
    real_source = dataset_manifest.get("real", {})
    split_source = dataset_manifest.get("splits", {})
    synthetic_source = dataset_manifest.get("synthetic", {})
    real_keys = ("input_rows", "accepted_rows", "rejected_rows", "duplicates_removed", "conflict_rows_removed")
    split_keys = ("samples", "real_samples", "synthetic_samples", "unique_labels")
    summary = {
        "source_sha256": dataset_manifest.get("source_sha256"),
        "seed": _count(dataset_manifest.get("seed")),
        "split_ratios": {"train": 0.74, "validation": 0.12, "test": 0.14},
        "real": {key: _count(real_source.get(key, 0)) for key in real_keys},
        "splits": {
            name: {key: _count(split_source[name].get(key, 0)) for key in split_keys}
            for name in ("train", "validation", "test")
        },
        "synthetic": {
            name: _count(synthetic_source.get(name, 0))
            for name in ("train", "validation", "test")
        },
        "limitations": ["History export has no passage_id; split isolation is by normalized plate label."],
    }
    source_hash = summary["source_sha256"]
    if not isinstance(source_hash, str) or not re.fullmatch(r"[0-9a-f]{64}", source_hash):
        raise ValueError("dataset manifest source hash is invalid")
    return summary


def _safe_metrics(metrics: dict[str, object]) -> dict[str, float]:
    result = {}
    for key in METRIC_KEYS:
        value = metrics.get(key)
        if not isinstance(value, (int, float)) or isinstance(value, bool) or not math.isfinite(value):
            raise ValueError(f"benchmark metric is missing or invalid: {key}")
        result[key] = float(value)
    return result


def create_candidate_bundle(
    model_path: Path,
    dictionary_path: Path,
    metrics: dict[str, object],
    dataset_manifest: dict[str, object],
    output_path: Path,
    run_id: str,
) -> Path:
    model_path = Path(model_path)
    dictionary_path = Path(dictionary_path)
    output_path = Path(output_path)
    if not isinstance(run_id, str) or not RUN_ID_RE.fullmatch(run_id):
        raise ValueError("run id must contain only letters, digits, underscore, or hyphen")
    if not model_path.is_file() or not dictionary_path.is_file():
        raise FileNotFoundError("candidate ONNX and dictionary must both exist")
    if output_path.exists() or output_path.is_symlink():
        raise FileExistsError(f"candidate bundle already exists: {output_path}")

    validate_dictionary(dictionary_path)
    summary = _safe_dataset_summary(dataset_manifest)
    metrics = _safe_metrics(metrics)
    manifest = {
        "status": "non-active OCR candidate",
        "run_id": run_id,
        "model": {"file": "candidate.onnx", "sha256": _sha256_file(model_path)},
        "dictionary": {"file": "charset_nospace.txt", "sha256": _sha256_file(dictionary_path)},
        "training": {"recognizer": "PP-OCRv4", "PaddleOCR": "release/2.7", "epochs": 20, "seed": summary["seed"]},
        "dataset": summary,
        "onnx_contract": {"input": "[N,3,48,320] float32", "output": "[N,T,38] float32 CTC"},
        "tool_versions": {
            "python": sys.version.split()[0],
            "onnxruntime": ort.__version__,
            "numpy": np.__version__,
            "Pillow": pillow_version,
        },
    }
    readme = (
        "Non-active OCR candidate bundle.\n"
        "Metrics are OCR-only and were measured on held-out History crop images.\n"
        "This ZIP contains no History crops and does not activate or deploy the model.\n"
        "Run a separate Rust full-frame ALPR benchmark and field review before any activation.\n"
    )
    output_path.parent.mkdir(parents=True, exist_ok=True)
    fd, temporary = tempfile.mkstemp(prefix=f".{output_path.name}.", suffix=".tmp", dir=output_path.parent)
    os.close(fd)
    try:
        with zipfile.ZipFile(temporary, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            archive.write(model_path, "candidate.onnx")
            archive.write(dictionary_path, "charset_nospace.txt")
            archive.writestr("manifest.json", json.dumps(manifest, indent=2, sort_keys=True, allow_nan=False) + "\n")
            archive.writestr("metrics.json", json.dumps(metrics, indent=2, sort_keys=True, allow_nan=False) + "\n")
            archive.writestr("README.txt", readme)
        os.replace(temporary, output_path)
    except Exception:
        Path(temporary).unlink(missing_ok=True)
        raise
    return output_path


def finalize_candidate(
    model_path: Path,
    dictionary_path: Path,
    test_csv: Path,
    dataset_manifest_path: Path,
    output_path: Path,
    run_id: str,
) -> Path:
    model_path = Path(model_path)
    dictionary_path = Path(dictionary_path)
    if dictionary_path.resolve() != model_path.with_name("charset_nospace.txt").resolve():
        raise ValueError("charset_nospace.txt must be beside the ONNX model for benchmark parity")
    dictionary = validate_dictionary(dictionary_path)
    validate_model(model_path, dictionary)
    dataset_manifest = json.loads(Path(dataset_manifest_path).read_text(encoding="utf-8"))
    expected_rows = _count(dataset_manifest.get("splits", {}).get("test", {}).get("samples"))
    rows = benchmark_ocr_candidates.load_rows(str(test_csv))
    if expected_rows < 1 or len(rows) != expected_rows:
        raise ValueError(f"test rows mismatch: expected {expected_rows}, loaded {len(rows)}")
    metrics = benchmark_ocr_candidates.benchmark_onnx(str(model_path), rows)
    scored_rows = metrics.get("samples")
    if (
        not isinstance(scored_rows, (int, float))
        or isinstance(scored_rows, bool)
        or not math.isfinite(scored_rows)
        or scored_rows != expected_rows
    ):
        raise ValueError("not every held-out test row was scored")
    return create_candidate_bundle(model_path, dictionary_path, metrics, dataset_manifest, output_path, run_id)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", required=True, type=Path)
    parser.add_argument("--dict", required=True, dest="dictionary", type=Path)
    parser.add_argument("--test-csv", required=True, type=Path)
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--run-id", required=True)
    args = parser.parse_args()
    output = finalize_candidate(args.model, args.dictionary, args.test_csv, args.manifest, args.out, args.run_id)
    print(f"candidate bundle: {output}")


if __name__ == "__main__":
    main()
