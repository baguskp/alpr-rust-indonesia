#!/usr/bin/env python3
"""Prepare a private History ZIP for reproducible OCR candidate training."""

from __future__ import annotations

import argparse
import csv
import hashlib
import io
import json
import os
import random
import re
import stat
import subprocess
import sys
import tempfile
import zipfile
from collections import defaultdict
from pathlib import Path, PurePosixPath

from PIL import Image

from split_dataset import split_real_rows_three_way

MAX_IMAGE_COUNT = 5000
MAX_IMAGE_BYTES = 16 * 1024 * 1024
MAX_IMAGE_PIXELS = 20_000_000
MAX_UNCOMPRESSED_BYTES = 512 * 1024 * 1024
CSV_FIELDS = {"file", "label", "plate_ocr", "plate_raw", "ocr_model", "verification"}
PLATE_RE = re.compile(r"^([A-Z]{1,2})([1-9][0-9]{0,3})([A-Z]{1,3})$")
CHARSET = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"


def safe_member(info: zipfile.ZipInfo) -> bool:
    """Accept only the History export layout; never extract archive paths."""
    name = info.filename
    if not name or "\\" in name or name.startswith("/"):
        return False
    path = PurePosixPath(name)
    if path.is_absolute() or any(part in {".", ".."} for part in path.parts):
        return False
    if path.parts and ":" in path.parts[0]:
        return False
    if stat.S_ISLNK(info.external_attr >> 16):
        return False
    if info.is_dir():
        return name == "images/"
    return name in {"dataset.csv", "README.txt"} or (
        len(path.parts) == 2 and path.parts[0] == "images" and bool(path.parts[1])
    )


def safe_image_member(file_field: str) -> str:
    value = file_field.strip()
    if not value or "\\" in value or value.startswith("/"):
        raise ValueError("unsafe image path")
    path = PurePosixPath(value)
    if path.is_absolute() or len(path.parts) != 2 or path.parts[0] != "images":
        raise ValueError("image path must be images/<filename>")
    if any(part in {".", ".."} for part in path.parts) or ":" in path.parts[0]:
        raise ValueError("unsafe image path")
    return f"images/{path.parts[1]}"


def normalize_label(value: str) -> tuple[str, str] | None:
    compact = "".join((value or "").upper().split())
    match = PLATE_RE.fullmatch(compact)
    if not match:
        return None
    normalized = "".join(match.groups())
    spaced = " ".join(match.groups())
    return normalized, spaced


def _script_and_fonts() -> tuple[Path, list[Path]]:
    root = Path(__file__).resolve().parent
    script = next((path for path in (root / "synth_ocr_dataset.py", root.parent / "synth_ocr_dataset.py") if path.is_file()), None)
    font_dir = next((path for path in (root / "fonts", root.parent / "fonts") if path.is_dir()), None)
    if script is None or font_dir is None:
        raise FileNotFoundError("trainer pack synthesis script or fonts are missing")
    fonts = sorted(font_dir.glob("*.ttf"))
    if not fonts:
        raise FileNotFoundError(f"no .ttf fonts found in {font_dir}")
    return script, fonts


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _write_lines(path: Path, lines: list[str]) -> None:
    path.write_text("\n".join(lines) + ("\n" if lines else ""), encoding="utf-8")


def _validate_archive(archive: zipfile.ZipFile) -> dict[str, zipfile.ZipInfo]:
    infos = archive.infolist()
    names = [info.filename for info in infos]
    if len(names) != len(set(names)) or len(names) != len({name.casefold() for name in names}):
        raise ValueError("ZIP contains duplicate member paths")
    if any(not safe_member(info) for info in infos):
        raise ValueError("ZIP contains an unsafe or unsupported member path")
    if sum(info.file_size for info in infos) > MAX_UNCOMPRESSED_BYTES:
        raise ValueError("ZIP exceeds the uncompressed size limit")
    if names.count("dataset.csv") != 1:
        raise ValueError("ZIP must contain exactly one dataset.csv")

    images = {
        info.filename: info
        for info in infos
        if info.filename.startswith("images/") and not info.is_dir()
    }
    if len(images) > MAX_IMAGE_COUNT:
        raise ValueError(f"ZIP contains more than {MAX_IMAGE_COUNT} images")
    if any(info.file_size > MAX_IMAGE_BYTES for info in images.values()):
        raise ValueError(f"an image exceeds {MAX_IMAGE_BYTES} bytes")
    return images


