#!/usr/bin/env python3
"""Benchmark the bundled NanoDet vehicle detector on representative frames.

This tool is deliberately independent from the backend and never changes the
application database or model selection. Run it in the documented Python
container so the host environment does not need ONNX Runtime installed.
"""

from __future__ import annotations

import argparse
import glob
import json
import math
import os
import time
from pathlib import Path
from typing import Any

import numpy as np
import onnxruntime as ort
from PIL import Image

IMAGE_SIZE = 416
STRIDES = (8, 16, 32, 64)
REG_MAX = 7
SUPPORTED_CLASSES = {
    2: "car",
    3: "motorcycle",
    5: "bus",
    7: "truck",
}
MEAN = np.array([103.53, 116.28, 123.675], dtype=np.float32)
STD = np.array([57.375, 57.12, 58.395], dtype=np.float32)


class NanoDetContractError(ValueError):
    """The ONNX file is not the expected NanoDet Plus six-head artifact."""


def supported_vehicle_class(class_id: int) -> str | None:
    return SUPPORTED_CLASSES.get(int(class_id))


def _percentile_nearest_rank(values: list[float], percentile: float) -> float:
    if not values:
        raise ValueError("latency list must not be empty")
    ordered = sorted(values)
    index = max(0, math.ceil(percentile / 100 * len(ordered)) - 1)
    return ordered[index]


def summarize_latencies(values: list[float]) -> dict[str, float]:
    if not values:
        raise ValueError("latency list must not be empty")
    ordered = sorted(values)
    middle = len(ordered) // 2
    if len(ordered) % 2:
        median = ordered[middle]
    else:
        median = (ordered[middle - 1] + ordered[middle]) / 2
    return {
        "median": median,
        "p95": _percentile_nearest_rank(ordered, 95),
        "min": ordered[0],
        "max": ordered[-1],
    }


def _letterbox(image: Image.Image) -> tuple[np.ndarray, tuple[int, int, int, int, int, int]]:
    source = np.asarray(image.convert("RGB"))
    height, width = source.shape[:2]
    top = left = 0
    new_height = new_width = IMAGE_SIZE

    if height != width:
        ratio = height / width
        if ratio > 1:
            new_width = int(IMAGE_SIZE / ratio)
            resized = np.asarray(
                Image.fromarray(source).resize((new_width, IMAGE_SIZE), Image.Resampling.BILINEAR)
            )
            left = int((IMAGE_SIZE - new_width) * 0.5)
            output = np.zeros((IMAGE_SIZE, IMAGE_SIZE, 3), dtype=np.uint8)
            output[:, left : left + new_width] = resized
        else:
            new_height = int(IMAGE_SIZE * ratio)
            resized = np.asarray(
                Image.fromarray(source).resize((IMAGE_SIZE, new_height), Image.Resampling.BILINEAR)
            )
            top = int((IMAGE_SIZE - new_height) * 0.5)
            output = np.zeros((IMAGE_SIZE, IMAGE_SIZE, 3), dtype=np.uint8)
            output[top : top + new_height, :] = resized
    else:
        output = np.asarray(
            Image.fromarray(source).resize((IMAGE_SIZE, IMAGE_SIZE), Image.Resampling.BILINEAR)
        )

    return output.astype(np.float32), (height, width, top, left, new_height, new_width)


def _anchors() -> np.ndarray:
    levels = []
    for stride in STRIDES:
        size = IMAGE_SIZE // stride
        y, x = np.meshgrid(np.arange(size), np.arange(size), indexing="ij")
        levels.append(
            np.column_stack(
                (
                    x.reshape(-1) * stride + 0.5 * (stride - 1),
                    y.reshape(-1) * stride + 0.5 * (stride - 1),
                )
            )
        )
    return np.concatenate(levels, axis=0)


ANCHORS = _anchors()


