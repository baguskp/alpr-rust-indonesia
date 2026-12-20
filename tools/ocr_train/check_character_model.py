"""Validate the ONNX contract for the experimental character detector."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
from typing import Mapping

try:
    from .character_annotations import CLASS_NAMES
except ImportError:  # script execution from tools/ocr_train
    from character_annotations import CLASS_NAMES


def inspect_model(path: Path) -> dict[str, object]:
    try:
        import onnxruntime as ort
    except ImportError as error:
        raise RuntimeError("onnxruntime is required to inspect an ONNX model") from error
    session = ort.InferenceSession(str(path), providers=["CPUExecutionProvider"])
    return {
        "model_sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
        "inputs": [
            {"name": item.name, "shape": list(item.shape), "type": item.type}
            for item in session.get_inputs()
        ],
        "outputs": [
            {"name": item.name, "shape": list(item.shape), "type": item.type}
            for item in session.get_outputs()
        ],
    }


def _positive_fixed(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value > 0


def validate_contract(metadata: Mapping[str, object]) -> list[str]:
    errors: list[str] = []
    inputs = metadata.get("inputs")
    if not isinstance(inputs, list) or len(inputs) != 1:
        errors.append("model must have exactly one input")
    else:
        item = inputs[0]
        shape = item.get("shape") if isinstance(item, Mapping) else None
        data_type = item.get("type") if isinstance(item, Mapping) else None
        if data_type != "tensor(float)":
            errors.append("input must be tensor(float)")
        if not isinstance(shape, list) or len(shape) != 4:
            errors.append("input shape must be [1,3,H,W]")
        else:
            if shape[0] != 1:
                errors.append("input batch dimension must be 1")
            if shape[1] != 3:
                errors.append("input must have 3 channels")
            if not _positive_fixed(shape[2]) or not _positive_fixed(shape[3]):
                errors.append("input H and W must be fixed positive dimensions")

    outputs = metadata.get("outputs")
    if not isinstance(outputs, list) or len(outputs) != 1:
        errors.append("model must have exactly one output")
    else:
        item = outputs[0]
        shape = item.get("shape") if isinstance(item, Mapping) else None
        data_type = item.get("type") if isinstance(item, Mapping) else None
        if data_type != "tensor(float)":
            errors.append("output must be tensor(float)")
        if not isinstance(shape, list) or len(shape) != 3:
            errors.append("output shape must be [1,N,6]")
        else:
            if shape[0] != 1:
                errors.append("output batch dimension must be 1")
            if shape[2] != 6:
                errors.append("output last dimension must be 6 (xyxy, confidence, class_id)")

    manifest = metadata.get("manifest")
    if not isinstance(manifest, Mapping):
        errors.append("model manifest is required")
        return errors
    if list(manifest.get("class_map", [])) != list(CLASS_NAMES):
        errors.append("manifest class_map does not match digits-then-letters order")
    model_hash = metadata.get("model_sha256")
    manifest_hash = manifest.get("sha256")
    if model_hash and manifest_hash and model_hash != manifest_hash:
        errors.append("model SHA-256 does not match manifest")
    for key in ("preprocessing", "nms", "framework", "repository_commit", "license_sources"):
        if key not in manifest:
            errors.append(f"manifest missing {key}")
    return errors


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("--manifest", type=Path, required=True)
    args = parser.parse_args()
    metadata = inspect_model(args.model)
    metadata["manifest"] = json.loads(args.manifest.read_text(encoding="utf-8"))
    errors = validate_contract(metadata)
    print(json.dumps(metadata, indent=2))
    if errors:
        print("INVALID CHARACTER MODEL CONTRACT:")
        for error in errors:
            print(f"- {error}")
        raise SystemExit(1)
    print("CHARACTER MODEL CONTRACT OK")


if __name__ == "__main__":
    main()
