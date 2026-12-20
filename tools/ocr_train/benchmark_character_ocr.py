"""Benchmark existing Sequence OCR and YOLO character OCR on identical crops."""
from __future__ import annotations

import json
import math
import time
from pathlib import Path
from typing import Callable, Iterable, Mapping

try:
    from .benchmark_utils import score_detailed
    from .character_annotations import CLASS_NAMES
    from .character_geometry import CharacterPrediction, decode_registration
except ImportError:  # script execution from tools/ocr_train
    from benchmark_utils import score_detailed
    from character_annotations import CLASS_NAMES
    from character_geometry import CharacterPrediction, decode_registration

Predictor = Callable[[str], dict[str, object]]


def _method_metrics(rows: list[dict[str, object]]) -> dict[str, object]:
    result = score_detailed(rows)
    slices: dict[str, object] = {}
    dimensions = ("condition", "camera_id", "image_variant")
    for dimension in dimensions:
        values = sorted({str(row[dimension]) for row in rows if row.get(dimension) is not None})
        for value in values:
            selected = [row for row in rows if str(row.get(dimension)) == value]
            slices[f"{dimension}={value}"] = score_detailed(selected)
    result["slices"] = slices
    return result


def benchmark_rows(
    rows: Iterable[Mapping[str, object]],
    sequence_predictor: Predictor,
    character_predictor: Predictor,
) -> dict[str, object]:
    method_rows: dict[str, list[dict[str, object]]] = {"sequence": [], "character": []}
    failures: list[dict[str, object]] = []
    for source in rows:
        image = str(source["image"])
        truth = str(source["label"])
        for name, predictor in (("sequence", sequence_predictor), ("character", character_predictor)):
            started = time.perf_counter()
            started_cpu = time.process_time()
            try:
                result = dict(predictor(image))
                prediction = str(result.get("prediction", ""))
                status = str(result.get("status", "accepted" if prediction else "empty"))
                latency = float(result.get("latency_ms", (time.perf_counter() - started) * 1000.0))
                record = {
                    **result,
                    "image": image,
                    "truth": truth,
                    "prediction": prediction,
                    "status": status,
                    "latency_ms": latency,
                }
            except Exception as error:  # benchmark must report failures, not skip them
                record = {
                    "image": image,
                    "truth": truth,
                    "prediction": "",
                    "status": "failed",
                    "latency_ms": (time.perf_counter() - started) * 1000.0,
                    "error": str(error),
                }
            record["process_cpu_time_ms"] = (time.process_time() - started_cpu) * 1000.0
            for key in ("condition", "camera_id", "image_variant"):
                if key in source:
                    record[key] = source[key]
            method_rows[name].append(record)
            if record["status"] == "failed":
                failures.append({"method": name, **record})

    return {
        "methods": {name: _method_metrics(values) for name, values in method_rows.items()},
        "rows": method_rows,
        "failures": failures,
    }


def _sequence_predictor(model_path: Path) -> Predictor:
    import cv2

    try:
        from .benchmark_ocr_candidates import load_onnx, predict_onnx
    except ImportError:
        from benchmark_ocr_candidates import load_onnx, predict_onnx
    session, vocab = load_onnx(str(model_path))

    def predict(image_path: str) -> dict[str, object]:
        image = cv2.imread(image_path)
        if image is None:
            raise ValueError(f"image cannot be decoded: {image_path}")
        started = time.perf_counter()
        text = predict_onnx(session, vocab, image)
        return {
            "prediction": text,
            "status": "accepted" if text else "empty",
            "latency_ms": (time.perf_counter() - started) * 1000.0,
        }

    return predict


