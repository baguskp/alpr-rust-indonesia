#!/usr/bin/env python3
"""Build backend/assets/trainer_pack.zip — reusable host OCR trainer tools."""

import argparse
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
PACK = ROOT / "tools" / "ocr_train" / "pack"


def add_file(archive: zipfile.ZipFile, source: Path, arcname: str) -> None:
    if not source.is_file():
        raise SystemExit(f"source file not found: {source}")
    archive.write(source, f"trainer_pack/{arcname}")
    print(f"  + {arcname} ({source.stat().st_size} bytes)")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--dataset-zip", type=Path, default=None)
    parser.add_argument("--out", type=Path, default=ROOT / "backend" / "assets" / "trainer_pack.zip")
    return parser.parse_args(argv)


def build_pack(out: Path, dataset_zip: Path | None = None) -> Path:
    out = Path(out)
    if dataset_zip is not None:
        dataset_zip = Path(dataset_zip)
        if not dataset_zip.is_file():
            raise FileNotFoundError(f"dataset ZIP not found: {dataset_zip}")
        if dataset_zip.resolve() == out.resolve():
            raise ValueError("output ZIP cannot also be the input dataset ZIP")

    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
        add_file(archive, PACK / "README.md", "README.md")
        for name in (
            "trainer_server.py",
            "export_onnx.py",
            "prepare_history_candidate.py",
            "run_history_candidate.py",
            "finalize_history_candidate.py",
            "benchmark_ocr_candidates.py",
            "benchmark_utils.py",
            "split_dataset.py",
            "build_colab_dataset.py",
        ):
            add_file(archive, ROOT / "tools" / "ocr_train" / name, name)
        add_file(archive, ROOT / "tools" / "synth_ocr_dataset.py", "synth_ocr_dataset.py")
        add_file(archive, ROOT / "tools" / "ocr_train" / "rec_ppocrv4_en_plat.yml", "config_ppocrv4_en_plat.yml")
        for name in ("main.go", "main_test.go", "go.mod"):
            add_file(archive, ROOT / "tools" / "ocr_train" / "launcher" / name, f"launcher/{name}")
        executable = PACK / "trainer.exe"
        if executable.is_file():
            add_file(archive, executable, "trainer.exe")
        else:
            print("  (trainer.exe not found; run build_trainer_exe.ps1 to include it)")
        for source in sorted((ROOT / "tools" / "fonts").iterdir()):
            if source.is_file():
                add_file(archive, source, f"fonts/{source.name}")
        for source in sorted((PACK / "scripts").iterdir()):
            if source.is_file():
                add_file(archive, source, f"scripts/{source.name}")
        if dataset_zip is not None:
            add_file(archive, dataset_zip, "dataset_ocr.zip")
    print(f"finished: {out} ({out.stat().st_size / 1e6:.2f} MB)")
    return out


def main(argv: list[str] | None = None) -> None:
    args = parse_args(argv)
    try:
        build_pack(args.out, args.dataset_zip)
    except FileNotFoundError as error:
        raise SystemExit(str(error)) from error


if __name__ == "__main__":
    main()
