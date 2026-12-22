#!/usr/bin/env python3
"""Train, validate, and package one non-active candidate from a History ZIP."""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

SYNTH_TRAIN = 1000
SYNTH_VAL = 200


def resolve_tools(root: Path | None = None) -> dict[str, Path]:
    root = Path(root or Path(__file__).resolve().parent).resolve()
    if (root / "pack" / "scripts" / "make_config.py").is_file():
        tools = {
            "root": root,
            "prepare": root / "prepare_history_candidate.py",
            "make_config": root / "pack" / "scripts" / "make_config.py",
            "template": root / "rec_ppocrv4_en_plat.yml",
            "export": root / "export_onnx.py",
            "finalize": root / "finalize_history_candidate.py",
        }
    else:
        tools = {
            "root": root,
            "prepare": root / "prepare_history_candidate.py",
            "make_config": root / "scripts" / "make_config.py",
            "template": root / "config_ppocrv4_en_plat.yml",
            "export": root / "export_onnx.py",
            "finalize": root / "finalize_history_candidate.py",
        }
    missing = [str(path) for name, path in tools.items() if name != "root" and not path.is_file()]
    if missing:
        raise FileNotFoundError(f"trainer pack is missing required tools: {', '.join(missing)}")
    return tools


def run_checked(command: list[str], cwd: Path) -> None:
    subprocess.run(command, check=True, cwd=str(cwd))


def run_candidate(dataset_zip: Path, work_dir: Path, output_dir: Path, seed: int = 20261222) -> Path:
    dataset_zip = Path(dataset_zip).expanduser().resolve()
    work_dir = Path(work_dir).expanduser().resolve()
    output_dir = Path(output_dir).expanduser().resolve()
    if not dataset_zip.is_file():
        raise FileNotFoundError(f"History ZIP not found: {dataset_zip}")
    tools = resolve_tools()
    paddle_dir = work_dir / "PaddleOCR"
    train_script = paddle_dir / "tools" / "train.py"
    checkpoint = work_dir / "en_PP-OCRv4_rec_train" / "best_accuracy.pdparams"
    if not train_script.is_file() or not checkpoint.is_file():
        raise FileNotFoundError("trainer setup incomplete; PaddleOCR tools/train.py and pretrained checkpoint are required")

    run_id = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    run_dir = work_dir / "runs" / run_id
    dataset_dir = run_dir / "dataset_ocr"
    model_dir = run_dir / "out_ocr"
    config_path = run_dir / "config_gpu.yml"
    model_path = run_dir / "candidate.onnx"
    dictionary_path = run_dir / "charset_nospace.txt"
    candidate_path = output_dir / f"candidate_{run_id}.zip"
    run_dir.mkdir(parents=True, exist_ok=False)
    output_dir.mkdir(parents=True, exist_ok=True)

    commands = [
        ([sys.executable, str(tools["prepare"]), "--input", str(dataset_zip), "--out", str(dataset_dir), "--seed", str(seed), "--synth-train", str(SYNTH_TRAIN), "--synth-val", str(SYNTH_VAL)], tools["root"]),
        ([sys.executable, str(tools["make_config"]), str(work_dir), str(tools["template"]), str(config_path), "--dataset-dir", str(dataset_dir), "--save-model-dir", str(model_dir)], tools["root"]),
        ([sys.executable, str(train_script), "-c", str(config_path)], paddle_dir),
        ([sys.executable, str(tools["export"]), "--paddleocr-dir", str(paddle_dir), "--config", str(config_path), "--model", str(model_dir / "best_accuracy"), "--infer-dir", str(run_dir / "export_infer"), "--out", str(model_path)], tools["root"]),
    ]
    for command, cwd in commands:
        run_checked(command, cwd)

    if not model_path.is_file():
        raise FileNotFoundError(f"ONNX export did not create {model_path}")
    shutil.copy2(dataset_dir / "charset_nospace.txt", dictionary_path)
    finalize_command = [
        sys.executable,
        str(tools["finalize"]),
        "--model",
        str(model_path),
        "--dict",
        str(dictionary_path),
        "--test-csv",
        str(dataset_dir / "test.csv"),
        "--manifest",
        str(dataset_dir / "dataset_manifest.json"),
        "--out",
        str(candidate_path),
        "--run-id",
        run_id,
    ]
    run_checked(finalize_command, tools["root"])
    if not candidate_path.is_file():
        raise FileNotFoundError(f"candidate finalizer did not create {candidate_path}")
    return candidate_path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dataset-zip", required=True, type=Path)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--seed", type=int, default=20261222)
    args = parser.parse_args()
    candidate = run_candidate(args.dataset_zip, args.work_dir, args.output_dir, args.seed)
    print(f"candidate bundle: {candidate}")


if __name__ == "__main__":
    main()