def _character_predictor(model_path: Path, confidence_threshold: float) -> Predictor:
    import cv2
    import numpy as np
    import onnxruntime as ort

    session = ort.InferenceSession(str(model_path), providers=["CPUExecutionProvider"])
    input_info = session.get_inputs()[0]
    shape = input_info.shape
    if len(shape) != 4 or not all(isinstance(value, int) for value in shape[1:]):
        raise ValueError(f"character model input must have fixed [1,3,H,W], got {shape}")
    _, channels, target_height, target_width = shape
    if channels != 3:
        raise ValueError(f"character model input must have 3 channels, got {channels}")

    def predict(image_path: str) -> dict[str, object]:
        image = cv2.imread(image_path)
        if image is None:
            raise ValueError(f"image cannot be decoded: {image_path}")
        started = time.perf_counter()
        original_height, original_width = image.shape[:2]
        rgb = cv2.cvtColor(image, cv2.COLOR_BGR2RGB)
        scale = min(target_width / original_width, target_height / original_height)
        resized_width = max(1, round(original_width * scale))
        resized_height = max(1, round(original_height * scale))
        resized = cv2.resize(rgb, (resized_width, resized_height), interpolation=cv2.INTER_LINEAR)
        padded = np.full((target_height, target_width, 3), 114, dtype=np.uint8)
        pad_x = (target_width - resized_width) // 2
        pad_y = (target_height - resized_height) // 2
        padded[pad_y : pad_y + resized_height, pad_x : pad_x + resized_width] = resized
        tensor = (padded.astype(np.float32) / 255.0).transpose(2, 0, 1)[None, ...]
        output = session.run(None, {input_info.name: tensor})[0]
        if output.ndim != 3 or output.shape[0] != 1 or output.shape[2] != 6:
            raise ValueError(f"character model output must be [1,N,6], got {output.shape}")
        predictions: list[CharacterPrediction] = []
        for x1, y1, x2, y2, score, class_id in output[0]:
            class_index = int(class_id)
            if score < confidence_threshold or not 0 <= class_index < len(CLASS_NAMES):
                continue
            predictions.append(
                CharacterPrediction(
                    CLASS_NAMES[class_index],
                    float(score),
                    (
                        max(0.0, (float(x1) - pad_x) / scale),
                        max(0.0, (float(y1) - pad_y) / scale),
                        min(float(original_width), (float(x2) - pad_x) / scale),
                        min(float(original_height), (float(y2) - pad_y) / scale),
                    ),
                )
            )
        decoded = decode_registration(predictions, original_width, original_height, confidence_threshold)
        return {
            "prediction": decoded.text,
            "status": "uncertain" if decoded.uncertain else ("accepted" if decoded.text else "empty"),
            "confidence": sum(item.confidence for item in decoded.characters) / len(decoded.characters) if decoded.characters else 0.0,
            "uncertainty_reasons": list(decoded.reasons),
            "latency_ms": (time.perf_counter() - started) * 1000.0,
        }

    return predict


def _resource_snapshot() -> dict[str, object]:
    result: dict[str, object] = {}
    try:
        import resource

        result["peak_rss"] = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        result["peak_rss_source"] = "resource"
    except (ImportError, AttributeError):
        try:
            import psutil

            result["peak_rss"] = psutil.Process().memory_info().rss
            result["peak_rss_source"] = "psutil"
        except ImportError:
            result["peak_rss"] = None
            result["peak_rss_source"] = "unavailable"
    return result


def main() -> None:
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--sequence-model", type=Path, required=True)
    parser.add_argument("--character-model", type=Path, required=True)
    parser.add_argument("--character-conf", type=float, default=0.50)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if not args.sequence_model.is_file() or not args.character_model.is_file():
        raise SystemExit("both --sequence-model and --character-model must exist")
    rows = [json.loads(line) for line in args.manifest.read_text(encoding="utf-8").splitlines() if line.strip()]
    if not rows:
        raise SystemExit("manifest is empty")
    started = time.perf_counter()
    result = benchmark_rows(rows, _sequence_predictor(args.sequence_model), _character_predictor(args.character_model, args.character_conf))
    result["resource"] = {
        "wall_time_ms": (time.perf_counter() - started) * 1000.0,
        **_resource_snapshot(),
    }
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(result["methods"], indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
