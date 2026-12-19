"""Build per-character OCR samples from a verified plate dataset ZIP.

Usage:
  python build_character_dataset.py --input plate-dataset.zip --out char_dataset

The source full-plate image is never modified. Character boundaries are an
initial equal-width approximation and must be validated before training.
"""
from __future__ import annotations

import argparse
import csv
import io
import zipfile
from pathlib import Path

from PIL import Image

from benchmark_utils import is_complete_label


def build(input_zip: Path, output: Path) -> int:
    output.mkdir(parents=True, exist_ok=True)
    labels_path = output / "char_gt.txt"
    count = 0
    with zipfile.ZipFile(input_zip) as archive, labels_path.open("w", encoding="utf-8") as labels:
        rows = csv.reader(io.TextIOWrapper(archive.open("dataset.csv"), encoding="utf-8"))
        next(rows, None)
        for row in rows:
            if len(row) < 2:
                continue
            image_name, label = row[0], row[1].strip().upper().replace(" ", "")
            if not is_complete_label(label):
                continue
            try:
                image = Image.open(io.BytesIO(archive.read(image_name))).convert("RGB")
            except (KeyError, OSError):
                continue
            width, height = image.size
            if width < len(label) or height < 1:
                continue
            for index, character in enumerate(label):
                x1 = round(index * width / len(label))
                x2 = round((index + 1) * width / len(label))
                if x2 <= x1:
                    continue
                name = f"{count:07d}_{index}_{character}.png"
                image.crop((x1, 0, x2, height)).save(output / name)
                labels.write(f"{name}\t{character}\t{image_name}\t{index}\n")
                count += 1
    return count


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    count = build(args.input, args.out)
    print(f"created {count} character samples in {args.out}")


if __name__ == "__main__":
    main()