def _nms(boxes: np.ndarray, scores: np.ndarray, threshold: float) -> list[int]:
    order = scores.argsort()[::-1]
    keep: list[int] = []
    while order.size:
        current = int(order[0])
        keep.append(current)
        if order.size == 1:
            break
        rest = order[1:]
        x1 = np.maximum(boxes[current, 0], boxes[rest, 0])
        y1 = np.maximum(boxes[current, 1], boxes[rest, 1])
        x2 = np.minimum(boxes[current, 2], boxes[rest, 2])
        y2 = np.minimum(boxes[current, 3], boxes[rest, 3])
        intersection = np.maximum(0, x2 - x1) * np.maximum(0, y2 - y1)
        area_current = max(0, boxes[current, 2] - boxes[current, 0]) * max(
            0, boxes[current, 3] - boxes[current, 1]
        )
        area_rest = np.maximum(0, boxes[rest, 2] - boxes[rest, 0]) * np.maximum(
            0, boxes[rest, 3] - boxes[rest, 1]
        )
        overlap = intersection / np.maximum(area_current + area_rest - intersection, 1e-6)
        order = rest[overlap <= threshold]
    return keep


def _decode(
    outputs: list[np.ndarray], confidence_threshold: float, nms_threshold: float
) -> list[tuple[np.ndarray, float, int]]:
    if len(outputs) != 6:
        raise NanoDetContractError(f"expected six NanoDet outputs, got {len(outputs)}")

    class_outputs = outputs[:3]
    box_outputs = outputs[3:]
    boxes: list[np.ndarray] = []
    scores: list[np.ndarray] = []
    class_ids: list[np.ndarray] = []
    offset = 0
    project = np.arange(REG_MAX + 1, dtype=np.float32)

    for stride, class_output, box_output in zip(STRIDES, class_outputs, box_outputs):
        classes = np.asarray(class_output)[0]
        regressions = np.asarray(box_output)[0]
        if classes.ndim != 2 or regressions.ndim != 2 or classes.shape[0] != regressions.shape[0]:
            raise NanoDetContractError("NanoDet class/box head shapes do not match")
        if classes.shape[1] != 80 or regressions.shape[1] != 4 * (REG_MAX + 1):
            raise NanoDetContractError("NanoDet head dimensions are not COCO/reg_max=7")

        logits = regressions.reshape(-1, REG_MAX + 1)
        logits = logits - logits.max(axis=1, keepdims=True)
        probabilities = np.exp(logits)
        probabilities /= probabilities.sum(axis=1, keepdims=True)
        distances = probabilities.dot(project).reshape(-1, 4) * stride
        anchors = ANCHORS[offset : offset + len(classes)]
        decoded = np.column_stack(
            (
                anchors[:, 0] - distances[:, 0],
                anchors[:, 1] - distances[:, 1],
                anchors[:, 0] + distances[:, 2],
                anchors[:, 1] + distances[:, 3],
            )
        )
        confidence = classes.max(axis=1)
        ids = classes.argmax(axis=1)
        mask = (confidence >= confidence_threshold) & np.isin(ids, list(SUPPORTED_CLASSES))
        boxes.append(decoded[mask])
        scores.append(confidence[mask])
        class_ids.append(ids[mask])
        offset += len(classes)

    if not boxes:
        return []
    all_boxes = np.concatenate(boxes)
    all_scores = np.concatenate(scores)
    all_class_ids = np.concatenate(class_ids)
    results: list[tuple[np.ndarray, float, int]] = []
    for class_id in SUPPORTED_CLASSES:
        indices = np.flatnonzero(all_class_ids == class_id)
        if len(indices) == 0:
            continue
        for index in _nms(all_boxes[indices], all_scores[indices], nms_threshold):
            actual = int(indices[index])
            results.append((all_boxes[actual], float(all_scores[actual]), class_id))
    return results


def _unletterbox(box: np.ndarray, metadata: tuple[int, int, int, int, int, int]) -> np.ndarray:
    height, width, top, left, new_height, new_width = metadata
    result = box.copy()
    if height == width:
        return result * (height / new_height)
    result[0] = max((result[0] - left) * width / new_width, 0)
    result[1] = max((result[1] - top) * height / new_height, 0)
    result[2] = min((result[2] - left) * width / new_width, width)
    result[3] = min((result[3] - top) * height / new_height, height)
    return result