def _read_real_rows(
    archive: zipfile.ZipFile,
    image_members: dict[str, zipfile.ZipInfo],
    stage_dir: Path,
) -> tuple[list[tuple[dict[str, str], str]], dict[str, int]]:
    csv_bytes = archive.read("dataset.csv")
    reader = csv.DictReader(io.StringIO(csv_bytes.decode("utf-8-sig"), newline=""))
    if not reader.fieldnames or not CSV_FIELDS.issubset(reader.fieldnames):
        raise ValueError("dataset.csv missing required columns: file,label,verification")

    groups: dict[str, dict[str, object]] = {}
    counts = {"input_rows": 0, "rejected_rows": 0, "duplicates_removed": 0, "conflict_rows_removed": 0}
    images_dir = stage_dir / "images"
    images_dir.mkdir(parents=True, exist_ok=True)

    for row in reader:
        counts["input_rows"] += 1
        verification = (row.get("verification") or "").strip().lower()
        normalized = normalize_label(row.get("label") or "")
        if verification not in {"verified", "corrected"} or normalized is None:
            counts["rejected_rows"] += 1
            continue
        try:
            member = safe_image_member(row.get("file") or "")
        except ValueError:
            counts["rejected_rows"] += 1
            continue
        info = image_members.get(member)
        if info is None:
            counts["rejected_rows"] += 1
            continue
        data = archive.read(info)
        digest = hashlib.sha256(data).hexdigest()
        if digest in groups:
            group = groups[digest]
            group["labels"].add(normalized[0])
            group["rows"] += 1
            continue
        try:
            with Image.open(io.BytesIO(data)) as image:
                if image.width * image.height > MAX_IMAGE_PIXELS:
                    raise ValueError("image exceeds decoded pixel limit")
                image.verify()
            with Image.open(io.BytesIO(data)) as image:
                rgb = image.convert("RGB")
        except (OSError, ValueError, Image.DecompressionBombError):
            counts["rejected_rows"] += 1
            continue
        filename = f"real_{len(groups):05d}.jpg"
        rgb.save(images_dir / filename, format="JPEG", quality=90)
        groups[digest] = {
            "labels": {normalized[0]},
            "rows": 1,
            "sample": {"image": filename, "label": normalized[0], "spaced": normalized[1]},
        }

    real_rows: list[tuple[dict[str, str], str]] = []
    for group in groups.values():
        labels = group["labels"]
        if len(labels) != 1:
            counts["conflict_rows_removed"] += int(group["rows"])
            sample = group["sample"]
            (images_dir / sample["image"]).unlink(missing_ok=True)
            continue
        counts["duplicates_removed"] += int(group["rows"]) - 1
        sample = group["sample"]
        real_rows.append((sample, sample["label"]))
    counts["accepted_rows"] = len(real_rows)
    return real_rows, counts