class NanoDetBenchmark:
    def __init__(self, model_path: str, threads: int = 1):
        options = ort.SessionOptions()
        options.log_severity_level = 3
        options.intra_op_num_threads = max(1, threads)
        options.inter_op_num_threads = 1
        self.session = ort.InferenceSession(
            model_path, options, providers=["CPUExecutionProvider"]
        )
        self._validate_contract()
        self.input_name = self.session.get_inputs()[0].name

    def _validate_contract(self) -> None:
        inputs = self.session.get_inputs()
        outputs = self.session.get_outputs()
        if len(inputs) != 1 or inputs[0].shape != [1, 3, 416, 416]:
            raise NanoDetContractError(
                f"expected input [1,3,416,416], got {[x.shape for x in inputs]}"
            )
        if len(outputs) != 6:
            raise NanoDetContractError(f"expected six outputs, got {len(outputs)}")
        shapes = [output.shape for output in outputs]
        expected = [[1, 2704, 80], [1, 676, 80], [1, 169, 80], [1, 2704, 32], [1, 676, 32], [1, 169, 32]]
        if shapes != expected:
            raise NanoDetContractError(f"unexpected NanoDet output shapes: {shapes}")

    def detect(self, image: Image.Image) -> list[dict[str, Any]]:
        frame, metadata = _letterbox(image)
        frame = ((frame - MEAN) / STD).transpose(2, 0, 1)[None, ...].astype(np.float32)
        outputs = self.session.run(None, {self.input_name: frame})
        detections = _decode(outputs, confidence_threshold=0.35, nms_threshold=0.6)
        result = []
        for box, score, class_id in detections:
            source_box = _unletterbox(box, metadata)
            result.append(
                {
                    "class": supported_vehicle_class(class_id),
                    "class_id": class_id,
                    "score": float(score),
                    "box": [float(value) for value in source_box],
                }
            )
        return result


def _image_paths(input_dir: str, limit: int) -> list[str]:
    patterns = ("*.webp", "*.jpg", "*.jpeg", "*.png")
    paths = []
    for pattern in patterns:
        paths.extend(glob.glob(os.path.join(input_dir, "**", pattern), recursive=True))
    paths = sorted(set(paths))
    if not paths:
        raise FileNotFoundError(f"no supported images found under {input_dir}")
    if limit > 0 and len(paths) > limit:
        step = max(1, len(paths) // limit)
        paths = paths[::step][:limit]
    return paths


def run_benchmark(model_path: str, input_dir: str, threads: int, limit: int) -> dict[str, Any]:
    benchmark = NanoDetBenchmark(model_path, threads)
    paths = _image_paths(input_dir, limit)
    counts = {name: 0 for name in SUPPORTED_CLASSES.values()}
    latencies: list[float] = []
    examples: list[dict[str, Any]] = []
    frames_with_detection = 0
    total_detections = 0

    for path in paths:
        with Image.open(path) as image:
            start = time.perf_counter()
            detections = benchmark.detect(image)
            latencies.append((time.perf_counter() - start) * 1000)
        if detections:
            frames_with_detection += 1
            total_detections += len(detections)
            for detection in detections:
                counts[detection["class"]] += 1
            if len(examples) < 12:
                examples.append({"file": os.path.basename(path), "detections": detections})

    return {
        "model": os.path.abspath(model_path),
        "input_dir": os.path.abspath(input_dir),
        "threads": threads,
        "frames": len(paths),
        "frames_with_detection": frames_with_detection,
        "detections": total_detections,
        "class_detections": counts,
        "latency_ms": summarize_latencies(latencies),
        "examples": examples,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", required=True)
    parser.add_argument("--input-dir", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--threads", type=int, default=1)
    parser.add_argument("--limit", type=int, default=200)
    args = parser.parse_args()
    report = run_benchmark(args.model, args.input_dir, max(1, args.threads), args.limit)
    Path(args.output).parent.mkdir(parents=True, exist_ok=True)
    Path(args.output).write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