def prepare_dataset(
    source_zip: Path,
    out_dir: Path,
    seed: int = 20261222,
    synth_train: int = 1000,
    synth_val: int = 200,
) -> dict[str, object]:
    source_zip = Path(source_zip)
    out_dir = Path(out_dir)
    if not source_zip.is_file():
        raise FileNotFoundError(f"History ZIP not found: {source_zip}")
    if synth_train < 0 or synth_val < 0:
        raise ValueError("synthetic sample counts must be non-negative")
    out_dir.parent.mkdir(parents=True, exist_ok=True)
    if out_dir.exists():
        if not out_dir.is_dir() or any(out_dir.iterdir()):
            raise ValueError(f"output directory is not empty: {out_dir}")
        out_dir.rmdir()

    with tempfile.TemporaryDirectory(prefix=".history-ocr-", dir=out_dir.parent) as temporary:
        stage_dir = Path(temporary) / "dataset_ocr"
        stage_dir.mkdir()
        with zipfile.ZipFile(source_zip) as archive:
            image_members = _validate_archive(archive)
            real_rows, real_counts = _read_real_rows(archive, image_members, stage_dir)
        if len({label for _, label in real_rows}) < 3:
            raise ValueError("at least three complete plate labels are required for train/validation/test")

        train, validation, test = split_real_rows_three_way(
            real_rows, random.Random(seed), val_frac=0.12, test_frac=0.14
        )
        synthetic_train_lines: list[str] = []
        synthetic_val_lines: list[str] = []
        if synth_train or synth_val:
            synth_script, fonts = _script_and_fonts()
            command = [
                sys.executable,
                str(synth_script),
                "--out",
                str(stage_dir),
                "--count",
                str(synth_train),
                "--val",
                str(synth_val),
                "--seed",
                str(seed),
            ]
            for font in fonts:
                command.extend(("--font", str(font)))
            subprocess.run(command, check=True)
            synthetic_train_lines = (stage_dir / "rec_gt_train.txt").read_text(encoding="utf-8").splitlines()
            synthetic_val_lines = (stage_dir / "rec_gt_val.txt").read_text(encoding="utf-8").splitlines()

        train_lines = synthetic_train_lines + [f"images/{sample['image']}\t{sample['spaced']}" for sample, _ in train]
        val_lines = synthetic_val_lines + [f"images/{sample['image']}\t{sample['spaced']}" for sample, _ in validation]
        test_lines = [f"images/{sample['image']}\t{sample['spaced']}" for sample, _ in test]
        _write_lines(stage_dir / "rec_gt_train.txt", train_lines)
        _write_lines(stage_dir / "rec_gt_val.txt", val_lines)
        _write_lines(stage_dir / "rec_gt_test.txt", test_lines)
        with (stage_dir / "test.csv").open("w", encoding="utf-8", newline="") as handle:
            writer = csv.DictWriter(handle, fieldnames=("image", "label"))
            writer.writeheader()
            for sample, _ in test:
                writer.writerow({"image": f"images/{sample['image']}", "label": sample["label"]})
        (stage_dir / "charset_nospace.txt").write_text("\n".join(CHARSET) + "\n", encoding="utf-8")

        split_rows = {"train": train, "validation": validation, "test": test}
        split_counts: dict[str, dict[str, int]] = {}
        for name, real_split in split_rows.items():
            synthetic_lines = synthetic_train_lines if name == "train" else synthetic_val_lines if name == "validation" else []
            synthetic_labels = {line.split("\t", 1)[1].replace(" ", "") for line in synthetic_lines}
            real_labels = {sample["label"] for sample, _ in real_split}
            synthetic_count = len(synthetic_lines)
            split_counts[name] = {
                "samples": len(real_split) + synthetic_count,
                "real_samples": len(real_split),
                "synthetic_samples": synthetic_count,
                "unique_labels": len(real_labels | synthetic_labels),
            }
        manifest: dict[str, object] = {
            "source_sha256": _sha256_file(source_zip),
            "seed": seed,
            "split_ratios": {"train": 0.74, "validation": 0.12, "test": 0.14},
            "real": real_counts,
            "splits": split_counts,
            "synthetic": {"train": len(synthetic_train_lines), "validation": len(synthetic_val_lines), "test": 0},
            "limitations": ["History export does not contain passage_id; splits are grouped by normalized plate label."],
        }
        (stage_dir / "dataset_manifest.json").write_text(
            json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
        os.replace(stage_dir, out_dir)
    return manifest


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", required=True, type=Path, help="History plate-dataset.zip")
    parser.add_argument("--out", required=True, type=Path, help="new prepared dataset directory")
    parser.add_argument("--seed", type=int, default=20261222)
    parser.add_argument("--synth-train", type=int, default=1000)
    parser.add_argument("--synth-val", type=int, default=200)
    args = parser.parse_args()
    manifest = prepare_dataset(args.input, args.out, args.seed, args.synth_train, args.synth_val)
    print(json.dumps(manifest, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
